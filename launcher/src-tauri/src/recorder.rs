//! The supervisor owns the only child. Stopping also cancels pending installs and retries.
use crate::{
    clips,
    error::{Error, Result},
    obs,
    obs_runtime::{self, ObsRuntime},
    portable,
};
use serde_json::json;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering::SeqCst},
        Arc,
    },
    time::Duration,
};
use tokio::{sync::Mutex, time::sleep};

#[cfg(target_os = "linux")]
#[path = "xreplay.rs"]
mod xreplay;
static PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static GAME: AtomicBool = AtomicBool::new(false);
static STATE: AtomicU8 = AtomicU8::new(0);
static TASK: Mutex<Option<tokio::task::JoinHandle<()>>> = Mutex::const_new(None);
static ACTIVE: Mutex<Option<Arc<ObsRuntime>>> = Mutex::const_new(None);
pub fn playing() -> bool {
    GAME.load(SeqCst)
}
pub fn state() -> u8 {
    STATE.load(SeqCst)
}
pub async fn save() -> Result<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(path) = xreplay::save().await? {
        return Ok(path);
    }
    let mut client = client().await?;
    if !client.replay_active().await? {
        return Err(Error::Invalid("capture inactive".into()));
    }
    Ok(client.save_replay_file().await?.into())
}
async fn client() -> Result<obs::Client> {
    let runtime = ACTIVE
        .lock()
        .await
        .clone()
        .ok_or_else(|| Error::Invalid("capture unavailable".into()))?;
    runtime.connect().await
}
pub fn started(pid: u32) {
    PID.store(pid, SeqCst);
    GAME.store(true, SeqCst);
    tokio::spawn(async {
        let _ = start().await;
    });
}
pub async fn finished() {
    GAME.store(false, SeqCst);
    stop().await;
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

async fn session(available: &mut Vec<&'static str>) -> Result<()> {
    let exe = portable::prepare().await?;
    let runtime = Arc::new(obs_runtime::provision().await?);
    if available.is_empty() {
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        *available = crate::performance::candidates(&ffmpeg).await;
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
        return xreplay::record(PID.load(SeqCst)).await;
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
    attach(&mut rpc).await?;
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

async fn attach(rpc: &mut obs::Client) -> Result<()> {
    // Never fall back to the desktop or default microphone, even while the JVM is loading.
    let (kind, key, mut settings) = if cfg!(windows) {
        (
            "game_capture",
            "window",
            json!({"capture_mode":"window","priority":0,"capture_audio":true}),
        )
    } else if cfg!(target_os = "macos") {
        ("screen_capture", "window", json!({"type":1}))
    } else {
        (
            "xcomposite_input",
            "capture_window",
            json!({"exclude_alpha":false}),
        )
    };
    let created=rpc.request("CreateInput",json!({"sceneName":"Game","inputName":"Minecraft","inputKind":kind,"inputSettings":settings})).await?;
    loop {
        let items = rpc
            .request(
                "GetInputPropertiesListPropertyItems",
                json!({"inputName":"Minecraft","propertyName":key}),
            )
            .await?;
        if let Some(item) = items["propertyItems"].as_array().and_then(|list| {
            list.iter().find(|i| {
                let name = i["itemName"].as_str().unwrap_or_default().to_lowercase();
                name.contains("minecraft")
                    && !name.contains("launcher")
                    && (!cfg!(windows) || name.contains("javaw.exe") || name.contains("java.exe"))
            })
        }) {
            settings[key] = item["itemValue"].clone();
            break;
        }
        sleep(Duration::from_secs(2)).await;
    }
    rpc.request(
        "SetInputSettings",
        json!({"inputName":"Minecraft","inputSettings":settings}),
    )
    .await?;
    rpc.request("SetSceneItemTransform",json!({"sceneName":"Game","sceneItemId":created["sceneItemId"],"sceneItemTransform":{"boundsType":"OBS_BOUNDS_SCALE_INNER","boundsWidth":1280,"boundsHeight":720,"alignment":5}})).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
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
}
