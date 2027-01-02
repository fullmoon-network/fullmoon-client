/* The clip library: OBS replay-buffer saves, the index that lists them, the
files they live in, and the hotkey that triggers one.

The index is a convenience, never the source of truth — a clip whose file is
gone is dropped the next time the list is read, and every id or path that
arrives over IPC is sanitized and canonicalized before it can touch the disk.
Nothing outside `<data root>/clips/` is reachable from here. */
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::Deserialize;

use tauri::{AppHandle, Emitter};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::{
    error::{Error, Result},
    model::{Clip, ClipObsState, ClipSettings, ClipStatus},
    paths, recorder,
};

const DEFAULT_OBS_URL: &str = "ws://127.0.0.1:4455";
const DEFAULT_HOTKEY: &str = "F8";

/// What OBS can plausibly hand us. Anything else is not a clip we can play.
const VIDEO_EXTENSIONS: &[&str] = &["mkv", "mp4", "flv", "mov", "ts", "m4v", "webm", "avi"];

#[derive(Debug, Clone, serde::Serialize)]
struct ClipError {
    message: String,
}

// ── settings ──────────────────────────────────────────────────

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSettingsPatch {
    pub max_storage_gb: Option<f64>,
    pub retention_days: Option<u32>,
    pub auto_trim_events: Option<bool>,
    pub enabled: Option<bool>,
    pub automatic: Option<bool>,
    pub obs_url: Option<String>,
    pub obs_password: Option<String>,
    pub hotkey: Option<String>,
    /// `Some(None)` clears the path, `None` leaves it alone.
    #[serde(default, deserialize_with = "double_option")]
    pub ffmpeg_path: Option<Option<String>>,
}

fn double_option<'de, D, T>(de: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Deserialize::deserialize(de).map(Some)
}

fn valid_obs_url(url: &str) -> bool {
    let url = url.trim();
    url.strip_prefix("wss://")
        .or_else(|| url.strip_prefix("ws://"))
        .is_some_and(|host| !host.is_empty())
}

fn parse_hotkey(raw: &str) -> std::result::Result<Shortcut, String> {
    let text = raw.trim();
    if text.is_empty() {
        return Err("the hotkey is empty".into());
    }
    text.parse::<Shortcut>()
        .map_err(|_| format!("`{text}` is not a key combination the launcher understands"))
}

fn settings_from_bytes(bytes: &[u8]) -> ClipSettings {
    let mut settings: ClipSettings = serde_json::from_slice(bytes).unwrap_or_default();
    normalize(&mut settings);
    settings
}

fn normalize(settings: &mut ClipSettings) {
    if !settings.max_storage_gb.is_finite() || !(0.1..=10000.).contains(&settings.max_storage_gb) {
        settings.max_storage_gb = 10.;
    }
    if !(1..=36500).contains(&settings.retention_days) { settings.retention_days = 30; }
    if !valid_obs_url(&settings.obs_url) {
        settings.obs_url = DEFAULT_OBS_URL.into();
    }
    if settings.hotkey.trim().is_empty() {
        settings.hotkey = DEFAULT_HOTKEY.into();
    }
}

pub async fn load_settings() -> ClipSettings {
    match tokio::fs::read(paths::clips_settings_file()).await {
        Ok(bytes) => settings_from_bytes(&bytes),
        Err(_) => ClipSettings::default(),
    }
}

pub async fn save_settings(settings: &ClipSettings) -> Result<()> {
    write_settings_to(&paths::clips_dir(), settings).await
}

async fn write_settings_to(dir: &Path, settings: &ClipSettings) -> Result<()> {
    paths::ensure_dir(dir).await?;
    let bytes = serde_json::to_vec_pretty(settings)?;
    let tmp = dir.join("settings.json.tmp");

    let mut opts = tokio::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    // the OBS password lives in this file, so it is not world-readable
    #[cfg(unix)]
    {
        opts.mode(0o600);
    }
    {
        use tokio::io::AsyncWriteExt;
        let mut file = opts.open(&tmp).await?;
        // `mode(0o600)` only applies when the temp file is created; a stale
        // world-readable tmp would otherwise carry its mode onto settings.json
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))
                .await?;
        }
        file.write_all(&bytes).await?;
        file.sync_all().await?;
    }

    let file = dir.join("settings.json");
    tokio::fs::rename(&tmp, &file).await?;
    Ok(())
}

fn apply_patch(mut settings: ClipSettings, patch: ClipSettingsPatch) -> Result<ClipSettings> {
    if let Some(v) = patch.max_storage_gb {
        if !v.is_finite() || !(0.1..=10000.).contains(&v) { return Err(Error::Invalid("storage".into())); }
        settings.max_storage_gb = v;
    }
    if let Some(v) = patch.retention_days {
        if !(1..=36500).contains(&v) { return Err(Error::Invalid("retention".into())); }
        settings.retention_days = v;
    }
    if let Some(v) = patch.auto_trim_events { settings.auto_trim_events = v; }
    if let Some(v) = patch.automatic {
        settings.automatic = v;
    }
    if let Some(v) = patch.enabled {
        settings.enabled = v;
    }
    if let Some(v) = patch.obs_url {
        settings.obs_url = v.trim().to_owned();
    }
    if let Some(v) = patch.obs_password {
        settings.obs_password = v;
    }
    if let Some(v) = patch.hotkey {
        settings.hotkey = v.trim().to_owned();
    }
    if let Some(v) = patch.ffmpeg_path {
        settings.ffmpeg_path = v.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty());
    }

    if !valid_obs_url(&settings.obs_url) {
        return Err(Error::Invalid(
            "the OBS address must start with ws:// or wss://".into(),
        ));
    }
    parse_hotkey(&settings.hotkey).map_err(|_| Error::Invalid("hotkey".into()))?;
    Ok(settings)
}

