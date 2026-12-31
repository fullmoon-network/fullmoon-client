//! The supervisor owns the only child. Stopping also cancels pending installs and retries.
use crate::{
    clips,
    error::{Error, Result},
    game::GameKind,
    obs,
    obs_runtime::{self, ObsRuntime},
    portable,
};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::SeqCst},
        Arc, Mutex as StdMutex,
    },
    time::Duration,
};
use tauri::AppHandle;
use tokio::{sync::Mutex, time::sleep};

#[cfg(target_os = "linux")]
#[path = "xreplay.rs"]
mod xreplay;
static PID: AtomicU32 = AtomicU32::new(0);
static GAME: AtomicBool = AtomicBool::new(false);
static STATE: AtomicU8 = AtomicU8::new(0);
/// Why the last capture attempt failed: 0 = none/generic, 1 = Wayland-only
/// session without an X11 display (x11grab cannot capture there).
static REASON: AtomicU8 = AtomicU8::new(0);
/// 0 = idle, 1 = Minecraft, 2 = PUBG. Kept apart from `GAME` so a capture
/// watcher can tell which profile is live without holding a lock.
static KIND: AtomicU8 = AtomicU8::new(0);
static TASK: Mutex<Option<tokio::task::JoinHandle<()>>> = Mutex::const_new(None);
static WATCH: Mutex<Option<tokio::task::JoinHandle<()>>> = Mutex::const_new(None);
static ACTIVE: Mutex<Option<Arc<ObsRuntime>>> = Mutex::const_new(None);
static EVENTS: StdMutex<Option<tokio::task::JoinHandle<()>>> = StdMutex::new(None);
static APP: StdMutex<Option<AppHandle>> = StdMutex::new(None);

fn kind_code(kind: Option<GameKind>) -> u8 {
    match kind {
        None => 0,
        Some(GameKind::Minecraft) => 1,
        Some(GameKind::Pubg) => 2,
    }
}

fn kind_from_code(code: u8) -> Option<GameKind> {
    match code {
        1 => Some(GameKind::Minecraft),
        2 => Some(GameKind::Pubg),
        _ => None,
    }
}

pub fn playing() -> bool {
    GAME.load(SeqCst)
}
pub fn state() -> u8 {
    STATE.load(SeqCst)
}
pub fn reason() -> u8 {
    REASON.load(SeqCst)
}
/// Which game the live capture session belongs to (`None` when idle).
pub fn game_kind() -> Option<GameKind> {
    kind_from_code(KIND.load(SeqCst))
}
/// Saves the replay buffer. The optional instant is when the captured pixels
/// in the saved file actually end, for backends whose buffer lags the save
/// call (the Linux RAM buffer only holds closed GOPs).
pub async fn save() -> Result<(std::path::PathBuf, Option<std::time::SystemTime>)> {
    #[cfg(target_os = "linux")]
    if let Some((path, ended)) = xreplay::save_anchored().await? {
        return Ok((path, ended));
    }
    let mut client = client().await?;
    if !client.replay_active().await? {
        return Err(Error::Invalid("capture inactive".into()));
    }
    Ok((client.save_replay_file().await?.into(), None))
}
async fn client() -> Result<obs::Client> {
    let runtime = ACTIVE
        .lock()
        .await
        .clone()
        .ok_or_else(|| Error::Invalid("capture unavailable".into()))?;
    runtime.connect().await
}

/// The launcher knows a Minecraft PID because it spawned the JVM itself.
pub fn started(pid: u32) {
    started_game(pid, GameKind::Minecraft);
}

/// Start a capture session for either game profile. PUBG also gets the
/// non-invasive screen detector; Minecraft keeps its loopback event channel.
pub fn started_game(pid: u32, kind: GameKind) {
    PID.store(pid, SeqCst);
    KIND.store(kind_code(Some(kind)), SeqCst);
    GAME.store(true, SeqCst);
    if kind == GameKind::Pubg {
        crate::pubg_events::reset_session();
        start_events(pid);
    } else {
        // Switching back to Minecraft must not leave a PUBG screen reader
        // running for even one more cycle.
        abort_events();
    }
    tokio::spawn(async {
        let _ = start().await;
    });
}

fn abort_events() {
    if let Ok(mut slot) = EVENTS.lock() {
        if let Some(task) = slot.take() {
            task.abort();
        }
    }
}