pub async fn update_settings(patch: ClipSettingsPatch) -> Result<ClipSettings> {
    let settings = apply_patch(load_settings().await, patch)?;
    save_settings(&settings).await?;
    Ok(settings)
}

// ── index ─────────────────────────────────────────────────────

pub(crate) static INDEX: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static SAVE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
#[derive(Clone)]
struct SavedClip {
    end: std::time::Instant,
    clip: Clip,
}
static LAST_SAVED: tokio::sync::Mutex<Option<SavedClip>> = tokio::sync::Mutex::const_new(None);
pub async fn load_index() -> Vec<Clip> {
    let _guard = INDEX.lock().await;
    load_index_from(&paths::clips_dir()).await
}

/// The file as written, without dropping entries. Deleting a clip whose file
/// has already vanished has to succeed — the user asked for it gone, and it is.
pub(crate) async fn read_raw_index(dir: &Path) -> Vec<Clip> {
    match tokio::fs::read(dir.join("index.json")).await {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

pub(crate) async fn load_index_from(dir: &Path) -> Vec<Clip> {
    let saved = read_raw_index(dir).await;

    let mut kept = Vec::with_capacity(saved.len());
    let mut changed = false;
    for mut clip in saved {
        // A tampered index must not surface (or keep) a file outside the clip
        // folder even when that file exists; `contained` resolves symlinks too.
        if !contained(dir, Path::new(&clip.path)).await {
            changed = true;
            continue;
        }
        if let Some(thumb) = &clip.thumbnail_path {
            if !tokio::fs::try_exists(thumb).await.unwrap_or(false) {
                clip.thumbnail_path = None;
                changed = true;
            }
        }
        kept.push(clip);
    }
    kept.sort_by(|a, b| b.created_at.cmp(&a.created_at));

    if changed {
        let _ = write_index_to(dir, &kept).await;
    }
    kept
}

pub(crate) async fn write_index_to(dir: &Path, clips: &[Clip]) -> Result<()> {
    paths::ensure_dir(dir).await?;
    let bytes = serde_json::to_vec_pretty(clips)?;
    let tmp = dir.join("index.json.tmp");
    tokio::fs::write(&tmp, &bytes).await?;
    let file = dir.join("index.json");
    tokio::fs::rename(&tmp, &file).await?;
    Ok(())
}

async fn write_index(clips: &[Clip]) -> Result<()> {
    write_index_to(&paths::clips_dir(), clips).await
}

/// Newest first, which is the order the grid shows and the order the file
/// itself is kept in.
fn order_newest_first(mut clips: Vec<Clip>) -> Vec<Clip> {
    clips.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    clips
}

// ── ids and containment ───────────────────────────────────────

/// An id from the UI is a lookup key, not a path component.
fn sanitize_id(id: &str) -> String {
    let cleaned: String = id
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' => c,
            _ => '_',
        })
        .collect();
    if cleaned.is_empty() {
        "clip".into()
    } else {
        cleaned
    }
}

/// True only for a path that resolves to a file strictly inside `dir`.
pub(crate) async fn contained(dir: &Path, candidate: &Path) -> bool {
    let Ok(dir) = tokio::fs::canonicalize(dir).await else {
        return false;
    };
    let Ok(candidate) = tokio::fs::canonicalize(candidate).await else {
        return false;
    };
    candidate.starts_with(&dir) && candidate != dir
}

fn video_extension(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    VIDEO_EXTENSIONS.contains(&ext.as_str()).then_some(ext)
}

pub async fn find_clip(id: &str) -> Result<Clip> {
    let id = sanitize_id(id);
    load_index()
        .await
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| Error::NotFound(format!("clip {id}")))
}

pub async fn checked_path(raw: &str) -> Result<PathBuf> {
    let dir = paths::clips_dir();
    let candidate = PathBuf::from(raw);
    if !contained(&dir, &candidate).await {
        return Err(Error::Invalid(
            "that clip is not inside the launcher's clip folder".into(),
        ));
    }
    tokio::fs::canonicalize(&candidate)
        .await
        .map_err(Error::from)
}

// ── save / import ─────────────────────────────────────────────

enum Saved {
    Fresh(Clip),
    Coalesced(Clip),
}

fn coalesces(previous_end: std::time::Instant, trigger: Option<std::time::Instant>) -> bool {
    trigger.map_or(true, |at| previous_end >= at)
}

async fn save_after(trigger: Option<std::time::Instant>) -> Result<Saved> {
    let (guard, waited) = match SAVE.try_lock() {
        Ok(guard) => (guard, false),
        Err(_) => (SAVE.lock().await, true),
    };
    let _guard = guard;

    if waited {
        if let Some(previous) = LAST_SAVED.lock().await.clone() {
            if coalesces(previous.end, trigger) {
                return Ok(Saved::Coalesced(previous.clip));
            }
        }
    }
    *LAST_SAVED.lock().await = None;

    let end = std::time::Instant::now();
    let result = capture(end).await;
    if let Ok(clip) = &result {
        *LAST_SAVED.lock().await = Some(SavedClip {
            end,
            clip: clip.clone(),
        });
    }
    crate::highlights::notify(result.is_ok(), end);
    result.map(Saved::Fresh)
}

/// Coalesces a manual save with any capture already in flight rather than
/// returning "busy" and making a successful save look like a failure.
pub async fn save_clip() -> Result<Clip> {
    match save_after(None).await? {
        Saved::Fresh(clip) | Saved::Coalesced(clip) => Ok(clip),
    }
}

/// `Some` only when this call performed the capture. `None` means an in-flight
/// save already covered the request and reported its own outcome.
pub async fn save_clip_outcome() -> Result<Option<Clip>> {
    Ok(match save_after(None).await? {
        Saved::Fresh(clip) => Some(clip),
        Saved::Coalesced(_) => None,
    })
}

/// A burst event only coalesces with an in-flight save whose captured frames
/// reach the event; a save started before the event still gets its own clip.
pub async fn save_clip_for_event(event: std::time::Instant) -> Result<Option<Clip>> {
    Ok(match save_after(Some(event)).await? {
        Saved::Fresh(clip) => Some(clip),
        Saved::Coalesced(_) => None,
    })
}
async fn capture(requested: std::time::Instant) -> Result<Clip> {
    let settings = load_settings().await;
    if !settings.enabled {
        return Err(Error::Invalid(
            "clip saving is turned off in the clip settings".into(),
        ));
    }

    let requested_utc = time::OffsetDateTime::now_utc();
    let (saved, captured_end) = recorder::save().await?;
    // The Linux RAM replay buffer only saves closed one-second GOPs, so the
    // clip's last frame can be up to a segment before the save call. Anchor
    // event markers and clipStartUtc to the wall clock the saved frames end
    // on when the backend reports it; OBS and other backends keep the call
    // time.
    let (end, ended_utc) = match captured_end {
        Some(wall) => {
            let ended_utc = time::OffsetDateTime::from(wall);
            let behind = std::time::Duration::try_from(requested_utc - ended_utc)
                .unwrap_or_default();
            (
                requested.checked_sub(behind).unwrap_or(requested),
                ended_utc,
            )
        }
        None => (requested, requested_utc),
    };
    if !contained(&paths::obs_dir().join("inbox"), Path::new(&saved)).await {
        return Err(Error::Invalid("unexpected save path".into()));
    }
    import_file(&settings, Path::new(&saved), end, ended_utc).await
}

/// Where a clip came from. Empty `game`/`replay` on a live capture means the
/// core fills them from the running game profile and PUBG's local replay files.
#[derive(Debug, Clone, Default)]
pub struct ClipSource {
    pub game: String,
    pub ended_utc: Option<time::OffsetDateTime>,
    pub clip_start_utc: Option<String>,
    pub replay: Option<crate::pubg_replay::ReplayMeta>,
}

async fn import_file(
    settings: &ClipSettings,
    source: &Path,
    end: std::time::Instant,
    ended_utc: time::OffsetDateTime,
) -> Result<Clip> {
    if !tokio::fs::try_exists(source).await.unwrap_or(false) {
        return Err(Error::Invalid(format!(
            "the recording engine reported a save at {} but there is no file there",
            source.display()
        )));
    }
    let extension = video_extension(source).ok_or_else(|| {
        Error::Invalid(format!(
            "the recording engine saved {} with an extension the library does not accept",
            source.display()
        ))
    })?;

    let id = format!("clip-{}", uuid::Uuid::new_v4().simple());
    let dir = paths::clips_dir();
    paths::ensure_dir(&dir).await?;
    let destination = dir.join(format!("{id}.{extension}"));

    move_file(source, &destination).await?;

    register(
        settings,
        id,
        destination,
        Some(end),
        vec![],
        Some(ClipSource {
            game: String::new(),
            ended_utc: Some(ended_utc),
            clip_start_utc: None,
            replay: None,
        }),
    )
    .await
}

pub async fn register(
    settings: &ClipSettings,
    id: String,
    destination: PathBuf,
    end: Option<std::time::Instant>,
    events: Vec<crate::model::Marker>,
    source: Option<ClipSource>,
) -> Result<Clip> {
    let captured = end.is_some();
    let _lease = crate::clip_storage::lease(&id).await;
    let clip = register_inner(settings, id, destination, end, events, None, source).await?;
    if captured && settings.auto_trim_events && !clip.events.is_empty() {
        crate::clip_events::automatic(settings.clone(), clip.clone());
    }
    crate::clip_storage::automatic().await;
    Ok(clip)
}

pub(crate) async fn register_inner(
    settings: &ClipSettings, id: String, destination: PathBuf,
    end: Option<std::time::Instant>, events: Vec<crate::model::Marker>, source_clip_id: Option<String>,
    source: Option<ClipSource>,
) -> Result<Clip> {
    let size = tokio::fs::metadata(&destination).await?.len();
    let duration = probe_duration(settings, &destination).await;
    let thumbnail = make_thumbnail(settings, &destination, &id, duration).await;

    let source = source.unwrap_or_default();
    let live = source.game.is_empty();
    let game = if live {
        recorder::game_kind()
            .unwrap_or(crate::game::GameKind::Minecraft)
            .id()
            .to_owned()
    } else {
        source.game.clone()
    };
    let events = end
        .map(|at| match game.as_str() {
            "pubg" => crate::pubg_events::markers(at, duration.unwrap_or_default()),
            _ => crate::highlights::markers(at, duration.unwrap_or_default()),
        })
        .unwrap_or(events);
    let clip_start_utc = source.clip_start_utc.clone().or_else(|| {
        source.ended_utc.map(|ended| {
            let millis = (duration.unwrap_or_default() * 1000.0).round() as i64;
            iso(ended - time::Duration::milliseconds(millis))
        })
    });
    let replay = if live && game == "pubg" {
        crate::pubg_replay::load_latest().await
    } else {
        source.replay.clone()
    };

    let clip = Clip {
        events,
        game,
        clip_start_utc,
        replay,
        pinned: false,
        source_clip_id,
        id,
        path: destination.to_string_lossy().into_owned(),
        thumbnail_path: thumbnail.map(|p| p.to_string_lossy().into_owned()),
        created_at: now_iso(),
        duration_sec: duration,
        size_bytes: size,
    };

    let _guard = INDEX.lock().await;
    let mut index = load_index_from(&paths::clips_dir()).await;
    index.insert(0, clip.clone());
    let index = order_newest_first(index);
    write_index(&index).await?;
    Ok(clip)
}