fn start_events(pid: u32) {
    if let Ok(mut slot) = EVENTS.lock() {
        if let Some(old) = slot.take() {
            old.abort();
        }
        *slot = Some(tokio::spawn(async move {
            if let Err(e) = crate::pubg_events::run(pid, GameKind::Pubg).await {
                eprintln!("[clips] pubg events: {e}");
            }
        }));
    }
}

pub async fn finished() {
    GAME.store(false, SeqCst);
    let events = EVENTS.lock().ok().and_then(|mut slot| slot.take());
    if let Some(task) = events {
        task.abort();
        let _ = task.await;
    }
    stop().await;
    KIND.store(0, SeqCst);
    PID.store(0, SeqCst);
    crate::pubg_events::reset_session();
}
pub async fn stop() {
    let mut task = TASK.lock().await;
    if let Some(handle) = task.take() {
        handle.abort();
        let _ = handle.await;
    }
    #[cfg(target_os = "linux")]
    xreplay::clear().await;
    *ACTIVE.lock().await = None;
    REASON.store(0, SeqCst);
    STATE.store(0, SeqCst);
}
pub async fn start() -> Result<()> {
    let mut task = TASK.lock().await;
    if !playing() || !clips::load_settings().await.enabled {
        return Err(Error::Invalid("game inactive".into()));
    }
    if task.is_some() && state() != 3 {
        return Ok(());
    }
    if let Some(old) = task.take() {
        old.abort();
        let _ = old.await;
    }
    STATE.store(1, SeqCst);
    *task = Some(tokio::spawn(async {
        let mut failures = 0;
        let mut available = vec![];
        loop {
            let start = std::time::Instant::now();
            if let Err(e) = session(&mut available).await {
                eprintln!("[clips] capture: {e}");
                #[cfg(target_os = "linux")]
                {
                    // Dismissing the desktop portal's screen-sharing prompt is a
                    // decision, not a fault: retrying would just raise the prompt
                    // again, so wait for the next game start or an explicit restart.
                    if xreplay::portal_cancelled() {
                        REASON.store(2, SeqCst);
                        STATE.store(3, SeqCst);
                        break;
                    }
                    REASON.store(if xreplay::wayland_only() { 1 } else { 0 }, SeqCst);
                }
            }
            #[cfg(target_os = "linux")]
            xreplay::clear().await;
            *ACTIVE.lock().await = None;
            failures = if start.elapsed() > Duration::from_secs(120) {
                1
            } else {
                failures + 1
            };
            STATE.store(if failures >= 3 { 3 } else { 1 }, SeqCst);
            sleep(Duration::from_secs(1 << failures.min(6))).await;
        }
    }));
    Ok(())
}

/// GPU encoder ids (`ffmpeg_vaapi`, `obs_qsv11_v2`, `obs_nvenc_h264_tex`, …)
/// are OBS outputs. On Linux the engine is the system `obs` executable; when
/// it is not installed, probing an iGPU only buys one failed launch per game
/// start (a raw "No such file or directory" before the built-in xreplay path
/// takes over), so drop those ids up front and keep the software fallback.
fn keep_engine_encoders(
    available: Vec<&'static str>,
    engine_available: bool,
) -> Vec<&'static str> {
    if engine_available {
        return available;
    }
    available
        .into_iter()
        .filter(|id| *id == "obs_x264")
        .collect()
}

fn obs_engine_available() -> bool {
    if cfg!(target_os = "linux") {
        std::env::var_os("PATH")
            .map(|paths| {
                std::env::split_paths(&paths).any(|dir| dir.join("obs").is_file())
            })
            .unwrap_or(false)
    } else {
        true
    }
}


/// Watch for an externally launched PUBG. The process table is the only
/// signal: we never touch the game process, its memory, or its window
/// internals. Starts once (app setup / settings) and stays idle otherwise.
pub async fn watch(app: AppHandle) {
    if let Ok(mut slot) = APP.lock() {
        *slot = Some(app.clone());
    }
    let mut task = WATCH.lock().await;
    if task.is_some() {
        return;
    }
    *task = Some(tokio::spawn(async move {
        loop {
            let settings = clips::load_settings().await;
            if !settings.enabled {
                sleep(Duration::from_secs(2)).await;
                continue;
            }
            if !playing() {
                if let Ok(Some(found)) =
                    tokio::task::spawn_blocking(crate::game::detect_external).await
                {
                    started_game(found.pid, found.kind);
                    clips::install_hotkey(&app).await;
                }
            } else if game_kind() == Some(GameKind::Pubg) {
                let pid = PID.load(SeqCst);
                let current = tokio::task::spawn_blocking(crate::game::detect_external)
                    .await
                    .ok()
                    .flatten();
                match current {
                    Some(found) if found.pid == pid => {}
                    Some(found) => {
                        started_game(found.pid, found.kind);
                    }
                    None => {
                        finished().await;
                        clips::install_hotkey(&app).await;
                    }
                }
            }
            sleep(Duration::from_secs(2)).await;
        }
    }));
}

pub async fn unwatch() {
    let task = WATCH.lock().await.take();
    if let Some(task) = task {
        task.abort();
        let _ = task.await;
    }
}

/// One-click capture: if the user pressed Start before the watcher's next
/// tick, look for PUBG once, on demand. Returns whether a game is live.
pub async fn ensure_game() -> bool {
    if playing() {
        return true;
    }
    let found = tokio::task::spawn_blocking(crate::game::detect_external)
        .await
        .ok()
        .flatten();
    match found {
        Some(found) => {
            started_game(found.pid, found.kind);
            true
        }
        None => false,
    }
}

/// Shared with the PUBG detector so its 3 Hz screen read targets the very
/// window the replay buffer is capturing.
#[cfg(target_os = "linux")]
pub fn xreplay_window(pid: u32, kind: GameKind) -> Option<u32> {
    xreplay::window_for(pid, kind)
}

#[cfg(target_os = "linux")]
pub fn xreplay_window_state(window: u32) -> Option<(u16, u16, bool)> {
    xreplay::window_state(window).map(|state| (state.size.0, state.size.1, state.viewable))
}

#[cfg(target_os = "linux")]
pub fn xreplay_window_by_match(
    title: &str,
    class: Option<&str>,
    instance: Option<&str>,
) -> Option<u32> {
    xreplay::window_by_match(title, class, instance)
}

#[cfg(target_os = "linux")]
pub async fn xreplay_resolve_window(pid: u32, kind: GameKind) -> Option<u32> {
    xreplay::resolve_window(pid, kind).await
}

#[cfg(target_os = "linux")]
pub async fn xreplay_sway_window(pid: u32) -> Option<u32> {
    xreplay::sway_x11_window_for_pid(pid).await
}

#[cfg(not(target_os = "linux"))]
pub fn xreplay_window(_pid: u32, _kind: GameKind) -> Option<u32> {
    None
}

async fn session(available: &mut Vec<&'static str>) -> Result<()> {
    let kind = game_kind().ok_or_else(|| Error::Invalid("game inactive".into()))?;
    let exe = portable::prepare().await?;
    let runtime = Arc::new(obs_runtime::provision().await?);
    if available.is_empty() {
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        *available = keep_engine_encoders(
            crate::performance::candidates(&ffmpeg).await,
            obs_engine_available(),
        );
        eprintln!("[clips] usable encoders: {available:?}");
    }
    // A driver can pass the probe yet fail inside the recording plugin.
    let encoder = if available.len() > 1 {
        available.remove(0)
    } else {
        "obs_x264"
    };
    #[cfg(target_os = "linux")]
    if encoder == "obs_x264" {
        crate::paths::ensure_dir(&crate::paths::obs_dir().join("inbox")).await?;
        return xreplay::record(PID.load(SeqCst), kind).await;
    }
    obs_runtime::profile(encoder).await?;
    let mut child = obs_runtime::launch(&exe, &runtime).await?;
    let mut rpc = tokio::time::timeout(Duration::from_secs(35), async {
        loop {
            if child.try_wait()?.is_some() {
                return Err(Error::Invalid("capture exited".into()));
            }
            if let Ok(mut c) = runtime.connect().await {
                if c.request("GetSceneList", json!({})).await.is_ok() {
                    return Ok(c);
                }
            }
            sleep(Duration::from_millis(400)).await;
        }
    })
    .await
    .map_err(|_| Error::Invalid("capture startup timeout".into()))??;
    attach(&mut rpc, kind).await?;
    rpc.request("StartReplayBuffer", json!({})).await?;
    sleep(Duration::from_secs(1)).await;
    while rpc.replay_active().await? {
        if state() != 2 {
            if encoder != "obs_x264" {
                available.insert(0, encoder);
            }
            *ACTIVE.lock().await = Some(runtime.clone());
            STATE.store(2, SeqCst);
        }
        tokio::select! {_ = child.wait()=>break, _ = sleep(Duration::from_secs(5))=>{}}
    }
    Err(Error::Invalid("capture stopped".into()))
}