/// Rename when the two are on one filesystem, otherwise copy first and only
/// remove the source once the copy succeeded.
async fn move_file(from: &Path, to: &Path) -> Result<()> {
    if tokio::fs::rename(from, to).await.is_ok() {
        return Ok(());
    }
    tokio::fs::copy(from, to).await?;
    tokio::fs::remove_file(from).await?;
    Ok(())
}

pub fn tool_for(settings: &ClipSettings, name: &str) -> PathBuf {
    if let Some(ffmpeg) = &settings.ffmpeg_path {
        let given = PathBuf::from(ffmpeg);
        if name == "ffmpeg" && given.is_file() {
            return given;
        }
        if let Some(dir) = given.parent() {
            let exe = if cfg!(windows) {
                format!("{name}.exe")
            } else {
                name.to_owned()
            };
            let sibling = dir.join(exe);
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    if cfg!(windows) {
        return crate::portable::tool(name);
    }
    PathBuf::from(name)
}

pub async fn probe_duration(settings: &ClipSettings, file: &Path) -> Option<f64> {
    let mut command = crate::performance::background(&tool_for(settings, "ffprobe"));
    command
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(file);

    let output = tokio::time::timeout(Duration::from_secs(10), command.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_ffprobe_duration(&String::from_utf8_lossy(&output.stdout))
}

fn parse_ffprobe_duration(stdout: &str) -> Option<f64> {
    let seconds: f64 = stdout.lines().next()?.trim().parse().ok()?;
    (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}

pub async fn make_thumbnail(
    settings: &ClipSettings,
    file: &Path,
    id: &str,
    duration: Option<f64>,
) -> Option<PathBuf> {
    let dir = paths::clips_thumbs_dir();
    paths::ensure_dir(&dir).await.ok()?;
    let out = dir.join(format!("{id}.jpg"));
    let at = duration.map(|d| (d * 0.5).max(0.1)).unwrap_or(0.5);

    let mut command = crate::performance::background(&tool_for(settings, "ffmpeg"));
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-ss",
        ])
        .arg(format!("{at:.3}"))
        .arg("-i")
        .arg(file)
        .args(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "4"])
        .arg(&out);

    let status = tokio::time::timeout(Duration::from_secs(20), command.status())
        .await
        .ok()?
        .ok()?;
    if status.success() && tokio::fs::try_exists(&out).await.unwrap_or(false) {
        Some(out)
    } else {
        None
    }
}

// ── preview cache ─────────────────────────────────────────────

/// Paths for the lazily generated WebView-safe preview proxy and its source
/// fingerprint. They stay under `<clips>/.preview/`, so containment checks and
/// deletion keep the same boundary as every other clip artifact.
fn preview_cache_paths_in(dir: &Path, id: &str) -> (PathBuf, PathBuf) {
    let id = sanitize_id(id);
    let preview = dir.join(".preview");
    (
        preview.join(format!("preview-{id}.webm")),
        preview.join(format!("preview-{id}.json")),
    )
}

pub fn preview_cache_paths(id: &str) -> (PathBuf, PathBuf) {
    preview_cache_paths_in(&paths::clips_dir(), id)
}

// ── thumbnail ─────────────────────────────────────────────────

/// The stored thumbnail as a `data:` URL, or null when the clip has none. The
/// webview has no filesystem access, and the asset protocol would need a broad
/// path scope; a small JPEG read over IPC is the narrow answer.
pub async fn thumbnail(id: &str) -> Result<Option<String>> {
    let clip = find_clip(id).await?;
    let Some(raw) = clip.thumbnail_path.as_deref() else {
        return Ok(None);
    };
    let path = checked_path(raw).await?;
    let bytes = tokio::fs::read(&path).await?;
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    let mime = mime_for(extension.as_deref());
    Ok(Some(format!(
        "data:{mime};base64,{}",
        STANDARD.encode(bytes)
    )))
}

fn mime_for(extension: Option<&str>) -> &'static str {
    match extension {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    }
}

// ── delete / reveal / open ────────────────────────────────────

pub async fn delete(id: &str) -> Result<()> {
    let _guard = INDEX.lock().await;
    if crate::clip_storage::protected(&paths::clips_dir(), &sanitize_id(id)).await? { return Err(Error::Invalid("busy".into())); }
    delete_from(&paths::clips_dir(), id).await
}

pub(crate) async fn delete_from(dir: &Path, id: &str) -> Result<()> {
    let id = sanitize_id(id);
    // the raw index, not the pruned one: a clip whose file is already gone must
    // still be deletable, because the user asked for it to be gone
    let mut index = read_raw_index(dir).await;
    let position = index
        .iter()
        .position(|c| c.id == id)
        .ok_or_else(|| Error::NotFound(format!("clip {id}")))?;
    if index[position].pinned { return Err(Error::Invalid("busy".into())); }
    let clip = index.remove(position);

    // Remove the thumbnail first: if the master cannot be removed the index
    // still points to it and a later read merely drops the missing cover.
    let mut targets = Vec::new();
    if let Some(thumb) = &clip.thumbnail_path { targets.push(PathBuf::from(thumb)); }
    targets.push(PathBuf::from(&clip.path));
    let (preview, stamp) = preview_cache_paths_in(dir, &clip.id);
    targets.extend([preview, stamp]);
    for target in targets {
        if contained(dir, &target).await {
            tokio::fs::remove_file(&target).await?;
        }
    }

    write_index_to(dir, &order_newest_first(index)).await
}

pub async fn reveal(id: &str) -> Result<()> {
    let clip = find_clip(id).await?;
    let path = checked_path(&clip.path).await?;
    spawn(reveal_command(&path))
}

pub async fn open(id: &str) -> Result<()> {
    let clip = find_clip(id).await?;
    let path = checked_path(&clip.path).await?;
    spawn(open_command(&path))
}

fn spawn(mut command: tokio::process::Command) -> Result<()> {
    command.spawn().map(|_| ()).map_err(Error::from)
}

/* One implementation per action, with the platform chosen by `cfg!` rather
than by compiling the other branches out: this host can only build the Linux
binary, and a Windows branch that has never been type-checked is a branch
nobody has read. Both branches compile everywhere. */
fn reveal_command(path: &Path) -> tokio::process::Command {
    let mut command;
    if cfg!(windows) {
        command = tokio::process::Command::new("explorer");
        command.arg(format!("/select,{}", path.display()));
    } else if cfg!(target_os = "macos") {
        command = tokio::process::Command::new("open");
        command.arg("-R").arg(path);
    } else {
        command = tokio::process::Command::new("xdg-open");
        command.arg(path.parent().unwrap_or(path));
    }
    command
}

fn open_command(path: &Path) -> tokio::process::Command {
    let mut command;
    if cfg!(windows) {
        command = tokio::process::Command::new("cmd");
        command.args(["/C", "start", ""]).arg(path);
    } else if cfg!(target_os = "macos") {
        command = tokio::process::Command::new("open");
        command.arg(path);
    } else {
        command = tokio::process::Command::new("xdg-open");
        command.arg(path);
    }
    command
}

// ── status / replay buffer ────────────────────────────────────

/// Copy key for the clip status line. `wayland` is its own message because a
/// Wayland-only session cannot be fixed by checking the network or permissions.
fn status_message(state: u8, reason: u8, playing: bool) -> &'static str {
    match state {
        1 => "preparing",
        3 if reason == 1 => "wayland",
        3 if reason == 2 => "wayland-cancelled",
        3 => "retry",
        _ if !playing => "idle",
        _ => "",
    }
}

pub async fn status(app: &AppHandle) -> ClipStatus {
    let settings = load_settings().await;
    let hotkey_registered = settings.enabled
        && parse_hotkey(&settings.hotkey)
            .map(|shortcut| app.global_shortcut().is_registered(shortcut))
            .unwrap_or(false);

    let state = recorder::state();
    ClipStatus {
        obs: match state {
            2 => ClipObsState::Connected,
            3 => ClipObsState::Error,
            _ => ClipObsState::Disconnected,
        },
        replay_buffer_active: state == 2,
        hotkey_registered,
        message: Some(status_message(state, recorder::reason(), recorder::playing()).into()),
    }
}

// ── hotkey ────────────────────────────────────────────────────

/// Rebuilds the registration from settings. A shortcut another application
/// already owns is reported, not fatal — the rest of the clip surface still
/// works from the UI.
pub async fn install_hotkey(app: &AppHandle) -> bool {
    let settings = load_settings().await;
    let manager = app.global_shortcut();
    if let Err(e) = manager.unregister_all() {
        eprintln!("[clips] could not release the old hotkey: {e}");
    }
    if !settings.enabled || !recorder::playing() {
        return false;
    }

    let shortcut = match parse_hotkey(&settings.hotkey) {
        Ok(shortcut) => shortcut,
        Err(e) => {
            eprintln!("[clips] hotkey not installed: {e}");
            return false;
        }
    };

    match manager.on_shortcut(shortcut, |app, _shortcut, event| {
        if event.state != ShortcutState::Pressed {
            return;
        }
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            match save_clip_outcome().await {
                Ok(Some(clip)) => {
                    let _ = app.emit("clips://saved", clip);
                }
                Ok(None) => {}
                Err(e) => {
                    /* the webview only maps a stable code; the detailed reason
                       (endpoint, port, auth) stays in the native log */
                    eprintln!("[clips] hotkey save failed: {e}");
                    let _ = app.emit(
                        "clips://error",
                        ClipError {
                            message: "failed".into(),
                        },
                    );
                }
            }
        });
    }) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("[clips] could not register {}: {e}", settings.hotkey);
            false
        }
    }
}