/// `(input kind, property name, base settings)` for a game profile.
///
/// Minecraft may use the graphics hook because we spawn that JVM ourselves.
/// PUBG must never use it: BattlEye treats a hook in `TslGame.exe` as an
/// intrusion. On Windows the PUBG profile therefore uses OBS's monitor
/// capture (desktop duplication API, an external OS-level read); Linux and
/// macOS already read through the X server / ScreenCaptureKit.
fn capture_profile(kind: GameKind) -> (&'static str, &'static str, Value) {
    if cfg!(windows) {
        match kind {
            GameKind::Minecraft => (
                "game_capture",
                "window",
                json!({"capture_mode":"window","priority":0,"capture_audio":true}),
            ),
            // No game_capture, no hook, no injected DLL for PUBG.
            GameKind::Pubg => ("monitor_capture", "monitor_id", json!({})),
        }
    } else if cfg!(target_os = "macos") {
        ("screen_capture", "window", json!({"type":1}))
    } else {
        (
            "xcomposite_input",
            "capture_window",
            json!({"exclude_alpha":false}),
        )
    }
}

fn property_matches(kind: GameKind, name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    match kind {
        GameKind::Minecraft => {
            low.contains("minecraft")
                && !low.contains("launcher")
                && (!cfg!(windows) || low.contains("javaw.exe") || low.contains("java.exe"))
        }
        GameKind::Pubg => kind.window_matches(&low) && !low.contains("launcher"),
    }
}

async fn attach(rpc: &mut obs::Client, kind: GameKind) -> Result<()> {
    // Never fall back to the desktop or default microphone, even while the JVM is loading.
    let (input_kind, key, mut settings) = capture_profile(kind);
    let input_name = kind.name();
    let created=rpc.request("CreateInput",json!({"sceneName":"Game","inputName":input_name,"inputKind":input_kind,"inputSettings":settings})).await?;
    loop {
        let items = rpc
            .request(
                "GetInputPropertiesListPropertyItems",
                json!({"inputName":input_name,"propertyName":key}),
            )
            .await?;
        let pick = items["propertyItems"].as_array().and_then(|list| {
            // A display list is not named after the game; the primary display
            // is the first entry. The game window list always carries a title.
            if input_kind == "monitor_capture" {
                list.first()
            } else {
                list.iter()
                    .find(|i| property_matches(kind, i["itemName"].as_str().unwrap_or_default()))
            }
        });
        if let Some(item) = pick {
            settings[key] = item["itemValue"].clone();
            break;
        }
        sleep(Duration::from_secs(2)).await;
    }
    rpc.request(
        "SetInputSettings",
        json!({"inputName":input_name,"inputSettings":settings}),
    )
    .await?;
    rpc.request("SetSceneItemTransform",json!({"sceneName":"Game","sceneItemId":created["sceneItemId"],"sceneItemTransform":{"boundsType":"OBS_BOUNDS_SCALE_INNER","boundsWidth":1280,"boundsHeight":720,"alignment":5}})).await?;
    Ok(())
}

#[cfg(test)]
pub(crate) fn set_test_session(playing: bool, kind: Option<GameKind>, state: u8) {
    GAME.store(playing, SeqCst);
    KIND.store(kind_code(kind), SeqCst);
    STATE.store(state, SeqCst);
}

#[cfg(test)]
mod tests {
    #[test]
    fn gpu_encoders_are_dropped_when_the_obs_engine_is_missing() {
        let probed = vec!["ffmpeg_vaapi", "obs_x264"];
        assert_eq!(super::keep_engine_encoders(probed.clone(), true), probed);
        assert_eq!(super::keep_engine_encoders(probed, false), vec!["obs_x264"]);
    }

    #[tokio::test]
    #[ignore = "needs an accessible VA-API render node and a real ffmpeg"]
    async fn real_vaapi_candidates_respect_the_engine() {
        assert_eq!(
            std::env::var("FULLMOON_VAAPI_ISOLATED").as_deref(),
            Ok("1"),
            "refusing to touch the host GPU outside the harness"
        );
        let probed = crate::performance::candidates(std::path::Path::new("ffmpeg")).await;
        let engine = super::obs_engine_available();
        eprintln!("[vaapi] probed={probed:?} engine_available={engine}");
        assert!(
            probed.contains(&"ffmpeg_vaapi"),
            "the iGPU VA-API probe did not pass: {probed:?}"
        );
        assert_eq!(probed.last().copied(), Some("obs_x264"));
        let usable = super::keep_engine_encoders(probed, engine);
        eprintln!("[vaapi] usable={usable:?}");
        if !engine {
            assert_eq!(usable, vec!["obs_x264"]);
        }
    }