fn iso(at: time::OffsetDateTime) -> String {
    at.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

fn now_iso() -> String {
    iso(time::OffsetDateTime::now_utc())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::obs;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fullmoon-clips-{name}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    fn clip(id: &str, created: &str, path: PathBuf) -> Clip {
        Clip {
            pinned: false,
            source_clip_id: None,
            events: vec![],
            game: "minecraft".into(),
            clip_start_utc: None,
            replay: None,
            id: id.into(),
            path: path.to_string_lossy().into_owned(),
            thumbnail_path: None,
            created_at: created.into(),
            duration_sec: Some(12.5),
            size_bytes: 1024,
        }
    }

    #[test]
    fn legacy_index_rows_read_as_minecraft_and_keep_their_fields() {
        let clip: Clip = serde_json::from_str(
            r#"{"id":"old","path":"/x/old.mp4","thumbnailPath":null,"createdAt":"2026-01-01T00:00:00Z","durationSec":30.0,"sizeBytes":1024}"#,
        )
        .expect("legacy clip row");
        assert_eq!(clip.game, "minecraft");
        assert!(clip.clip_start_utc.is_none());
        assert!(clip.replay.is_none());
        let value = serde_json::to_value(&clip).unwrap();
        assert_eq!(value["game"], "minecraft");
        assert_eq!(value["events"], serde_json::json!([]));
    }

    #[test]
    fn pubg_clip_metadata_round_trips_through_the_index_json() {
        let mut clip = clip("pubg-1", "2026-12-26T11:30:00Z", PathBuf::from("/tmp/x.mp4"));
        clip.game = "pubg".into();
        clip.clip_start_utc = Some("2026-12-26T11:29:30.000Z".into());
        clip.replay = Some(crate::pubg_replay::ReplayMeta {
            map: Some("Erangel".into()),
            game_mode: Some("squad-fpp".into()),
            kills: Some(5),
            rank: Some(1),
            total_players: Some(64),
            match_id: Some("match.1".into()),
            started_at_utc: Some("2026-12-26T11:06:00Z".into()),
        });
        let text = serde_json::to_string(&clip).unwrap();
        let back: Clip = serde_json::from_str(&text).unwrap();
        assert_eq!(back.game, "pubg");
        assert_eq!(back.clip_start_utc.as_deref(), Some("2026-12-26T11:29:30.000Z"));
        let replay = back.replay.expect("replay metadata");
        assert_eq!(replay.map.as_deref(), Some("Erangel"));
        assert_eq!(replay.game_mode.as_deref(), Some("squad-fpp"));
        assert_eq!(replay.kills, Some(5));
        assert_eq!(replay.rank, Some(1));
        assert_eq!(replay.total_players, Some(64));
        assert_eq!(replay.match_id.as_deref(), Some("match.1"));
        assert!(text.contains("\"clipStartUtc\"") && text.contains("\"gameMode\""));
    }

    #[test]
    fn settings_default_to_a_local_obs_and_f8() {
        let settings = ClipSettings::default();
        assert!(settings.enabled);
        assert_eq!(settings.obs_url, "ws://127.0.0.1:4455");
        assert_eq!(settings.obs_password, "");
        assert_eq!(settings.hotkey, "F8");
        assert!(settings.ffmpeg_path.is_none());
    }

    #[test]
    fn a_wayland_only_session_gets_its_own_status_message() {
        assert_eq!(status_message(1, 0, true), "preparing");
        assert_eq!(status_message(3, 1, true), "wayland");
        assert_eq!(status_message(3, 2, true), "wayland-cancelled");
        assert_eq!(status_message(3, 0, true), "retry");
        assert_eq!(status_message(0, 0, false), "idle");
        assert_eq!(status_message(2, 1, true), "");
        assert_eq!(status_message(2, 0, true), "");
    }

    #[test]
    fn a_patch_changes_only_what_it_names() {
        let patched = apply_patch(
            ClipSettings::default(),
            ClipSettingsPatch {
                max_storage_gb: None,
                retention_days: None,
                auto_trim_events: None,
                automatic: None,
                enabled: Some(false),
                obs_url: Some("wss://obs.example:4455".into()),
                obs_password: Some("secret".into()),
                hotkey: Some("Ctrl+Shift+F9".into()),
                ffmpeg_path: Some(Some("/opt/ffmpeg/bin/ffmpeg".into())),
            },
        )
        .expect("valid patch");

        assert!(!patched.enabled);
        assert_eq!(patched.obs_url, "wss://obs.example:4455");
        assert_eq!(patched.obs_password, "secret");
        assert_eq!(patched.hotkey, "Ctrl+Shift+F9");
        assert_eq!(
            patched.ffmpeg_path.as_deref(),
            Some("/opt/ffmpeg/bin/ffmpeg")
        );

        let cleared = apply_patch(
            patched,
            ClipSettingsPatch {
                max_storage_gb: None,
                retention_days: None,
                auto_trim_events: None,
                automatic: None,
                enabled: None,
                obs_url: None,
                obs_password: None,
                hotkey: None,
                ffmpeg_path: Some(None),
            },
        )
        .expect("clearing is valid");
        assert!(cleared.ffmpeg_path.is_none());
        assert_eq!(cleared.obs_password, "secret");
    }

    #[test]
    fn a_bad_address_or_hotkey_is_refused() {
        let bad_url = apply_patch(
            ClipSettings::default(),
            ClipSettingsPatch {
                max_storage_gb: None,
                retention_days: None,
                auto_trim_events: None,
                automatic: None,
                enabled: None,
                obs_url: Some("http://127.0.0.1:4455".into()),
                obs_password: None,
                hotkey: None,
                ffmpeg_path: None,
            },
        );
        assert!(bad_url.is_err());

        let bad_key = apply_patch(
            ClipSettings::default(),
            ClipSettingsPatch {
                max_storage_gb: None,
                retention_days: None,
                auto_trim_events: None,
                automatic: None,
                enabled: None,
                obs_url: None,
                obs_password: None,
                hotkey: Some("   ".into()),
                ffmpeg_path: None,
            },
        );
        assert!(bad_key.is_err());
    }

    #[test]
    fn scheme_only_obs_urls_are_refused() {
        // "ws://" is 5 bytes so the old length check rejected it, but the
        // one-byte-longer "wss://" slipped through with no host at all.
        for url in ["ws://", "wss://", "  wss://  "] {
            assert!(!valid_obs_url(url), "{url:?} must be refused");
            let patched = apply_patch(
                ClipSettings::default(),
                ClipSettingsPatch {
                    automatic: None,
                    enabled: None,
                    obs_url: Some(url.into()),
                    max_storage_gb: None,
                    retention_days: None,
                    auto_trim_events: None,
                    obs_password: None,
                    hotkey: None,
                    ffmpeg_path: None,
                },
            );
            assert!(patched.is_err(), "{url:?} must be refused by apply_patch");
        }
        for url in ["ws://127.0.0.1:4455", "wss://obs.example:4455"] {
            assert!(valid_obs_url(url), "{url:?} must be accepted");
        }
    }

    #[test]
    fn corrupt_settings_fall_back_to_defaults() {
        let settings = settings_from_bytes(b"{ not json");
        assert_eq!(settings.obs_url, ClipSettings::default().obs_url);
        assert_eq!(settings.hotkey, "F8");
    }

    #[tokio::test]
    async fn settings_round_trip_and_are_private_on_unix() {
        let dir = scratch("settings");
        let settings = ClipSettings {
            max_storage_gb: 10.,
            retention_days: 30,
            auto_trim_events: true,
            automatic: true,
            enabled: false,
            obs_url: "ws://10.0.0.5:4455".into(),
            obs_password: "hunter2".into(),
            hotkey: "F9".into(),
            ffmpeg_path: None,
        };
        write_settings_to(&dir, &settings).await.expect("write");

        let bytes = std::fs::read(dir.join("settings.json")).expect("read");
        assert_eq!(settings_from_bytes(&bytes), settings);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("settings.json"))
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn settings_stay_private_even_when_the_tmp_file_already_exists() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("settings-tmp-mode");
        let tmp = dir.join("settings.json.tmp");
        std::fs::write(&tmp, b"stale").expect("stale tmp");
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644))
            .expect("seed world-readable tmp");

        let settings = ClipSettings {
            obs_password: "hunter2".into(),
            ..ClipSettings::default()
        };
        write_settings_to(&dir, &settings).await.expect("write");

        let mode = std::fs::metadata(dir.join("settings.json"))
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o777,
            0o600,
            "settings.json kept the stale tmp file's permissions"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_index_keeps_existing_clips_newest_first_and_drops_ghosts() {
        let dir = scratch("index");
        let present = dir.join("kept.mkv");
        std::fs::write(&present, b"x").expect("clip file");

        let entries = vec![
            clip("older", "2026-01-01T00:00:00Z", present.clone()),
            clip("ghost", "2026-02-01T00:00:00Z", dir.join("gone.mkv")),
            clip("newer", "2026-03-01T00:00:00Z", present.clone()),
        ];
        write_index_to(&dir, &entries).await.expect("write index");

        let listed = load_index_from(&dir).await;
        assert_eq!(
            listed.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["newer", "older"]
        );

        // the pruned list is written back, so the ghost does not return
        let reread = load_index_from(&dir).await;
        assert_eq!(reread.len(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ids_cannot_carry_a_path_out_of_the_clip_folder() {
        assert_eq!(sanitize_id("../../etc/passwd"), "______etc_passwd");
        assert!(!sanitize_id("..\\..\\windows").contains('\\'));
        assert_eq!(sanitize_id(""), "clip");
        assert_eq!(sanitize_id("clip-abc_123"), "clip-abc_123");
    }

    #[tokio::test]
    async fn an_index_pointing_outside_the_clip_folder_is_dropped() {
        let dir = scratch("index-escape");
        let clips_dir = dir.join("clips");
        std::fs::create_dir_all(&clips_dir).expect("clips dir");
        let inside = clips_dir.join("kept.mkv");
        let outside = dir.join("escape.mkv");
        std::fs::write(&inside, b"x").expect("inside file");
        std::fs::write(&outside, b"x").expect("outside file");

        let entries = vec![
            clip("escape", "2026-02-01T00:00:00Z", outside.clone()),
            clip("kept", "2026-01-01T00:00:00Z", inside.clone()),
        ];
        write_index_to(&clips_dir, &entries).await.expect("write index");

        let listed = load_index_from(&clips_dir).await;
        assert_eq!(
            listed.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["kept"]
        );
        // the escape row is pruned from disk, not just hidden from the caller
        let raw = read_raw_index(&clips_dir).await;
        assert_eq!(raw.len(), 1);
        assert_eq!(raw[0].id, "kept");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn containment_is_true_only_inside_the_folder() {
        let root = scratch("contain");
        let inside = root.join("clips");
        std::fs::create_dir_all(&inside).expect("clips dir");
        let good = inside.join("one.mkv");
        let outside = root.join("escape.mkv");
        std::fs::write(&good, b"x").expect("inside file");
        std::fs::write(&outside, b"x").expect("outside file");

        assert!(contained(&inside, &good).await);
        assert!(!contained(&inside, &outside).await);
        assert!(!contained(&inside, &inside).await);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn deleting_drops_the_entry_even_when_the_file_is_already_gone() {
        let dir = scratch("delete-gone");
        std::fs::write(dir.join("thumb.jpg"), b"x").expect("thumb");
        let (preview, stamp) = preview_cache_paths_in(&dir, "gone");
        std::fs::create_dir_all(preview.parent().unwrap()).expect("preview dir");
        std::fs::write(&preview, b"webm").expect("preview");
        std::fs::write(&stamp, b"{}").expect("preview stamp");
        let entries = vec![Clip {
            pinned: false,
            source_clip_id: None,
            thumbnail_path: Some(dir.join("thumb.jpg").to_string_lossy().into_owned()),
            ..clip("gone", "2026-01-01T00:00:00Z", dir.join("gone.mkv"))
        }];
        write_index_to(&dir, &entries).await.expect("write index");

        delete_from(&dir, "gone").await.expect("delete");
        assert!(read_raw_index(&dir).await.is_empty());
        assert!(
            !dir.join("thumb.jpg").exists(),
            "the thumbnail goes with it"
        );
        assert!(!preview.exists() && !stamp.exists(), "the preview cache goes with it");

        assert!(delete_from(&dir, "gone").await.is_err(), "and only once");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_known_video_extensions_are_accepted() {
        assert_eq!(
            video_extension(Path::new("/tmp/a.MKV")).as_deref(),
            Some("mkv")
        );
        assert_eq!(
            video_extension(Path::new("/tmp/a.mp4")).as_deref(),
            Some("mp4")
        );
        assert!(video_extension(Path::new("/tmp/a.exe")).is_none());
        assert!(video_extension(Path::new("/tmp/a")).is_none());
    }

    #[test]
    fn ffprobe_duration_is_read_from_its_first_line() {
        assert_eq!(parse_ffprobe_duration("12.345000\n"), Some(12.345));
        assert_eq!(parse_ffprobe_duration("0.5"), Some(0.5));
        assert!(parse_ffprobe_duration("N/A").is_none());
        assert!(parse_ffprobe_duration("0").is_none());
        assert!(parse_ffprobe_duration("").is_none());
    }

    #[test]
    fn a_hotkey_must_parse_to_something_registerable() {
        assert!(parse_hotkey("F8").is_ok());
        assert!(parse_hotkey("Ctrl+Shift+F9").is_ok());
        assert!(parse_hotkey("").is_err());
        assert!(parse_hotkey("   ").is_err());
        assert!(parse_hotkey("not-a-key").is_err());
    }

    #[tokio::test]
    async fn saving_without_obs_reports_the_missing_connection() {
        // nothing listens on port 1, so this is the same failure `clips_save`
        // hands back when OBS is not running
        let error = obs::Client::connect("ws://127.0.0.1:1", "")
            .await
            .expect_err("no OBS on port 1");
        assert!(matches!(error, obs::Error::Transport(_)));
        let surfaced = Error::from(error).to_string();
        assert!(surfaced.contains("127.0.0.1:1"), "{surfaced}");
    }

    #[tokio::test]
    async fn concurrent_saves_coalesce_only_when_the_inflight_clip_covers_the_trigger() {
        let event = std::time::Instant::now();
        assert!(coalesces(event + Duration::from_secs(3), Some(event)));
        assert!(!coalesces(event - Duration::from_millis(1), Some(event)));
        assert!(coalesces(event - Duration::from_millis(1), None));
    }

    #[test]
    fn a_thumbnail_names_the_type_the_bytes_are() {
        assert_eq!(mime_for(Some("jpg")), "image/jpeg");
        assert_eq!(mime_for(Some("png")), "image/png");
        assert_eq!(mime_for(Some("webp")), "image/webp");
        assert_eq!(mime_for(Some("bin")), "image/jpeg");
        assert_eq!(mime_for(None), "image/jpeg");
        assert_eq!(STANDARD.encode([0xff_u8, 0xd8, 0xff]), "/9j/");
    }

    #[tokio::test]
    async fn a_missing_clip_has_no_thumbnail() {
        assert!(matches!(
            thumbnail("no-such-clip").await,
            Err(Error::NotFound(_))
        ));
    }
}

#[cfg(test)]
mod policy_settings_tests {
    use super::*;
    #[test]
    fn old_settings_and_index_entries_migrate_without_losing_fields() {
        let bytes = br#"{"enabled":false,"automatic":false,"obsUrl":"ws://old:4455","obsPassword":"private","hotkey":"F9","ffmpegPath":null}"#;
        let settings = settings_from_bytes(bytes);
        assert!(!settings.enabled); assert!(!settings.automatic); assert_eq!(settings.hotkey, "F9");
        assert_eq!(settings.max_storage_gb, 10.); assert_eq!(settings.retention_days, 30); assert!(settings.auto_trim_events);
        let clip: Clip = serde_json::from_str(r#"{"id":"old","path":"old.mp4","thumbnailPath":null,"createdAt":"2026-01-01T00:00:00Z","durationSec":10,"sizeBytes":1}"#).unwrap();
        assert!(!clip.pinned); assert!(clip.source_clip_id.is_none());
        let view = serde_json::to_value(crate::model::ClipSettingsView::from(settings)).unwrap();
        assert_eq!(view["maxStorageGb"], 10.); assert_eq!(view["retentionDays"], 30); assert_eq!(view["autoTrimEvents"], true);
        for key in ["obsUrl", "obsPassword", "ffmpegPath"] { assert!(view.get(key).is_none()); }
    }
    #[test]
    fn policy_patches_validate_limits_and_preserve_unmentioned_settings() {
        let patched = apply_patch(ClipSettings::default(), ClipSettingsPatch {
            max_storage_gb: Some(2.5), retention_days: Some(7), auto_trim_events: Some(false), ..Default::default()
        }).unwrap();
        assert_eq!(patched.max_storage_gb, 2.5); assert_eq!(patched.retention_days, 7); assert!(!patched.auto_trim_events);
        assert_eq!(patched.hotkey, "F8");
        for bad in [0., -1., f64::NAN, f64::INFINITY, 10001.] {
            assert!(apply_patch(patched.clone(), ClipSettingsPatch { max_storage_gb: Some(bad), ..Default::default() }).is_err());
        }
        assert!(apply_patch(patched, ClipSettingsPatch { retention_days: Some(0), ..Default::default() }).is_err());
    }
}