    #[test]
    fn game_profiles_choose_non_invasive_pubg_capture() {
        let (kind, key, _) = super::capture_profile(super::GameKind::Pubg);
        assert_ne!(kind, "game_capture", "PUBG must never use a hooking game capture");
        if cfg!(windows) {
            assert_eq!(kind, "monitor_capture");
            assert_eq!(key, "monitor_id");
        } else {
            assert!(!key.is_empty());
        }
        assert!(super::property_matches(super::GameKind::Pubg, "PUBG: BATTLEGROUNDS"));
        assert!(!super::property_matches(super::GameKind::Pubg, "Minecraft 26.1.2"));
        assert!(super::property_matches(super::GameKind::Minecraft, "Minecraft 26.1.2"));
        assert!(!super::property_matches(super::GameKind::Minecraft, "Minecraft Launcher"));
    }

    #[tokio::test]
    #[ignore = "needs an isolated data root, OBS and an open Minecraft window"]
    async fn real_capture() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        super::started(std::env::var("GAME_PID").unwrap().parse().unwrap());
        for _ in 0..80 {
            if super::state() == 2 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        assert_eq!(super::state(), 2);
        tokio::time::sleep(std::time::Duration::from_secs(33)).await;
        let clip = crate::clips::save_clip().await.unwrap();
        super::finished().await;
        println!("{clip:?}");
        assert!(clip.duration_sec.unwrap() > 4.0 && clip.thumbnail_path.is_some());
    }

    fn epoch_ms() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    }

    fn host_load() -> String {
        let load = std::fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|s| s.split_whitespace().next().map(str::to_owned))
            .unwrap_or_else(|| "?".into());
        let pressure = std::fs::read_to_string("/proc/pressure/cpu")
            .ok()
            .and_then(|s| {
                s.lines()
                    .next()
                    .and_then(|l| l.split("avg10=").nth(1))
                    .and_then(|r| r.split_whitespace().next().map(str::to_owned))
            })
            .unwrap_or_else(|| "?".into());
        format!("load1={load} cpu_some10={pressure}")
    }

    async fn stamp(dir: &std::path::Path, phase: &str, state: u8) {
        use tokio::io::AsyncWriteExt;
        let line = format!("{phase} {} {} {}\n", epoch_ms(), state, host_load());
        if let Ok(mut file) = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("phases.txt"))
            .await
        {
            let _ = file.write_all(line.as_bytes()).await;
        }
    }

    #[tokio::test]
    #[ignore = "needs a live Minecraft client in a world and DISPLAY"]
    async fn real_fps_impact() {
        let dir = std::path::PathBuf::from(std::env::var("FPS_RUN_DIR").expect("FPS_RUN_DIR"));
        let seconds = std::env::var("FPS_PHASE_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(20);
        let mut pid = 0_u32;
        for _ in 0..2400 {
            if tokio::fs::metadata(dir.join("game.ready")).await.is_ok() {
                if let Ok(text) = tokio::fs::read_to_string(dir.join("game.pid")).await {
                    if let Ok(parsed) = text.trim().parse() {
                        pid = parsed;
                        break;
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        assert_ne!(pid, 0, "the harness never signalled game.ready/game.pid");

        assert_eq!(super::state(), 0);
        stamp(&dir, "baseline", 0).await;
        tokio::time::sleep(std::time::Duration::from_secs(seconds)).await;

        stamp(&dir, "capture_request", super::state()).await;
        super::started(pid);
        let mut state = super::state();
        for _ in 0..480 {
            state = super::state();
            if state == 2 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        assert_eq!(state, 2, "Linux capture never reached the recording state");
        stamp(&dir, "capture", state).await;
        tokio::time::sleep(std::time::Duration::from_secs(seconds)).await;

        stamp(&dir, "capture_stop", state).await;
        let stopped = std::time::Instant::now();
        super::finished().await;
        assert_eq!(super::state(), 0, "capture did not stop cleanly");
        eprintln!("[fps] capture stopped in {:?}", stopped.elapsed());
        stamp(&dir, "recovery", 0).await;
        tokio::time::sleep(std::time::Duration::from_secs(seconds)).await;
        stamp(&dir, "done", 0).await;
    }
}
