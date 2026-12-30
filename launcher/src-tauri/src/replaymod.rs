//! ReplayMod (.mcpr) and rendered replay-video library for Fullmoon Clip Studio.
//!
//! R1 is deliberately a native, lossless foundation:
//! - auto-discovers `replay_recordings/*.mcpr` and `replay_videos/*.mp4`;
//! - parses only allow-listed entries from a ZIP after validating every entry
//!   against traversal, symlink, duplicate-name and decompression-bomb abuse;
//! - injects Fullmoon highlight events into ReplayMod's `markers.json`;
//! - turns one-click camera presets into ReplayMod `timelines.json` keyframes;
//! - keeps the first original file as `<recording>.mcpr.bak`, copies untouched
//!   entries raw (so `recording.tmcpr` is byte-for-byte preserved), and only
//!   then atomically replaces the recording.

use std::{
    collections::HashSet,
    ffi::OsString,
    fs::{File, OpenOptions},
    io::{BufReader, BufWriter, Read, Seek, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio::io::AsyncWriteExt;
use zip::{
    read::ZipArchive, result::ZipError, write::SimpleFileOptions, CompressionMethod, ZipWriter,
};

use crate::{
    atomic,
    error::{Error, Result},
    studio::{self, StudioMarker, StudioMediaImportResult},
};

const REPLAY_RECORDINGS_DIR: &str = "replay_recordings";
const REPLAY_VIDEOS_DIR: &str = "replay_videos";
const ENTRY_META: &str = "metaData.json";
const ENTRY_MARKERS: &str = "markers.json";
const ENTRY_TIMELINES: &str = "timelines.json";
const ENTRY_RECORDING: &str = "recording.tmcpr";
const THUMBNAIL_ENTRIES: &[&str] = &[
    "thumb.jpg",
    "thumb.png",
    "thumbnail.jpg",
    "thumbnail.png",
    "thumb",
];
const THUMB_LEGACY_MAGIC: &[u8] = &[0, 1, 1, 2, 3, 5, 8];

const MAX_ARCHIVE_ENTRIES: usize = 8192;
const MAX_ARCHIVE_UNCOMPRESSED_BYTES: u64 = 64 * 1024 * 1024 * 1024;
const MAX_ARCHIVE_ENTRY_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const MAX_META_BYTES: u64 = 1024 * 1024;
const MAX_MARKERS_BYTES: u64 = 8 * 1024 * 1024;
const MAX_TIMELINES_BYTES: u64 = 16 * 1024 * 1024;
const MAX_THUMBNAIL_BYTES: u64 = 4 * 1024 * 1024;
const MAX_COMPRESSION_RATIO: u64 = 512;
const RATIO_CHECK_MIN_BYTES: u64 = 64 * 1024;
const MAX_HIGHLIGHTS: usize = 1000;
const DEFAULT_DURATION_MS: u64 = 15_000;
const MAX_SCAN_INSTANCES: usize = 256;

// In-game optional ReplayMod bridge (R3, protocol 1). Mirrored by
// pinion-mod `ReplayBridgeProtocol.java` and launcher `bindings.ts`.
const BRIDGE_PROTOCOL: u32 = 1;
const BRIDGE_DIR: &str = "pinion/replaymod-bridge";
const BRIDGE_STATE_FILE: &str = "state.json";
const BRIDGE_EVENTS_FILE: &str = "events.jsonl";
const BRIDGE_TYPE_BRIDGE_READY: &str = "bridge_ready";
const BRIDGE_TYPE_HIGHLIGHT: &str = "highlight";
const BRIDGE_TYPE_PRESET_REQUEST: &str = "preset_request";
const MAX_BRIDGE_STATE_BYTES: u64 = 64 * 1024;
const MAX_BRIDGE_EVENTS_BYTES: u64 = 4 * 1024 * 1024;
const MAX_BRIDGE_EVENTS: usize = 2000;
const MAX_BRIDGE_LINE_BYTES: usize = 4096;
const MAX_BRIDGE_LABEL_CHARS: usize = 80;

static EDIT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// ── wire types (mirror launcher/src/core/bindings.ts) ─────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReplayMediaKind {
    Recording,
    Video,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReplayCameraPreset {
    Orbit,
    Follow,
    CinematicPan,
    DramaticZoom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayPosition {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    #[serde(default)]
    pub yaw: f32,
    #[serde(default)]
    pub pitch: f32,
    #[serde(default)]
    pub roll: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayMediaItem {
    pub id: String,
    pub name: String,
    pub kind: ReplayMediaKind,
    pub path: String,
    pub duration_ms: Option<u64>,
    pub recorded_at_ms: Option<i64>,
    pub minecraft_version: Option<String>,
    pub server_name: Option<String>,
    pub marker_count: usize,
    pub camera_keyframe_count: usize,
    pub has_thumbnail: bool,
    /// True when a first-edit backup is available for “restore original camera”.
    #[serde(default)]
    pub has_backup: bool,
    pub size_bytes: u64,
    pub readable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayMetadata {
    pub singleplayer: bool,
    pub server_name: Option<String>,
    pub duration_ms: u64,
    pub recorded_at_ms: Option<i64>,
    pub minecraft_version: Option<String>,
    pub file_format_version: Option<u32>,
    pub protocol: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayMarker {
    pub label: String,
    pub time_ms: u64,
    pub position: Option<ReplayPosition>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayCameraPath {
    pub timeline: String,
    pub keyframe_count: usize,
    pub start_ms: Option<u64>,
    pub end_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayInspection {
    pub item: ReplayMediaItem,
    pub metadata: Option<ReplayMetadata>,
    pub markers: Vec<ReplayMarker>,
    pub camera_paths: Vec<ReplayCameraPath>,
    pub thumbnail_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayHighlight {
    pub kind: String,
    pub offset_s: f64,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub position: Option<ReplayPosition>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayHighlightRequest {
    pub id: String,
    #[serde(default)]
    pub highlights: Vec<ReplayHighlight>,
    #[serde(default)]
    pub clip_offset_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayPresetRequest {
    pub id: String,
    pub preset: ReplayCameraPreset,
    #[serde(default)]
    pub start_ms: Option<u64>,
    #[serde(default)]
    pub end_ms: Option<u64>,
    #[serde(default)]
    pub focus: Option<[f64; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayEditResult {
    pub id: String,
    pub backup_path: Option<String>,
    pub markers_added: usize,
    pub preset: Option<ReplayCameraPreset>,
    pub camera_keyframes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayStudioRequest {
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayStudioHandoff {
    pub item: ReplayMediaItem,
    /// Valid replay videos join Studio's local-media registry. A raw .mcpr has
    /// no directly playable stream; R4 turns it into media before handoff.
    pub media_bin: StudioMediaImportResult,
    /// Highlight markers converted to the exact Studio timeline marker shape.
    pub markers: Vec<StudioMarker>,
}

/// One line of the optional in-game bridge spool (`pinion/replaymod-bridge/events.jsonl`).
/// The mod writes these only when ReplayMod is installed; the launcher never
/// requires the bridge to exist.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayBridgeEvent {
    pub protocol: u32,
    pub seq: u64,
    #[serde(rename = "type")]
    pub event_type: String,
    pub at_ms: i64,
    #[serde(default)]
    pub offset_ms: Option<u64>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub start_ms: Option<u64>,
    #[serde(default)]
    pub end_ms: Option<u64>,
    #[serde(default)]
    pub replaymod_version: Option<String>,
}

/// What the launcher sees of the in-game bridge. `active: false` with no
/// events is the normal state on a machine without ReplayMod.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayBridgeSnapshot {
    pub active: bool,
    pub protocol: Option<u32>,
    pub replaymod_version: Option<String>,
    pub mod_version: Option<String>,
    pub marker_api: bool,
    pub updated_at_ms: Option<i64>,
    pub events: Vec<ReplayBridgeEvent>,
    /// Lines the reader skipped: malformed JSON, foreign protocol, oversize or over the cap.
    pub discarded: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayBridgeApplyResult {
    pub id: String,
    pub bridge_active: bool,
    pub highlights_requested: usize,
    pub highlights_added: usize,
    pub preset: Option<ReplayCameraPreset>,
    pub camera_keyframes: usize,
    pub backup_path: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BridgeStateFile {
    #[serde(default)]
    protocol: Option<u32>,
    #[serde(default)]
    active: Option<bool>,
    #[serde(default)]
    replaymod_version: Option<String>,
    #[serde(default)]
    mod_version: Option<String>,
    #[serde(default)]
    marker_api: Option<bool>,
    #[serde(default)]
    updated_at_ms: Option<i64>,
}

// ── discovery ─────────────────────────────────────────────────

/// Auto-discover recordings and rendered replay videos under a data root.
/// The root's `instances/*/minecraft` directories are included so ReplayMod's
/// usual per-instance folders are found without asking the user for a path.
pub async fn discover_in(root: &Path) -> Vec<ReplayMediaItem> {
    let mut bases = vec![root.to_path_buf()];
    let instances = root.join("instances");
    if let Ok(mut dir) = tokio::fs::read_dir(&instances).await {
        let mut scanned = 0usize;
        while scanned < MAX_SCAN_INSTANCES {
            let Ok(Some(entry)) = dir.next_entry().await else {
                break;
            };
            let candidate = entry.path();
            if tokio::fs::metadata(&candidate)
                .await
                .map(|m| m.is_dir())
                .unwrap_or(false)
            {
                bases.push(candidate.join("minecraft"));
                scanned += 1;
            }
        }
    }

    let mut candidates = Vec::new();
    for base in bases {
        collect_media_dir(
            &base.join(REPLAY_RECORDINGS_DIR),
            ReplayMediaKind::Recording,
            &mut candidates,
        )
        .await;
        collect_media_dir(
            &base.join(REPLAY_VIDEOS_DIR),
            ReplayMediaKind::Video,
            &mut candidates,
        )
        .await;
    }

    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for (path, kind) in candidates {
        let canonical = std::fs::canonicalize(&path).unwrap_or(path);
        if !seen.insert(canonical.clone()) {
            continue;
        }
        let item = tokio::task::spawn_blocking(move || summarize_media_sync(&canonical, kind))
            .await
            .ok()
            .flatten();
        if let Some(item) = item {
            items.push(item);
        }
    }
    items.sort_by(|a, b| {
        b.recorded_at_ms
            .unwrap_or_default()
            .cmp(&a.recorded_at_ms.unwrap_or_default())
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.path.cmp(&b.path))
    });
    items
}

async fn collect_media_dir(
    dir: &Path,
    kind: ReplayMediaKind,
    out: &mut Vec<(PathBuf, ReplayMediaKind)>,
) {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        let is_file = tokio::fs::metadata(&path)
            .await
            .map(|m| m.is_file())
            .unwrap_or(false);
        if !is_file {
            continue;
        }
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let wanted = match kind {
            ReplayMediaKind::Recording => extension == "mcpr",
            ReplayMediaKind::Video => extension == "mp4",
        };
        if wanted {
            out.push((path, kind));
        }
    }
}

fn summarize_media_sync(path: &Path, kind: ReplayMediaKind) -> Option<ReplayMediaItem> {
    let fs_meta = std::fs::metadata(path).ok()?;
    if !fs_meta.is_file() {
        return None;
    }
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let name = display_name(&canonical);
    let recorded_at_ms = fs_meta.modified().ok().and_then(system_time_ms);
    let id = media_id(&canonical);
    let size_bytes = fs_meta.len();

    match kind {
        ReplayMediaKind::Recording => {
            let mut item = ReplayMediaItem {
                id,
                name,
                kind,
                path: canonical.to_string_lossy().into_owned(),
                duration_ms: None,
                recorded_at_ms,
                minecraft_version: None,
                server_name: None,
                marker_count: 0,
                camera_keyframe_count: 0,
                has_thumbnail: false,
                has_backup: backup_path(&canonical).is_file(),
                size_bytes,
                readable: false,
            };
            if let Ok(snapshot) = snapshot_recording_sync(&canonical) {
                item.duration_ms = Some(snapshot.metadata.duration_ms);
                item.recorded_at_ms = snapshot.metadata.recorded_at_ms.or(item.recorded_at_ms);
                item.minecraft_version = snapshot.metadata.minecraft_version.clone();
                item.server_name = snapshot.metadata.server_name.clone();
                item.marker_count = snapshot.markers.len();
                item.camera_keyframe_count = snapshot.camera_keyframe_count;
                item.has_thumbnail = snapshot.has_thumbnail;
                item.readable = true;
            }
            Some(item)
        }
        ReplayMediaKind::Video => Some(ReplayMediaItem {
            id,
            name,
            kind,
            path: canonical.to_string_lossy().into_owned(),
            duration_ms: None,
            recorded_at_ms,
            minecraft_version: None,
            server_name: None,
            marker_count: 0,
            camera_keyframe_count: 0,
            has_thumbnail: false,
            has_backup: false,
            size_bytes,
            readable: size_bytes > 0,
        }),
    }
}

fn display_name(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.trim().is_empty())
        .or_else(|| path.file_name().and_then(|name| name.to_str()))
        .map(str::to_owned)
        .unwrap_or_else(|| "Replay".to_owned())
}

fn media_id(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    format!(
        "replay-{}",
        uuid::Uuid::new_v3(
            &uuid::Uuid::NAMESPACE_URL,
            canonical.to_string_lossy().as_bytes()
        )
    )
}

fn system_time_ms(time: SystemTime) -> Option<i64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
}

async fn resolve_media_in(root: &Path, id: &str) -> Result<ReplayMediaItem> {
    discover_in(root)
        .await
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| Error::NotFound("replay media".into()))
}

// ── safe ZIP parsing ──────────────────────────────────────────

fn zip_error(error: ZipError) -> Error {
    Error::Invalid(format!("invalid replay archive: {error}"))
}

fn json_error(label: &str, error: serde_json::Error) -> Error {
    Error::Invalid(format!("invalid {label}: {error}"))
}

fn open_archive(path: &Path) -> Result<ZipArchive<BufReader<File>>> {
    let file = File::open(path)?;
    ZipArchive::new(BufReader::new(file)).map_err(zip_error)
}

/// ZIP paths are never extracted here, but rejecting traversal, absolute,
/// drive-qualified, duplicated and symlink entries closes the whole class of
/// archive-confusion bugs before any entry is interpreted.
fn safe_entry_name(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 1024
        || name.contains('\0')
        || name.contains('\\')
        || name.starts_with('/')
    {
        return false;
    }
    let trimmed = name.strip_suffix('/').unwrap_or(name);
    if trimmed.is_empty() {
        return false;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    !trimmed
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
}

fn validate_archive<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<()> {
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(Error::Invalid(
            "replay archive contains too many entries".into(),
        ));
    }
    let mut names = HashSet::with_capacity(archive.len());
    let mut total = 0u64;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(zip_error)?;
        let name = entry.name().to_owned();
        if !safe_entry_name(&name) {
            return Err(Error::Invalid(format!(
                "replay archive contains an unsafe entry name: {name}"
            )));
        }
        if !names.insert(name.clone()) {
            return Err(Error::Invalid(format!(
                "replay archive contains a duplicate entry: {name}"
            )));
        }
        if entry.is_symlink() {
            return Err(Error::Invalid(
                "replay archive contains a symbolic link".into(),
            ));
        }
        if entry.is_dir() {
            continue;
        }
        let size = entry.size();
        if size > MAX_ARCHIVE_ENTRY_BYTES {
            return Err(Error::Invalid(
                "replay archive contains an oversized entry".into(),
            ));
        }
        total = total.saturating_add(size);
        if total > MAX_ARCHIVE_UNCOMPRESSED_BYTES {
            return Err(Error::Invalid(
                "replay archive expands beyond the safe limit".into(),
            ));
        }
    }
    Ok(())
}

/// Read one allow-listed entry with both a declared-size ceiling and an actual
/// read ceiling (`take(limit + 1)`), plus a compression-ratio guard. A forged
/// central directory therefore cannot turn a small ZIP into a memory bomb.
fn read_entry<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    limit: u64,
) -> Result<Option<Vec<u8>>> {
    let entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(zip_error(error)),
    };
    if entry.is_dir() || entry.is_symlink() {
        return Err(Error::Invalid(format!(
            "replay archive entry {name} is not a regular file"
        )));
    }
    let declared = entry.size();
    let compressed = entry.compressed_size();
    if declared > limit {
        return Err(Error::Invalid(format!(
            "replay archive entry {name} is too large"
        )));
    }
    if declared > RATIO_CHECK_MIN_BYTES
        && compressed > 0
        && declared > compressed.saturating_mul(MAX_COMPRESSION_RATIO)
    {
        return Err(Error::Invalid(format!(
            "replay archive entry {name} has an unsafe compression ratio"
        )));
    }
    let capacity = declared.min(limit).min(1024 * 1024) as usize;
    let mut bytes = Vec::with_capacity(capacity);
    entry
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(Error::Invalid(format!(
            "replay archive entry {name} expands beyond the safe limit"
        )));
    }
    Ok(Some(bytes))
}

fn parse_metadata(bytes: &[u8]) -> Result<ReplayMetadata> {
    let value: Value = serde_json::from_slice(bytes).map_err(|e| json_error("metaData.json", e))?;
    let object = value
        .as_object()
        .ok_or_else(|| Error::Invalid("metaData.json is not an object".into()))?;
    if let Some(format) = object.get("fileFormat").and_then(Value::as_str) {
        if !format.eq_ignore_ascii_case("MCPR") {
            return Err(Error::Invalid("metaData.json is not an MCPR replay".into()));
        }
    }
    let duration_ms = match object.get("duration") {
        Some(value) => json_u64(value)
            .ok_or_else(|| Error::Invalid("metaData.json has an invalid duration".into()))?,
        None => 0,
    };
    let recorded_at_ms = object.get("date").and_then(json_i64);
    let minecraft_version = trimmed_string(object.get("mcversion"));
    let server_name = trimmed_string(object.get("customServerName"))
        .or_else(|| trimmed_string(object.get("serverName")));
    let singleplayer = object
        .get("singleplayer")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let file_format_version = object
        .get("fileFormatVersion")
        .and_then(json_u64)
        .and_then(|value| u32::try_from(value).ok());
    let protocol = object
        .get("protocol")
        .and_then(json_i64)
        .and_then(|value| i32::try_from(value).ok());

    Ok(ReplayMetadata {
        singleplayer,
        server_name,
        duration_ms,
        recorded_at_ms,
        minecraft_version,
        file_format_version,
        protocol,
    })
}

fn parse_markers(bytes: &[u8]) -> Result<(Vec<ReplayMarker>, Vec<Value>)> {
    let value: Value = serde_json::from_slice(bytes).map_err(|e| json_error("markers.json", e))?;
    let entries = value
        .as_array()
        .ok_or_else(|| Error::Invalid("markers.json is not an array".into()))?;
    let mut markers = Vec::with_capacity(entries.len());
    for entry in entries {
        let object = entry
            .as_object()
            .ok_or_else(|| Error::Invalid("markers.json contains a non-object marker".into()))?;
        let time_ms = object
            .get("realTimestamp")
            .and_then(json_i64)
            .map(|time| time.max(0) as u64)
            .ok_or_else(|| Error::Invalid("markers.json contains an invalid timestamp".into()))?;
        let marker_value = object.get("value").and_then(Value::as_object);
        let mut label = marker_value
            .and_then(|value| value.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("Marker")
            .trim()
            .to_owned();
        if label.is_empty() {
            label = "Marker".into();
        }
        label = label.chars().take(120).collect();
        let position = marker_value
            .and_then(|value| value.get("position"))
            .and_then(parse_position_value);
        markers.push(ReplayMarker {
            label,
            time_ms,
            position,
        });
    }
    Ok((markers, entries.clone()))
}

fn clamp_world_position(position: [f64; 3]) -> [f64; 3] {
    [
        position[0].clamp(-30_000_000.0, 30_000_000.0),
        position[1].clamp(-4096.0, 4096.0),
        position[2].clamp(-30_000_000.0, 30_000_000.0),
    ]
}

fn parse_position_value(value: &Value) -> Option<ReplayPosition> {
    let object = value.as_object()?;
    let raw = [
        object.get("x")?.as_f64()?,
        object.get("y")?.as_f64()?,
        object.get("z")?.as_f64()?,
    ];
    if !raw.iter().all(|value| value.is_finite()) {
        return None;
    }
    let [x, y, z] = clamp_world_position(raw);
    let yaw = finite_f32(object.get("yaw").and_then(Value::as_f64).unwrap_or(0.0));
    let pitch = finite_f32(object.get("pitch").and_then(Value::as_f64).unwrap_or(0.0));
    let roll = finite_f32(object.get("roll").and_then(Value::as_f64).unwrap_or(0.0));
    Some(ReplayPosition {
        x,
        y,
        z,
        yaw,
        pitch,
        roll,
    })
}

fn parse_timelines(bytes: &[u8]) -> Result<Map<String, Value>> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|e| json_error("timelines.json", e))?;
    let object = value
        .as_object()
        .ok_or_else(|| Error::Invalid("timelines.json is not an object".into()))?;
    if object.len() > 1024 {
        return Err(Error::Invalid(
            "timelines.json contains too many timelines".into(),
        ));
    }
    if object.values().any(|timeline| !timeline.is_array()) {
        return Err(Error::Invalid(
            "timelines.json contains a timeline that is not an array".into(),
        ));
    }
    Ok(object.clone())
}

fn json_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Number(number) => number.as_u64().or_else(|| {
            number
                .as_i64()
                .filter(|value| *value >= 0)
                .map(|value| value as u64)
        }),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn json_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_u64().and_then(|value| i64::try_from(value).ok())),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn trimmed_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| text.chars().take(160).collect())
}

fn finite_f32(value: f64) -> f32 {
    if value.is_finite() {
        let converted = value as f32;
        if converted.is_finite() {
            return converted;
        }
    }
    0.0
}

fn camera_samples(timelines: &Map<String, Value>) -> Vec<CameraSample> {
    let Some(paths) = timelines.get("").and_then(Value::as_array) else {
        return Vec::new();
    };
    let Some(camera_path) = paths.get(1).and_then(Value::as_object) else {
        return Vec::new();
    };
    let Some(keyframes) = camera_path.get("keyframes").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut samples = Vec::new();
    for keyframe in keyframes {
        let Some(time_ms) = keyframe.get("time").and_then(json_u64) else {
            continue;
        };
        let Some(properties) = keyframe.get("properties").and_then(Value::as_object) else {
            continue;
        };
        let Some(position) = properties
            .get("camera:position")
            .and_then(triple_f64)
            .map(clamp_world_position)
        else {
            continue;
        };
        let rotation = properties
            .get("camera:rotation")
            .and_then(triple_f32)
            .unwrap_or([0.0, 0.0, 0.0]);
        samples.push(CameraSample {
            time_ms,
            position,
            rotation,
        });
    }
    samples.sort_by_key(|sample| sample.time_ms);
    samples
}

fn triple_f64(value: &Value) -> Option<[f64; 3]> {
    let array = value.as_array()?;
    if array.len() != 3 {
        return None;
    }
    let result = [array[0].as_f64()?, array[1].as_f64()?, array[2].as_f64()?];
    result
        .iter()
        .all(|value| value.is_finite())
        .then_some(result)
}

fn triple_f32(value: &Value) -> Option<[f32; 3]> {
    triple_f64(value).map(|values| {
        [
            finite_f32(values[0]),
            finite_f32(values[1]),
            finite_f32(values[2]),
        ]
    })
}

fn camera_paths_summary(timelines: &Map<String, Value>) -> Vec<ReplayCameraPath> {
    let mut out = Vec::new();
    for (timeline_key, timeline) in timelines {
        let Some(paths) = timeline.as_array() else {
            continue;
        };
        let display_key = if timeline_key.is_empty() {
            "main".to_owned()
        } else {
            timeline_key.clone()
        };
        for path in paths {
            let Some(keyframes) = path.get("keyframes").and_then(Value::as_array) else {
                continue;
            };
            let camera_times: Vec<u64> = keyframes
                .iter()
                .filter(|keyframe| {
                    keyframe
                        .get("properties")
                        .and_then(|properties| properties.get("camera:position"))
                        .and_then(triple_f64)
                        .is_some()
                })
                .filter_map(|keyframe| keyframe.get("time").and_then(json_u64))
                .collect();
            if camera_times.is_empty() {
                continue;
            }
            out.push(ReplayCameraPath {
                timeline: display_key.clone(),
                keyframe_count: camera_times.len(),
                start_ms: camera_times.iter().copied().min(),
                end_ms: camera_times.iter().copied().max(),
            });
        }
    }
    out
}

// ── archives / snapshots ──────────────────────────────────────

struct RecordingSnapshot {
    metadata: ReplayMetadata,
    markers: Vec<ReplayMarker>,
    timelines: Map<String, Value>,
    camera_keyframe_count: usize,
    has_thumbnail: bool,
}

fn ensure_recording_entry<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<()> {
    let recording = archive
        .by_name(ENTRY_RECORDING)
        .map_err(|error| match error {
            ZipError::FileNotFound => Error::Invalid("replay archive has no recording data".into()),
            other => zip_error(other),
        })?;
    if recording.is_dir() || recording.is_symlink() {
        return Err(Error::Invalid(
            "replay archive recording data is not a regular file".into(),
        ));
    }
    Ok(())
}

fn snapshot_recording_sync(path: &Path) -> Result<RecordingSnapshot> {
    let mut archive = open_archive(path)?;
    validate_archive(&mut archive)?;
    ensure_recording_entry(&mut archive)?;
    let metadata_bytes = read_entry(&mut archive, ENTRY_META, MAX_META_BYTES)?
        .ok_or_else(|| Error::Invalid("replay archive has no metadata".into()))?;
    let metadata = parse_metadata(&metadata_bytes)?;
    let markers = match read_entry(&mut archive, ENTRY_MARKERS, MAX_MARKERS_BYTES)? {
        Some(bytes) => parse_markers(&bytes)?.0,
        None => Vec::new(),
    };
    let timelines = match read_entry(&mut archive, ENTRY_TIMELINES, MAX_TIMELINES_BYTES)? {
        Some(bytes) => parse_timelines(&bytes)?,
        None => Map::new(),
    };
    let camera_keyframe_count = camera_samples(&timelines).len();
    let mut has_thumbnail = false;
    for name in THUMBNAIL_ENTRIES {
        if archive.by_name(name).is_ok() {
            has_thumbnail = true;
            break;
        }
    }
    Ok(RecordingSnapshot {
        metadata,
        markers,
        timelines,
        camera_keyframe_count,
        has_thumbnail,
    })
}

fn read_thumbnail_sync(path: &Path) -> Result<Option<(Vec<u8>, &'static str)>> {
    let mut archive = open_archive(path)?;
    validate_archive(&mut archive)?;
    for name in THUMBNAIL_ENTRIES {
        let Some(bytes) = read_entry(&mut archive, name, MAX_THUMBNAIL_BYTES)? else {
            continue;
        };
        let bytes = if *name == "thumb" && bytes.starts_with(THUMB_LEGACY_MAGIC) {
            bytes[THUMB_LEGACY_MAGIC.len()..].to_vec()
        } else {
            bytes
        };
        if let Some(mime) = image_mime(&bytes) {
            return Ok(Some((bytes, mime)));
        }
    }
    Ok(None)
}

fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn thumbnail_data_url(bytes: &[u8], mime: &str) -> String {
    format!("data:{mime};base64,{}", BASE64.encode(bytes))
}

// ── highlight injection ───────────────────────────────────────

#[derive(Debug, Clone, Copy)]
struct CameraSample {
    time_ms: u64,
    position: [f64; 3],
    rotation: [f32; 3],
}

fn sanitize_kind(raw: &str) -> String {
    let kind: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
        .take(40)
        .collect();
    if kind.is_empty() {
        "highlight".into()
    } else {
        kind
    }
}

fn marker_label(highlight: &ReplayHighlight) -> String {
    let given = highlight
        .label
        .as_deref()
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(|label| label.chars().take(80).collect::<String>());
    given.unwrap_or_else(|| format!("Fullmoon · {}", sanitize_kind(&highlight.kind)))
}

fn sanitize_position(position: ReplayPosition) -> Result<ReplayPosition> {
    let values = [
        position.x,
        position.y,
        position.z,
        f64::from(position.yaw),
        f64::from(position.pitch),
        f64::from(position.roll),
    ];
    if !values.iter().all(|value| value.is_finite()) {
        return Err(Error::Invalid("marker position is not finite".into()));
    }
    Ok(ReplayPosition {
        x: position.x.clamp(-30_000_000.0, 30_000_000.0),
        y: position.y.clamp(-4096.0, 4096.0),
        z: position.z.clamp(-30_000_000.0, 30_000_000.0),
        yaw: finite_f32(f64::from(position.yaw).clamp(-1_000_000.0, 1_000_000.0)),
        pitch: finite_f32(f64::from(position.pitch).clamp(-1_000_000.0, 1_000_000.0)),
        roll: finite_f32(f64::from(position.roll).clamp(-1_000_000.0, 1_000_000.0)),
    })
}

fn nearest_camera_position(snapshot: &RecordingSnapshot, time_ms: u64) -> Option<ReplayPosition> {
    let samples = camera_samples(&snapshot.timelines);
    if let Some(sample) = samples
        .iter()
        .min_by_key(|sample| sample.time_ms.abs_diff(time_ms))
    {
        return Some(ReplayPosition {
            x: sample.position[0],
            y: sample.position[1],
            z: sample.position[2],
            yaw: sample.rotation[0],
            pitch: sample.rotation[1],
            roll: sample.rotation[2],
        });
    }
    snapshot
        .markers
        .iter()
        .filter_map(|marker| {
            marker
                .position
                .clone()
                .map(|position| (marker.time_ms.abs_diff(time_ms), position))
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, position)| position)
        .or(Some(ReplayPosition {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
        }))
}

fn marker_entry(label: &str, time_ms: u64, position: &ReplayPosition) -> Value {
    json!({
        "realTimestamp": time_ms,
        "value": {
            "name": label,
            "position": {
                "x": position.x,
                "y": position.y,
                "z": position.z,
                "yaw": position.yaw,
                "pitch": position.pitch,
                "roll": position.roll,
            }
        }
    })
}

fn existing_marker_matches(entry: &Value, label: &str, time_ms: u64) -> bool {
    let time = entry
        .get("realTimestamp")
        .and_then(json_i64)
        .map(|value| value.max(0) as u64);
    let name = entry
        .get("value")
        .and_then(|value| value.get("name"))
        .and_then(Value::as_str)
        .map(str::trim);
    time == Some(time_ms) && name == Some(label)
}

fn inject_markers_into_value(
    snapshot: &RecordingSnapshot,
    raw_markers: &[Value],
    request: &ReplayHighlightRequest,
) -> Result<(Vec<Value>, usize)> {
    if request.highlights.len() > MAX_HIGHLIGHTS {
        return Err(Error::Invalid("too many highlight events".into()));
    }
    let mut markers = raw_markers.to_vec();
    let duration = snapshot.metadata.duration_ms;
    let mut added = 0usize;

    for highlight in &request.highlights {
        if !highlight.offset_s.is_finite() {
            return Err(Error::Invalid("highlight offset is not finite".into()));
        }
        let local_ms = (highlight.offset_s.max(0.0) * 1000.0).round();
        if local_ms > u64::MAX as f64 {
            return Err(Error::Invalid("highlight offset is too large".into()));
        }
        let mut time_ms = request.clip_offset_ms.saturating_add(local_ms as u64);
        if duration > 0 {
            time_ms = time_ms.min(duration);
        }
        let label = marker_label(highlight);
        if markers
            .iter()
            .any(|entry| existing_marker_matches(entry, &label, time_ms))
        {
            continue;
        }
        let position = match &highlight.position {
            Some(position) => sanitize_position(position.clone())?,
            None => nearest_camera_position(snapshot, time_ms)
                .ok_or_else(|| Error::Invalid("could not determine a marker position".into()))?,
        };
        markers.push(marker_entry(&label, time_ms, &position));
        added += 1;
    }

    Ok((markers, added))
}

// ── one-click camera presets ──────────────────────────────────

#[derive(Debug, Clone, Copy)]
struct CameraAnchor {
    center: [f64; 3],
    yaw: f32,
}

#[derive(Debug, Clone, Copy)]
struct CameraPose {
    position: [f64; 3],
    rotation: [f32; 3],
}

#[derive(Debug, Clone, Copy)]
struct CameraKey {
    time_ms: u64,
    pose: CameraPose,
}

fn sanitize_focus(focus: [f64; 3]) -> Result<[f64; 3]> {
    if !focus.iter().all(|value| value.is_finite()) {
        return Err(Error::Invalid("camera focus is not finite".into()));
    }
    Ok([
        focus[0].clamp(-30_000_000.0, 30_000_000.0),
        focus[1].clamp(-4096.0, 4096.0),
        focus[2].clamp(-30_000_000.0, 30_000_000.0),
    ])
}

fn derive_anchor(snapshot: &RecordingSnapshot, focus: Option<[f64; 3]>) -> Result<CameraAnchor> {
    let samples = camera_samples(&snapshot.timelines);
    let yaw = samples
        .first()
        .map(|sample| sample.rotation[0])
        .filter(|value| value.is_finite())
        .unwrap_or(0.0);
    if let Some(focus) = focus {
        return Ok(CameraAnchor {
            center: sanitize_focus(focus)?,
            yaw,
        });
    }
    if !samples.is_empty() {
        let count = samples.len() as f64;
        let mut sum = [0.0_f64; 3];
        for sample in &samples {
            let position = clamp_world_position(sample.position);
            for axis in 0..3 {
                sum[axis] += position[axis];
            }
        }
        let center = [sum[0] / count, sum[1] / count, sum[2] / count];
        return Ok(CameraAnchor {
            center: clamp_world_position(center),
            yaw,
        });
    }
    if let Some(position) = snapshot
        .markers
        .iter()
        .filter_map(|marker| marker.position.as_ref())
        .next()
    {
        return Ok(CameraAnchor {
            center: [position.x, position.y, position.z],
            yaw: position.yaw,
        });
    }
    Ok(CameraAnchor {
        center: [0.0, 64.0, 0.0],
        yaw: 0.0,
    })
}

fn forward_from_yaw(yaw_deg: f32) -> [f64; 3] {
    let yaw = f64::from(yaw_deg).to_radians();
    [-yaw.sin(), 0.0, yaw.cos()]
}

fn right_from_yaw(yaw_deg: f32) -> [f64; 3] {
    let yaw = f64::from(yaw_deg).to_radians();
    [yaw.cos(), 0.0, yaw.sin()]
}

fn look_at(from: [f64; 3], target: [f64; 3]) -> [f32; 3] {
    let dx = target[0] - from[0];
    let dy = target[1] - from[1];
    let dz = target[2] - from[2];
    let horizontal = (dx * dx + dz * dz).sqrt();
    let yaw = (-dx).atan2(dz).to_degrees();
    let pitch = (-dy).atan2(horizontal.max(1e-9)).to_degrees();
    [finite_f32(yaw), finite_f32(pitch), 0.0]
}

fn add_scaled(base: [f64; 3], direction: [f64; 3], scale: f64) -> [f64; 3] {
    [
        base[0] + direction[0] * scale,
        base[1] + direction[1] * scale,
        base[2] + direction[2] * scale,
    ]
}

fn sample_polyline(points: &[(u64, [f64; 3])], fraction: f64) -> [f64; 3] {
    if points.is_empty() {
        return [0.0, 64.0, 0.0];
    }
    if points.len() == 1 {
        return points[0].1;
    }
    let first_time = points[0].0;
    let last_time = points[points.len() - 1].0;
    if last_time > first_time {
        let wanted = first_time as f64 + fraction * (last_time - first_time) as f64;
        for index in 0..points.len() - 1 {
            let (start_time, start) = points[index];
            let (end_time, end) = points[index + 1];
            if wanted <= end_time as f64 || index + 2 == points.len() {
                let span = end_time.saturating_sub(start_time) as f64;
                let local = if span <= f64::EPSILON {
                    0.0
                } else {
                    ((wanted - start_time as f64) / span).clamp(0.0, 1.0)
                };
                return [
                    start[0] + (end[0] - start[0]) * local,
                    start[1] + (end[1] - start[1]) * local,
                    start[2] + (end[2] - start[2]) * local,
                ];
            }
        }
    }
    let scaled = fraction.clamp(0.0, 1.0) * (points.len() - 1) as f64;
    let index = scaled.floor() as usize;
    let next = (index + 1).min(points.len() - 1);
    let local = scaled - index as f64;
    let start = points[index].1;
    let end = points[next].1;
    [
        start[0] + (end[0] - start[0]) * local,
        start[1] + (end[1] - start[1]) * local,
        start[2] + (end[2] - start[2]) * local,
    ]
}

fn orbit_poses(anchor: CameraAnchor) -> Vec<(f64, CameraPose)> {
    let radius = 7.0_f64;
    let height = 3.0_f64;
    let pitch = (height / radius).atan().to_degrees();
    [0.0, 60.0, 120.0, 180.0, 240.0, 300.0, 360.0]
        .into_iter()
        .map(|offset| {
            let angle = f64::from(anchor.yaw) + offset;
            let radians = angle.to_radians();
            let position = [
                anchor.center[0] + radius * radians.sin(),
                anchor.center[1] + height,
                anchor.center[2] - radius * radians.cos(),
            ];
            (
                offset / 360.0,
                CameraPose {
                    position,
                    rotation: [finite_f32(angle), finite_f32(pitch), 0.0],
                },
            )
        })
        .collect()
}

fn follow_poses(
    anchor: CameraAnchor,
    snapshot: &RecordingSnapshot,
    focus_given: bool,
) -> Vec<(f64, CameraPose)> {
    let fractions = [0.0, 0.25, 0.5, 0.75, 1.0];
    let forward = forward_from_yaw(anchor.yaw);
    let mut marker_path: Vec<(u64, [f64; 3])> = snapshot
        .markers
        .iter()
        .filter_map(|marker| {
            marker.position.as_ref().map(|position| {
                (
                    marker.time_ms,
                    clamp_world_position([position.x, position.y, position.z]),
                )
            })
        })
        .collect();
    marker_path.sort_by_key(|(time, _)| *time);

    let targets: Vec<[f64; 3]> = if !focus_given && marker_path.len() >= 2 {
        fractions
            .iter()
            .map(|fraction| sample_polyline(&marker_path, *fraction))
            .collect()
    } else {
        fractions
            .iter()
            .map(|fraction| {
                let local = 0.5 - fraction;
                add_scaled(anchor.center, forward, local * 5.0)
            })
            .collect()
    };

    fractions
        .iter()
        .enumerate()
        .map(|(index, fraction)| {
            let target = targets[index];
            let previous = targets[index.saturating_sub(1)];
            let next = targets[(index + 1).min(targets.len() - 1)];
            let mut direction = [
                next[0] - previous[0],
                next[1] - previous[1],
                next[2] - previous[2],
            ];
            let length = (direction[0] * direction[0]
                + direction[1] * direction[1]
                + direction[2] * direction[2])
                .sqrt();
            if length > 1e-6 {
                direction = [
                    direction[0] / length,
                    direction[1] / length,
                    direction[2] / length,
                ];
            } else {
                direction = forward;
            }
            let mut position = add_scaled(target, direction, -5.5);
            position[1] += 2.6;
            (
                *fraction,
                CameraPose {
                    position,
                    rotation: look_at(position, target),
                },
            )
        })
        .collect()
}

fn cinematic_pan_poses(anchor: CameraAnchor) -> Vec<(f64, CameraPose)> {
    let fractions = [0.0, 0.33, 0.67, 1.0];
    let forward = forward_from_yaw(anchor.yaw);
    let right = right_from_yaw(anchor.yaw);
    fractions
        .iter()
        .map(|fraction| {
            let mut position = add_scaled(anchor.center, forward, -(11.0 - 1.5 * fraction));
            position = add_scaled(position, right, -5.0 + 10.0 * fraction);
            position[1] += 2.4;
            (
                *fraction,
                CameraPose {
                    position,
                    rotation: look_at(position, anchor.center),
                },
            )
        })
        .collect()
}

fn dramatic_zoom_poses(anchor: CameraAnchor) -> Vec<(f64, CameraPose)> {
    let fractions = [0.0, 0.3, 0.65, 1.0];
    let radii = [16.0, 11.0, 7.0, 4.5];
    let forward = forward_from_yaw(anchor.yaw);
    fractions
        .iter()
        .zip(radii)
        .map(|(fraction, radius)| {
            let mut position = add_scaled(anchor.center, forward, -radius);
            position[1] += radius * 0.22;
            (
                *fraction,
                CameraPose {
                    position,
                    rotation: look_at(position, anchor.center),
                },
            )
        })
        .collect()
}

fn unwrap_yaws(poses: &mut [(f64, CameraPose)]) {
    let mut previous = poses
        .first()
        .map(|(_, pose)| f64::from(pose.rotation[0]))
        .unwrap_or(0.0);
    for (_, pose) in poses.iter_mut() {
        let mut yaw = f64::from(pose.rotation[0]);
        while yaw - previous > 180.0 {
            yaw -= 360.0;
        }
        while yaw - previous < -180.0 {
            yaw += 360.0;
        }
        pose.rotation[0] = finite_f32(yaw);
        previous = yaw;
    }
}

fn push_camera_key(keys: &mut Vec<CameraKey>, time_ms: u64, pose: CameraPose) {
    if let Some(last) = keys.last_mut() {
        if last.time_ms == time_ms {
            *last = CameraKey { time_ms, pose };
            return;
        }
    }
    keys.push(CameraKey { time_ms, pose });
}

fn build_preset_timeline(
    snapshot: &RecordingSnapshot,
    request: &ReplayPresetRequest,
) -> Result<(Value, usize)> {
    let duration = if snapshot.metadata.duration_ms > 0 {
        snapshot.metadata.duration_ms
    } else {
        DEFAULT_DURATION_MS
    };
    if duration < 100 {
        return Err(Error::Invalid(
            "the replay is too short for a camera preset".into(),
        ));
    }
    let start_ms = match request.start_ms {
        Some(value) if value < duration => value,
        Some(_) => return Err(Error::Invalid("camera start is outside the replay".into())),
        None => 0,
    };
    let end_ms = match request.end_ms {
        Some(value) if value > start_ms => value.min(duration),
        Some(_) => return Err(Error::Invalid("camera range is empty".into())),
        None => duration,
    };
    if end_ms <= start_ms {
        return Err(Error::Invalid("camera range is empty".into()));
    }
    if end_ms - start_ms < 100 {
        return Err(Error::Invalid(
            "the camera range is too short for a preset".into(),
        ));
    }

    let anchor = derive_anchor(snapshot, request.focus)?;
    let mut poses = match request.preset {
        ReplayCameraPreset::Orbit => orbit_poses(anchor),
        ReplayCameraPreset::Follow => follow_poses(anchor, snapshot, request.focus.is_some()),
        ReplayCameraPreset::CinematicPan => cinematic_pan_poses(anchor),
        ReplayCameraPreset::DramaticZoom => dramatic_zoom_poses(anchor),
    };
    unwrap_yaws(&mut poses);
    if poses.len() < 2 {
        return Err(Error::Invalid("camera preset produced no path".into()));
    }

    let mut keys = Vec::with_capacity(poses.len() + 2);
    if start_ms > 0 {
        push_camera_key(&mut keys, 0, poses[0].1);
    }
    for (fraction, pose) in &poses {
        let span = (end_ms - start_ms) as f64;
        let time_ms = start_ms + (span * fraction.clamp(0.0, 1.0)).round() as u64;
        push_camera_key(&mut keys, time_ms.min(end_ms), *pose);
    }
    if end_ms < duration {
        push_camera_key(&mut keys, duration, poses[poses.len() - 1].1);
    }
    if keys.len() < 2 {
        return Err(Error::Invalid(
            "camera preset produced too few keyframes".into(),
        ));
    }
    let key_count = keys.len();

    let time_keyframes: Vec<Value> = keys
        .iter()
        .map(|key| {
            json!({
                "time": key.time_ms,
                "properties": { "timestamp": key.time_ms }
            })
        })
        .collect();
    let position_keyframes: Vec<Value> = keys
        .iter()
        .map(|key| {
            json!({
                "time": key.time_ms,
                "properties": {
                    "camera:position": key.pose.position,
                    "camera:rotation": key.pose.rotation
                }
            })
        })
        .collect();
    let segments = vec![0u32; key_count - 1];
    let timeline = json!([
        {
            "keyframes": time_keyframes,
            "segments": segments.clone(),
            "interpolators": [{
                "type": "linear",
                "properties": ["timestamp"]
            }]
        },
        {
            "keyframes": position_keyframes,
            "segments": segments,
            "interpolators": [{
                "type": "cubic-spline",
                "properties": ["camera:position", "camera:rotation"]
            }]
        }
    ]);
    Ok((timeline, key_count))
}

// ── durable rewrite ───────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecordingFingerprint {
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
}

fn recording_fingerprint<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<RecordingFingerprint> {
    let entry = archive
        .by_name(ENTRY_RECORDING)
        .map_err(|error| match error {
            ZipError::FileNotFound => Error::Invalid("replay archive has no recording data".into()),
            other => zip_error(other),
        })?;
    Ok(RecordingFingerprint {
        crc32: entry.crc32(),
        compressed_size: entry.compressed_size(),
        uncompressed_size: entry.size(),
    })
}

fn limit_for_entry(name: &str) -> u64 {
    match name {
        ENTRY_META => MAX_META_BYTES,
        ENTRY_MARKERS => MAX_MARKERS_BYTES,
        ENTRY_TIMELINES => MAX_TIMELINES_BYTES,
        _ => MAX_MARKERS_BYTES,
    }
}

fn write_rewritten_zip(
    original: &Path,
    temp: &Path,
    replacements: &[(String, Vec<u8>)],
) -> Result<()> {
    let result = (|| -> Result<()> {
        let mut source = open_archive(original)?;
        validate_archive(&mut source)?;
        ensure_recording_entry(&mut source)?;
        let before = recording_fingerprint(&mut source)?;

        let temp_file = OpenOptions::new().write(true).create_new(true).open(temp)?;
        {
            let mut writer = ZipWriter::new(BufWriter::new(temp_file));
            for index in 0..source.len() {
                let entry = source.by_index(index).map_err(zip_error)?;
                let name = entry.name().to_owned();
                if replacements
                    .iter()
                    .any(|(replacement, _)| *replacement == name)
                {
                    continue;
                }
                // Raw copy keeps every untouched entry's compressed bytes and
                // CRC verbatim; recording.tmcpr is never decompressed here.
                writer.raw_copy_file(entry).map_err(zip_error)?;
            }
            let options = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .unix_permissions(0o644);
            for (name, bytes) in replacements {
                writer
                    .start_file(name.as_str(), options)
                    .map_err(zip_error)?;
                writer.write_all(bytes)?;
            }
            let mut buffered = writer.finish().map_err(zip_error)?;
            buffered.flush()?;
            let file = buffered
                .into_inner()
                .map_err(|_| Error::Invalid("could not flush replay archive".into()))?;
            file.sync_all()?;
        }

        let mut verify = open_archive(temp)?;
        validate_archive(&mut verify)?;
        ensure_recording_entry(&mut verify)?;
        let after = recording_fingerprint(&mut verify)?;
        if before != after {
            return Err(Error::Invalid(
                "recording data would not be preserved; refusing replacement".into(),
            ));
        }
        for (name, expected) in replacements {
            let actual = read_entry(&mut verify, name, limit_for_entry(name))?
                .ok_or_else(|| Error::Invalid(format!("rewritten archive lost {name}")))?;
            if &actual != expected {
                return Err(Error::Invalid(format!(
                    "rewritten archive failed verification for {name}"
                )));
            }
        }
        Ok(())
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}

fn backup_path(original: &Path) -> PathBuf {
    let mut name: OsString = original
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_else(|| OsString::from("replay.mcpr"));
    name.push(".bak");
    original.with_file_name(name)
}

fn temp_path(original: &Path) -> PathBuf {
    let mut name: OsString = original
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_else(|| OsString::from("replay.mcpr"));
    name.push(format!(".fullmoon-{}.part", uuid::Uuid::new_v4().simple()));
    original.with_file_name(name)
}

async fn ensure_backup(original: &Path) -> Result<PathBuf> {
    let backup = backup_path(original);
    match tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&backup)
        .await
    {
        Ok(mut destination) => {
            let copied = async {
                let mut source = tokio::fs::File::open(original).await?;
                tokio::io::copy(&mut source, &mut destination).await?;
                destination.flush().await?;
                destination.sync_all().await?;
                Ok::<(), std::io::Error>(())
            }
            .await;
            if let Err(error) = copied {
                let _ = tokio::fs::remove_file(&backup).await;
                return Err(error.into());
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let metadata = tokio::fs::symlink_metadata(&backup).await?;
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(Error::Invalid(
                    "replay backup path is not a regular file".into(),
                ));
            }
        }
        Err(error) => return Err(error.into()),
    }
    Ok(backup)
}

async fn rewrite_recording(
    original: &Path,
    replacements: Vec<(&'static str, Vec<u8>)>,
) -> Result<PathBuf> {
    let temp = temp_path(original);
    let original_for_write = original.to_path_buf();
    let temp_for_write = temp.clone();
    let replacements: Vec<(String, Vec<u8>)> = replacements
        .into_iter()
        .map(|(name, bytes)| (name.to_owned(), bytes))
        .collect();
    let written = tokio::task::spawn_blocking(move || {
        write_rewritten_zip(&original_for_write, &temp_for_write, &replacements)
    })
    .await
    .map_err(|error| Error::Invalid(format!("replay archive task failed: {error}")))?;
    if let Err(error) = written {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(error);
    }

    let backup = match ensure_backup(original).await {
        Ok(backup) => backup,
        Err(error) => {
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(error);
        }
    };
    if let Err(error) = atomic::replace_prepared(&temp, original).await {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(error);
    }
    Ok(backup)
}

// ── library operations ────────────────────────────────────────

pub async fn inspect_in(root: &Path, id: &str) -> Result<ReplayInspection> {
    let item = resolve_media_in(root, id).await?;
    if item.kind == ReplayMediaKind::Video {
        return Ok(ReplayInspection {
            item,
            metadata: None,
            markers: Vec::new(),
            camera_paths: Vec::new(),
            thumbnail_data_url: None,
        });
    }
    let path = PathBuf::from(&item.path);
    let (snapshot, thumbnail) = tokio::task::spawn_blocking(move || {
        let snapshot = snapshot_recording_sync(&path)?;
        let thumbnail = read_thumbnail_sync(&path)?;
        Ok::<_, Error>((snapshot, thumbnail))
    })
    .await
    .map_err(|error| Error::Invalid(format!("replay inspection task failed: {error}")))??;
    let camera_paths = camera_paths_summary(&snapshot.timelines);
    Ok(ReplayInspection {
        item,
        metadata: Some(snapshot.metadata),
        markers: snapshot.markers,
        camera_paths,
        thumbnail_data_url: thumbnail.map(|(bytes, mime)| thumbnail_data_url(&bytes, mime)),
    })
}

pub async fn thumbnail_in(root: &Path, id: &str) -> Result<Option<String>> {
    let item = resolve_media_in(root, id).await?;
    if item.kind == ReplayMediaKind::Video {
        return Ok(None);
    }
    let path = PathBuf::from(&item.path);
    let thumbnail = tokio::task::spawn_blocking(move || read_thumbnail_sync(&path))
        .await
        .map_err(|error| Error::Invalid(format!("replay thumbnail task failed: {error}")))??;
    Ok(thumbnail.map(|(bytes, mime)| thumbnail_data_url(&bytes, mime)))
}

pub async fn inject_highlights_in(
    root: &Path,
    request: ReplayHighlightRequest,
) -> Result<ReplayEditResult> {
    let _guard = EDIT_LOCK.lock().await;
    let item = resolve_media_in(root, &request.id).await?;
    if item.kind != ReplayMediaKind::Recording || !item.readable {
        return Err(Error::Invalid(
            "only readable ReplayMod recordings can receive markers".into(),
        ));
    }
    let path = PathBuf::from(&item.path);
    let snapshot_path = path.clone();
    let (snapshot, raw_markers) = tokio::task::spawn_blocking(move || {
        let snapshot = snapshot_recording_sync(&snapshot_path)?;
        let raw_markers = {
            let mut archive = open_archive(&snapshot_path)?;
            validate_archive(&mut archive)?;
            match read_entry(&mut archive, ENTRY_MARKERS, MAX_MARKERS_BYTES)? {
                Some(bytes) => parse_markers(&bytes)?.1,
                None => Vec::new(),
            }
        };
        Ok::<_, Error>((snapshot, raw_markers))
    })
    .await
    .map_err(|error| Error::Invalid(format!("replay marker task failed: {error}")))??;

    let (markers, added) = inject_markers_into_value(&snapshot, &raw_markers, &request)?;
    if added == 0 {
        return Ok(ReplayEditResult {
            id: item.id,
            backup_path: None,
            markers_added: 0,
            preset: None,
            camera_keyframes: snapshot.camera_keyframe_count,
        });
    }
    let encoded = serde_json::to_vec(&Value::Array(markers))?;
    let backup = rewrite_recording(&path, vec![(ENTRY_MARKERS, encoded)]).await?;
    Ok(ReplayEditResult {
        id: item.id,
        backup_path: Some(backup.to_string_lossy().into_owned()),
        markers_added: added,
        preset: None,
        camera_keyframes: snapshot.camera_keyframe_count,
    })
}

pub async fn apply_preset_in(
    root: &Path,
    request: ReplayPresetRequest,
) -> Result<ReplayEditResult> {
    let _guard = EDIT_LOCK.lock().await;
    let item = resolve_media_in(root, &request.id).await?;
    if item.kind != ReplayMediaKind::Recording || !item.readable {
        return Err(Error::Invalid(
            "only readable ReplayMod recordings can receive camera presets".into(),
        ));
    }
    let path = PathBuf::from(&item.path);
    let snapshot_path = path.clone();
    let snapshot = tokio::task::spawn_blocking(move || snapshot_recording_sync(&snapshot_path))
        .await
        .map_err(|error| Error::Invalid(format!("replay preset task failed: {error}")))??;
    let (timeline, keyframes) = build_preset_timeline(&snapshot, &request)?;
    let mut timelines = snapshot.timelines.clone();
    timelines.insert(String::new(), timeline);
    let encoded = serde_json::to_vec(&Value::Object(timelines))?;
    let backup = rewrite_recording(&path, vec![(ENTRY_TIMELINES, encoded)]).await?;
    Ok(ReplayEditResult {
        id: item.id,
        backup_path: Some(backup.to_string_lossy().into_owned()),
        markers_added: 0,
        preset: Some(request.preset),
        camera_keyframes: keyframes,
    })
}

pub async fn restore_camera_in(root: &Path, id: &str) -> Result<ReplayEditResult> {
    let _guard = EDIT_LOCK.lock().await;
    let item = resolve_media_in(root, id).await?;
    if item.kind != ReplayMediaKind::Recording || !item.readable {
        return Err(Error::Invalid(
            "only readable ReplayMod recordings can restore the original camera".into(),
        ));
    }
    let original = PathBuf::from(&item.path);
    let backup = backup_path(&original);
    let backup_meta = tokio::fs::symlink_metadata(&backup).await.map_err(|_| {
        Error::Invalid("no original camera backup is available".into())
    })?;
    if !backup_meta.file_type().is_file() {
        return Err(Error::Invalid(
            "original camera backup is not a regular file".into(),
        ));
    }

    // Copy to an exclusively-created sibling, validate it with the same safe
    // ZIP rules as every other write, then atomically replace the recording.
    let temp = temp_path(&original);
    let copied = async {
        let mut source = tokio::fs::File::open(&backup).await?;
        let mut target = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .await?;
        tokio::io::copy(&mut source, &mut target).await?;
        target.flush().await?;
        target.sync_all().await?;
        Ok::<_, Error>(())
    }
    .await;
    if let Err(error) = copied {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(error);
    }

    let check_path = temp.clone();
    let validated = tokio::task::spawn_blocking(move || {
        let mut archive = open_archive(&check_path)?;
        validate_archive(&mut archive)?;
        ensure_recording_entry(&mut archive)?;
        Ok::<_, Error>(())
    })
    .await
    .map_err(|error| Error::Invalid(format!("replay restore task failed: {error}")))?;
    if let Err(error) = validated {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(error);
    }
    if let Err(error) = atomic::replace_prepared(&temp, &original).await {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(error);
    }

    let snapshot_path = original.clone();
    let camera_keyframes = tokio::task::spawn_blocking(move || {
        snapshot_recording_sync(&snapshot_path).map(|snapshot| snapshot.camera_keyframe_count)
    })
    .await
    .map_err(|error| Error::Invalid(format!("replay restore task failed: {error}")))??;

    Ok(ReplayEditResult {
        id: item.id,
        backup_path: Some(backup.to_string_lossy().into_owned()),
        markers_added: 0,
        preset: None,
        camera_keyframes,
    })
}

fn replay_reveal_command(path: &Path) -> tokio::process::Command {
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

pub async fn reveal_in(root: &Path, id: Option<&str>) -> Result<()> {
    let target = if let Some(id) = id.map(str::trim).filter(|id| !id.is_empty()) {
        PathBuf::from(resolve_media_in(root, id).await?.path)
    } else {
        let recordings = root.join(REPLAY_RECORDINGS_DIR);
        if recordings.is_dir() {
            recordings
        } else {
            root.to_path_buf()
        }
    };
    let mut command = replay_reveal_command(&target);
    command.spawn().map(|_| ()).map_err(Error::from)
}

fn replay_marker_to_studio(item_id: &str, index: usize, marker: &ReplayMarker) -> StudioMarker {
    let kind = marker
        .label
        .strip_prefix("Fullmoon · ")
        .map(str::trim)
        .filter(|kind| !kind.is_empty())
        .unwrap_or("replay")
        .to_owned();
    StudioMarker {
        id: format!("{item_id}-marker-{index}"),
        time: marker.time_ms as f64 / 1000.0,
        label: marker.label.clone(),
        kind,
    }
}

pub async fn send_to_studio_in(
    root: &Path,
    request: ReplayStudioRequest,
) -> Result<ReplayStudioHandoff> {
    let item = resolve_media_in(root, &request.id).await?;
    let markers = if item.kind == ReplayMediaKind::Recording && item.readable {
        let path = PathBuf::from(&item.path);
        let markers = tokio::task::spawn_blocking(move || {
            Ok::<_, Error>(snapshot_recording_sync(&path)?.markers)
        })
        .await
        .map_err(|error| Error::Invalid(format!("replay handoff task failed: {error}")))??;
        markers
            .iter()
            .enumerate()
            .map(|(index, marker)| replay_marker_to_studio(&item.id, index, marker))
            .collect()
    } else {
        Vec::new()
    };
    let media_bin = if item.kind == ReplayMediaKind::Video {
        studio::import_media_in(root, std::slice::from_ref(&item.path)).await?
    } else {
        StudioMediaImportResult::default()
    };
    Ok(ReplayStudioHandoff {
        item,
        media_bin,
        markers,
    })
}

// ── optional in-game ReplayMod bridge (R3) ────────────────────

fn bridge_bases(root: &Path) -> Vec<PathBuf> {
    let mut bases = vec![root.to_path_buf()];
    let instances = root.join("instances");
    if let Ok(entries) = std::fs::read_dir(&instances) {
        let mut scanned = 0usize;
        for entry in entries.flatten() {
            if scanned >= MAX_SCAN_INSTANCES {
                break;
            }
            let candidate = entry.path();
            if candidate.is_dir() {
                bases.push(candidate.join("minecraft"));
                scanned += 1;
            }
        }
    }
    bases
}

/// Reads a whole regular file only when it fits the limit. Anything that is
/// not a plain file (symlink, directory, device) is treated as absent.
fn read_bridge_file(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() || meta.len() > limit {
        return None;
    }
    let file = File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > limit {
        return None;
    }
    Some(bytes)
}

/// Reads the newest `limit` bytes of a growing spool plus a flag that the
/// first line may be partial and must be dropped.
fn read_bridge_tail(path: &Path, limit: u64) -> Option<(Vec<u8>, bool)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let len = meta.len();
    let truncated = len > limit;
    let mut file = File::open(path).ok()?;
    if truncated {
        file.seek(std::io::SeekFrom::Start(len - limit)).ok()?;
    }
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes).ok()?;
    Some((bytes, truncated))
}

fn parse_bridge_events(bytes: &[u8], truncated: bool) -> (Vec<ReplayBridgeEvent>, usize) {
    let text = String::from_utf8_lossy(bytes);
    let mut events = Vec::new();
    let mut discarded = 0usize;
    for (index, raw) in text.split('\n').enumerate() {
        if truncated && index == 0 {
            continue; // the tail read starts mid-line
        }
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.len() > MAX_BRIDGE_LINE_BYTES {
            discarded += 1;
            continue;
        }
        match serde_json::from_str::<ReplayBridgeEvent>(line) {
            Ok(event) if event.protocol == BRIDGE_PROTOCOL && event.seq >= 1 => events.push(event),
            Ok(_) => discarded += 1,
            Err(_) => discarded += 1,
        }
    }
    (events, discarded)
}

fn bridge_snapshot_sync(root: &Path) -> ReplayBridgeSnapshot {
    let mut snapshot = ReplayBridgeSnapshot::default();
    for base in bridge_bases(root) {
        let dir = base.join(BRIDGE_DIR);
        if let Some(bytes) = read_bridge_file(&dir.join(BRIDGE_STATE_FILE), MAX_BRIDGE_STATE_BYTES) {
            if let Ok(state) = serde_json::from_slice::<BridgeStateFile>(&bytes) {
                if state.protocol == Some(BRIDGE_PROTOCOL) {
                    snapshot.protocol = Some(BRIDGE_PROTOCOL);
                    snapshot.active |= state.active.unwrap_or(false);
                    snapshot.marker_api |= state.marker_api.unwrap_or(false);
                    if snapshot.replaymod_version.is_none() {
                        snapshot.replaymod_version = state.replaymod_version;
                    }
                    if snapshot.mod_version.is_none() {
                        snapshot.mod_version = state.mod_version;
                    }
                    if snapshot.updated_at_ms.is_none() {
                        snapshot.updated_at_ms = state.updated_at_ms;
                    }
                }
            }
        }
        if let Some((bytes, truncated)) =
            read_bridge_tail(&dir.join(BRIDGE_EVENTS_FILE), MAX_BRIDGE_EVENTS_BYTES)
        {
            let (mut events, discarded) = parse_bridge_events(&bytes, truncated);
            snapshot.discarded += discarded;
            snapshot.events.append(&mut events);
        }
    }
    snapshot
        .events
        .sort_by_key(|event| (event.at_ms, event.seq));
    if snapshot.events.len() > MAX_BRIDGE_EVENTS {
        let overflow = snapshot.events.len() - MAX_BRIDGE_EVENTS;
        snapshot.events.drain(..overflow);
        snapshot.discarded += overflow;
    }
    snapshot
}

/// Reads the optional in-game bridge spool. Missing bridge is `active: false`
/// with no error — ReplayMod may not be installed at all.
pub async fn bridge_snapshot_in(root: &Path) -> ReplayBridgeSnapshot {
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || bridge_snapshot_sync(&root))
        .await
        .unwrap_or_default()
}

/// Position of a bridge event inside one recording, or `None` when the event
/// belongs to another session. The mod stamps `atMs` with the wall clock and
/// ReplayMod writes the recording start into `metaData.date`, so the delta is
/// the position in the replay; a recording without a date falls back to the
/// mod's own session offset.
fn bridge_event_offset_ms(event: &ReplayBridgeEvent, metadata: &ReplayMetadata) -> Option<u64> {
    let duration = metadata.duration_ms;
    match metadata.recorded_at_ms {
        Some(recorded) => {
            let delta = event.at_ms - recorded;
            if delta < 0 {
                return None;
            }
            let offset = delta as u64;
            if duration > 0 && offset > duration {
                return None;
            }
            Some(offset)
        }
        None => {
            let offset = event.offset_ms?;
            Some(if duration > 0 {
                offset.min(duration)
            } else {
                offset
            })
        }
    }
}

fn bridge_preset_range(
    start_ms: Option<u64>,
    end_ms: Option<u64>,
    duration_ms: u64,
) -> (Option<u64>, Option<u64>) {
    let start = match start_ms {
        Some(value) if value > 0 && (duration_ms == 0 || value < duration_ms) => Some(value),
        _ => None,
    };
    let end = match end_ms {
        Some(value) if value > 0 => Some(if duration_ms > 0 {
            value.min(duration_ms)
        } else {
            value
        }),
        _ => None,
    };
    match (start, end) {
        (Some(first), Some(last)) if last > first && last - first >= 100 => (Some(first), Some(last)),
        (None, Some(last)) if last >= 100 => (None, Some(last)),
        _ => (None, None),
    }
}

struct BridgePlan {
    highlights: Vec<ReplayHighlight>,
    preset: Option<(ReplayCameraPreset, Option<u64>, Option<u64>)>,
}

fn bridge_plan(snapshot: &ReplayBridgeSnapshot, metadata: &ReplayMetadata) -> BridgePlan {
    let mut plan = BridgePlan {
        highlights: Vec::new(),
        preset: None,
    };
    let mut seen: HashSet<(String, u64)> = HashSet::new();
    let mut latest_at = i64::MIN;
    for event in &snapshot.events {
        let Some(offset_ms) = bridge_event_offset_ms(event, metadata) else {
            continue;
        };
        match event.event_type.as_str() {
            BRIDGE_TYPE_HIGHLIGHT => {
                if plan.highlights.len() >= MAX_HIGHLIGHTS {
                    continue;
                }
                let kind = event
                    .kind
                    .as_deref()
                    .map(sanitize_kind)
                    .unwrap_or_else(|| "highlight".into());
                if !seen.insert((kind.clone(), offset_ms)) {
                    continue;
                }
                let label = event
                    .label
                    .as_deref()
                    .map(str::trim)
                    .filter(|label| !label.is_empty())
                    .map(|label| label.chars().take(MAX_BRIDGE_LABEL_CHARS).collect::<String>());
                plan.highlights.push(ReplayHighlight {
                    kind,
                    offset_s: offset_ms as f64 / 1000.0,
                    label,
                    position: None,
                });
            }
            BRIDGE_TYPE_PRESET_REQUEST => {
                let Some(preset) = event.preset.as_deref().and_then(parse_preset_name) else {
                    continue;
                };
                if event.at_ms < latest_at {
                    continue;
                }
                latest_at = event.at_ms;
                let (start, end) =
                    bridge_preset_range(event.start_ms, event.end_ms, metadata.duration_ms);
                plan.preset = Some((preset, start, end));
            }
            _ => {}
        }
    }
    plan
}

fn parse_preset_name(raw: &str) -> Option<ReplayCameraPreset> {
    serde_json::from_value(Value::String(raw.to_owned())).ok()
}

/// Applies recorded in-game events through the same lossless marker/preset
/// editors the UI uses. With no bridge directory, or no event inside the
/// recording window, nothing is written and the original stays untouched.
pub async fn apply_bridge_in(root: &Path, id: &str) -> Result<ReplayBridgeApplyResult> {
    let item = resolve_media_in(root, id).await?;
    if item.kind != ReplayMediaKind::Recording || !item.readable {
        return Err(Error::Invalid(
            "only readable ReplayMod recordings can apply bridge events".into(),
        ));
    }
    let snapshot = bridge_snapshot_in(root).await;
    let path = PathBuf::from(&item.path);
    let snapshot_path = path.clone();
    let metadata = tokio::task::spawn_blocking(move || {
        Ok::<_, Error>(snapshot_recording_sync(&snapshot_path)?.metadata)
    })
    .await
    .map_err(|error| Error::Invalid(format!("replay bridge task failed: {error}")))??;

    let plan = bridge_plan(&snapshot, &metadata);
    let highlights_requested = plan.highlights.len();
    let mut highlights_added = 0usize;
    let mut camera_keyframes = 0usize;
    let mut backup_path = None;

    if highlights_requested > 0 {
        let applied = inject_highlights_in(
            root,
            ReplayHighlightRequest {
                id: item.id.clone(),
                highlights: plan.highlights,
                clip_offset_ms: 0,
            },
        )
        .await?;
        highlights_added = applied.markers_added;
        camera_keyframes = applied.camera_keyframes;
        backup_path = applied.backup_path;
    }

    let mut preset_applied = None;
    if let Some((preset, start_ms, end_ms)) = plan.preset {
        // Same floor as build_preset_timeline: a recording shorter than 100 ms
        // cannot carry a camera path, so the preset is skipped, not an error.
        if metadata.duration_ms == 0 || metadata.duration_ms >= 100 {
            let applied = apply_preset_in(
                root,
                ReplayPresetRequest {
                    id: item.id.clone(),
                    preset,
                    start_ms,
                    end_ms,
                    focus: None,
                },
            )
            .await?;
            preset_applied = applied.preset;
            camera_keyframes = applied.camera_keyframes;
            if applied.backup_path.is_some() {
                backup_path = applied.backup_path;
            }
        }
    }

    Ok(ReplayBridgeApplyResult {
        id: item.id,
        bridge_active: snapshot.active,
        highlights_requested,
        highlights_added,
        preset: preset_applied,
        camera_keyframes,
        backup_path,
    })
}

// ── Tauri commands ────────────────────────────────────────────

#[tauri::command]
pub async fn replaymod_list() -> Result<Vec<ReplayMediaItem>> {
    Ok(discover_in(&crate::paths::root()).await)
}

#[tauri::command]
pub async fn replaymod_inspect(id: String) -> Result<ReplayInspection> {
    inspect_in(&crate::paths::root(), &id).await
}

#[tauri::command]
pub async fn replaymod_thumbnail(id: String) -> Result<Option<String>> {
    thumbnail_in(&crate::paths::root(), &id).await
}

#[tauri::command]
pub async fn replaymod_apply_preset(req: ReplayPresetRequest) -> Result<ReplayEditResult> {
    apply_preset_in(&crate::paths::root(), req).await
}

#[tauri::command]
pub async fn replaymod_inject_highlights(req: ReplayHighlightRequest) -> Result<ReplayEditResult> {
    inject_highlights_in(&crate::paths::root(), req).await
}

#[tauri::command]
pub async fn replaymod_send_to_studio(req: ReplayStudioRequest) -> Result<ReplayStudioHandoff> {
    send_to_studio_in(&crate::paths::root(), req).await
}

#[tauri::command]
pub async fn replaymod_restore_camera(id: String) -> Result<ReplayEditResult> {
    restore_camera_in(&crate::paths::root(), &id).await
}

#[tauri::command]
pub async fn replaymod_reveal(id: Option<String>) -> Result<()> {
    reveal_in(&crate::paths::root(), id.as_deref()).await
}

#[tauri::command]
pub async fn replaymod_bridge_status() -> Result<ReplayBridgeSnapshot> {
    Ok(bridge_snapshot_in(&crate::paths::root()).await)
}

#[tauri::command]
pub async fn replaymod_bridge_apply(id: String) -> Result<ReplayBridgeApplyResult> {
    apply_bridge_in(&crate::paths::root(), &id).await
}

// ── tests ─────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::io::Cursor;

    const VALID_FIXTURE: &[u8] = include_bytes!("../tests/fixtures/replaymod-valid.mcpr");

    struct TempWorkspace {
        root: PathBuf,
    }

    impl TempWorkspace {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "fullmoon-replaymod-{tag}-{}",
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::create_dir_all(root.join(REPLAY_RECORDINGS_DIR)).unwrap();
            std::fs::create_dir_all(root.join(REPLAY_VIDEOS_DIR)).unwrap();
            Self { root }
        }

        fn write_fixture(&self, name: &str) -> PathBuf {
            let path = self.root.join(REPLAY_RECORDINGS_DIR).join(name);
            std::fs::write(&path, VALID_FIXTURE).unwrap();
            path
        }
    }

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn zip_entry_bytes(path: &Path, entry: &str) -> Vec<u8> {
        let mut archive = open_archive(path).unwrap();
        read_entry(&mut archive, entry, MAX_TIMELINES_BYTES)
            .unwrap()
            .unwrap_or_default()
    }

    fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut cursor);
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            for (name, bytes) in entries {
                writer.start_file(*name, options).unwrap();
                writer.write_all(bytes).unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[tokio::test]
    async fn discovers_and_reads_a_real_mcpr_fixture() {
        let workspace = TempWorkspace::new("discover");
        let recording = workspace.write_fixture("fullmoon-session.mcpr");
        std::fs::write(
            workspace.root.join(REPLAY_VIDEOS_DIR).join("rendered.mp4"),
            b"not-empty",
        )
        .unwrap();
        let instance_videos = workspace
            .root
            .join("instances")
            .join("demo")
            .join("minecraft")
            .join(REPLAY_VIDEOS_DIR);
        std::fs::create_dir_all(&instance_videos).unwrap();
        std::fs::write(instance_videos.join("instance-render.mp4"), b"not-empty").unwrap();

        let items = discover_in(&workspace.root).await;
        assert_eq!(items.len(), 3);
        assert!(items
            .iter()
            .any(|item| item.kind == ReplayMediaKind::Video && item.name == "instance-render"));

        let replay = items
            .iter()
            .find(|item| item.kind == ReplayMediaKind::Recording)
            .expect("recording discovered");
        assert!(replay.readable);
        assert_eq!(replay.name, "fullmoon-session");
        assert_eq!(replay.duration_ms, Some(12_000));
        assert_eq!(replay.minecraft_version.as_deref(), Some("1.21.4"));
        assert_eq!(replay.server_name.as_deref(), Some("Fullmoon"));
        assert_eq!(replay.marker_count, 2);
        assert_eq!(replay.camera_keyframe_count, 3);
        assert!(replay.has_thumbnail);

        let video = items
            .iter()
            .find(|item| item.kind == ReplayMediaKind::Video && item.name == "rendered")
            .expect("video discovered");
        assert_eq!(video.name, "rendered");
        assert!(video.readable);

        let inspection = inspect_in(&workspace.root, &replay.id).await.unwrap();
        assert_eq!(inspection.metadata.unwrap().duration_ms, 12_000);
        assert_eq!(inspection.markers.len(), 2);
        assert_eq!(inspection.markers[0].label, "Existing marker");
        assert_eq!(inspection.camera_paths.len(), 2);
        assert!(inspection
            .thumbnail_data_url
            .as_deref()
            .unwrap()
            .starts_with("data:image/jpeg;base64,"));
        let from_thumb_api = thumbnail_in(&workspace.root, &replay.id).await.unwrap();
        assert_eq!(from_thumb_api, inspection.thumbnail_data_url);

        // The fixture is a genuine ZIP with the expected raw recording bytes.
        let fingerprints = recording_fingerprint(&mut open_archive(&recording).unwrap()).unwrap();
        assert_eq!(fingerprints.uncompressed_size, 55);
        assert!(zip_entry_bytes(&recording, ENTRY_RECORDING).starts_with(&[0, 0, 0, 0]));
    }

    #[tokio::test]
    async fn injects_fullmoon_markers_and_preserves_recording_and_backup() {
        let workspace = TempWorkspace::new("markers");
        let recording = workspace.write_fixture("markers.mcpr");
        let original = std::fs::read(&recording).unwrap();
        let original_recording = zip_entry_bytes(&recording, ENTRY_RECORDING);
        let original_fingerprint =
            recording_fingerprint(&mut open_archive(&recording).unwrap()).unwrap();
        let original_meta = zip_entry_bytes(&recording, ENTRY_META);
        let original_thumb = zip_entry_bytes(&recording, "thumb.jpg");

        let item = discover_in(&workspace.root).await.remove(0);
        let result = inject_highlights_in(
            &workspace.root,
            ReplayHighlightRequest {
                id: item.id,
                highlights: vec![
                    ReplayHighlight {
                        kind: "boss".into(),
                        offset_s: 1.25,
                        label: None,
                        position: None,
                    },
                    // Duplicate of the fixture's existing Fullmoon marker: must not duplicate.
                    ReplayHighlight {
                        kind: "kill".into(),
                        offset_s: 7.5,
                        label: None,
                        position: None,
                    },
                    ReplayHighlight {
                        kind: "clutch".into(),
                        offset_s: 4.0,
                        label: Some("마지막 클러치".into()),
                        position: Some(ReplayPosition {
                            x: 21.0,
                            y: 64.0,
                            z: 9.0,
                            yaw: 90.0,
                            pitch: 12.0,
                            roll: 0.0,
                        }),
                    },
                ],
                clip_offset_ms: 500,
            },
        )
        .await
        .unwrap();

        assert_eq!(result.markers_added, 2);
        let backup = result.backup_path.expect("backup path");
        assert_eq!(std::fs::read(&backup).unwrap(), original);
        assert!(backup.ends_with("markers.mcpr.bak"));

        let markers = parse_markers(&zip_entry_bytes(&recording, ENTRY_MARKERS))
            .unwrap()
            .0;
        assert_eq!(markers.len(), 4);
        assert!(markers
            .iter()
            .any(|marker| marker.label == "Existing marker"));
        assert!(markers
            .iter()
            .any(|marker| marker.label == "Fullmoon · boss" && marker.time_ms == 1750));
        assert!(markers
            .iter()
            .any(|marker| marker.label == "마지막 클러치" && marker.time_ms == 4500));
        assert_eq!(
            zip_entry_bytes(&recording, ENTRY_RECORDING),
            original_recording
        );
        assert_eq!(
            recording_fingerprint(&mut open_archive(&recording).unwrap()).unwrap(),
            original_fingerprint
        );
        assert_eq!(zip_entry_bytes(&recording, ENTRY_META), original_meta);
        assert_eq!(zip_entry_bytes(&recording, "thumb.jpg"), original_thumb);

        // Re-running the same injection is idempotent and keeps the first backup.
        let item = discover_in(&workspace.root).await.remove(0);
        let second = inject_highlights_in(
            &workspace.root,
            ReplayHighlightRequest {
                id: item.id,
                highlights: vec![ReplayHighlight {
                    kind: "boss".into(),
                    offset_s: 1.25,
                    label: None,
                    position: None,
                }],
                clip_offset_ms: 500,
            },
        )
        .await
        .unwrap();
        assert_eq!(second.markers_added, 0);
        assert!(second.backup_path.is_none());
        assert_eq!(std::fs::read(&backup).unwrap(), original);
    }

    #[tokio::test]
    async fn all_four_presets_generate_replaymod_timeline_keyframes() {
        for preset in [
            ReplayCameraPreset::Orbit,
            ReplayCameraPreset::Follow,
            ReplayCameraPreset::CinematicPan,
            ReplayCameraPreset::DramaticZoom,
        ] {
            let workspace = TempWorkspace::new(&format!("preset-{preset:?}"));
            let recording = workspace.write_fixture("preset.mcpr");
            let original_recording = zip_entry_bytes(&recording, ENTRY_RECORDING);
            let original_backup = std::fs::read(&recording).unwrap();
            let original_snapshot = snapshot_recording_sync(&recording).unwrap();
            let original_anchor = derive_anchor(&original_snapshot, None).unwrap().center;
            let item = discover_in(&workspace.root).await.remove(0);

            let result = apply_preset_in(
                &workspace.root,
                ReplayPresetRequest {
                    id: item.id,
                    preset,
                    start_ms: None,
                    end_ms: None,
                    focus: None,
                },
            )
            .await
            .unwrap();
            assert_eq!(result.preset, Some(preset));
            assert!(result.camera_keyframes >= 4);
            assert_eq!(
                std::fs::read(result.backup_path.unwrap()).unwrap(),
                original_backup
            );
            assert_eq!(
                zip_entry_bytes(&recording, ENTRY_RECORDING),
                original_recording
            );

            let timelines = parse_timelines(&zip_entry_bytes(&recording, ENTRY_TIMELINES)).unwrap();
            assert!(
                timelines.contains_key("secondary"),
                "other timelines preserved"
            );
            let main = timelines.get("").unwrap().as_array().unwrap();
            assert_eq!(
                main.len(),
                2,
                "ReplayMod main timeline has time + camera paths"
            );

            let time_path = main[0].as_object().unwrap();
            let time_kfs = time_path["keyframes"].as_array().unwrap();
            assert!(time_kfs.len() >= 4);
            assert_eq!(
                time_path["segments"].as_array().unwrap().len(),
                time_kfs.len() - 1
            );
            assert_eq!(time_path["interpolators"][0]["type"], "linear");

            let camera_path = main[1].as_object().unwrap();
            let camera_kfs = camera_path["keyframes"].as_array().unwrap();
            assert_eq!(camera_kfs.len(), result.camera_keyframes);
            assert_eq!(
                camera_path["segments"].as_array().unwrap().len(),
                camera_kfs.len() - 1
            );
            assert_eq!(camera_path["interpolators"][0]["type"], "cubic-spline");
            for (index, keyframe) in camera_kfs.iter().enumerate() {
                let properties = keyframe["properties"].as_object().unwrap();
                let position = triple_f64(&properties["camera:position"]).unwrap();
                let rotation = triple_f64(&properties["camera:rotation"]).unwrap();
                assert!(position.iter().all(|value| value.is_finite()));
                assert!(rotation.iter().all(|value| value.is_finite()));
                if index > 0 {
                    let previous = camera_kfs[index - 1]["time"].as_u64().unwrap();
                    let current = keyframe["time"].as_u64().unwrap();
                    assert!(current > previous, "keyframe times strictly increase");
                }
            }

            let samples = camera_samples(&timelines);
            assert_eq!(samples.len(), result.camera_keyframes);
            match preset {
                ReplayCameraPreset::Orbit => {
                    let first = samples.first().unwrap().position;
                    let middle = samples[samples.len() / 2].position;
                    assert!(
                        (first[0] - middle[0]).abs() > 1.0 || (first[2] - middle[2]).abs() > 1.0
                    );
                }
                ReplayCameraPreset::Follow => {
                    let first = samples.first().unwrap().position;
                    let last = samples.last().unwrap().position;
                    let moved =
                        ((first[0] - last[0]).powi(2) + (first[2] - last[2]).powi(2)).sqrt();
                    assert!(moved > 1.0, "follow preset must move");
                }
                ReplayCameraPreset::CinematicPan => {
                    let first = samples.first().unwrap();
                    let last = samples.last().unwrap();
                    assert!((first.rotation[0] - last.rotation[0]).abs() > 2.0);
                }
                ReplayCameraPreset::DramaticZoom => {
                    let first = samples.first().unwrap().position;
                    let last = samples.last().unwrap().position;
                    let distance = |point: [f64; 3]| {
                        ((point[0] - original_anchor[0]).powi(2)
                            + (point[1] - original_anchor[1]).powi(2)
                            + (point[2] - original_anchor[2]).powi(2))
                        .sqrt()
                    };
                    assert!(distance(last) < distance(first));
                }
            }
        }
    }

    #[test]
    fn traversal_and_zip_bombs_are_rejected_before_reading() {
        let traversal = build_zip(&[
            (ENTRY_META, br#"{"fileFormat":"MCPR","duration":1000}"#),
            ("../escape.json", b"no"),
            (ENTRY_RECORDING, b"data"),
        ]);
        let mut archive = ZipArchive::new(Cursor::new(traversal)).unwrap();
        let error = validate_archive(&mut archive).unwrap_err().to_string();
        assert!(error.contains("unsafe entry"));

        let absolute = build_zip(&[
            (ENTRY_META, br#"{"fileFormat":"MCPR","duration":1000}"#),
            ("/tmp/escape.json", b"no"),
            (ENTRY_RECORDING, b"data"),
        ]);
        assert!(validate_archive(&mut ZipArchive::new(Cursor::new(absolute)).unwrap()).is_err());

        // 2 MiB of repeated zeroes compresses far beyond the 512:1 guard.
        let mut bomb_bytes = vec![b' '; 2 * 1024 * 1024];
        bomb_bytes[80] = b'0';
        let bomb = build_zip(&[
            (ENTRY_META, br#"{"fileFormat":"MCPR","duration":1000}"#),
            (ENTRY_MARKERS, &bomb_bytes),
            (ENTRY_RECORDING, b"data"),
        ]);
        let mut archive = ZipArchive::new(Cursor::new(bomb)).unwrap();
        validate_archive(&mut archive).unwrap();
        let error = read_entry(&mut archive, ENTRY_MARKERS, MAX_MARKERS_BYTES)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("compression ratio") || error.contains("safe limit"),
            "unexpected error: {error}"
        );
    }

    #[tokio::test]
    async fn invalid_edit_leaves_original_and_directory_clean() {
        let workspace = TempWorkspace::new("atomic");
        let recording = workspace.write_fixture("atomic.mcpr");
        let original = std::fs::read(&recording).unwrap();
        let item = discover_in(&workspace.root).await.remove(0);

        let error = apply_preset_in(
            &workspace.root,
            ReplayPresetRequest {
                id: item.id,
                preset: ReplayCameraPreset::Orbit,
                start_ms: Some(20_000),
                end_ms: Some(30_000),
                focus: None,
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("outside"));
        assert_eq!(std::fs::read(&recording).unwrap(), original);
        assert!(!backup_path(&recording).exists());
        let leftovers: Vec<_> = std::fs::read_dir(workspace.root.join(REPLAY_RECORDINGS_DIR))
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains(".part"))
            .collect();
        assert!(leftovers.is_empty(), "temporary archive was not cleaned up");
    }

    #[tokio::test]
    async fn studio_handoff_exposes_markers_and_media_bin_contract() {
        let workspace = TempWorkspace::new("studio");
        let recording = workspace.write_fixture("studio.mcpr");
        let item = discover_in(&workspace.root).await.remove(0);
        let handoff = send_to_studio_in(&workspace.root, ReplayStudioRequest { id: item.id })
            .await
            .unwrap();
        assert!(handoff.media_bin.assets.is_empty());
        assert_eq!(handoff.markers.len(), 2);
        assert_eq!(handoff.markers[0].time, 2.5);
        assert_eq!(handoff.markers[0].label, "Existing marker");
        assert_eq!(handoff.markers[1].kind, "kill");
        assert_eq!(handoff.item.path, recording.to_string_lossy());
    }

    #[tokio::test]
    async fn restore_camera_returns_to_the_first_original_without_losing_data() {
        let workspace = TempWorkspace::new("restore");
        let recording = workspace.write_fixture("restore.mcpr");
        let original = std::fs::read(&recording).unwrap();
        let original_recording = zip_entry_bytes(&recording, ENTRY_RECORDING);
        let item = discover_in(&workspace.root).await.remove(0);
        assert!(!item.has_backup);

        let applied = apply_preset_in(
            &workspace.root,
            ReplayPresetRequest {
                id: item.id.clone(),
                preset: ReplayCameraPreset::Orbit,
                start_ms: None,
                end_ms: None,
                focus: None,
            },
        )
        .await
        .unwrap();
        assert!(applied.backup_path.is_some());
        let after_apply = discover_in(&workspace.root).await;
        assert!(after_apply[0].has_backup, "a backup enables restore in the UI");

        let restored = restore_camera_in(&workspace.root, &item.id).await.unwrap();
        assert!(restored.preset.is_none());
        assert_eq!(std::fs::read(&recording).unwrap(), original);
        assert_eq!(
            zip_entry_bytes(&recording, ENTRY_RECORDING),
            original_recording
        );
        let leftovers: Vec<_> = std::fs::read_dir(workspace.root.join(REPLAY_RECORDINGS_DIR))
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains(".part"))
            .collect();
        assert!(leftovers.is_empty(), "restore temp file was not cleaned up");
    }

    // ── R3 optional in-game ReplayMod bridge ─────────────────

    const BRIDGE_EVENTS_FIXTURE: &str =
        include_str!("../tests/fixtures/replaymod-bridge-events.jsonl");
    const BRIDGE_STATE_FIXTURE: &str = include_str!("../tests/fixtures/replaymod-bridge-state.json");

    fn write_bridge(workspace: &TempWorkspace, events: &str, state: &str) {
        let dir = workspace.root.join(BRIDGE_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(BRIDGE_EVENTS_FILE), events).unwrap();
        std::fs::write(dir.join(BRIDGE_STATE_FILE), state).unwrap();
    }

    #[tokio::test]
    async fn bridge_snapshot_reads_the_shared_protocol_one_fixture() {
        let workspace = TempWorkspace::new("bridge-fixture");
        write_bridge(&workspace, BRIDGE_EVENTS_FIXTURE, BRIDGE_STATE_FIXTURE);

        let snapshot = bridge_snapshot_in(&workspace.root).await;
        assert!(snapshot.active);
        assert_eq!(snapshot.protocol, Some(BRIDGE_PROTOCOL));
        assert_eq!(snapshot.replaymod_version.as_deref(), Some("2.6.11"));
        assert_eq!(snapshot.mod_version.as_deref(), Some("1.0.0"));
        assert!(snapshot.marker_api);
        assert_eq!(snapshot.updated_at_ms, Some(1_798_598_409_000));
        assert_eq!(snapshot.discarded, 0);
        assert_eq!(snapshot.events.len(), 4);
        assert_eq!(snapshot.events[0].event_type, BRIDGE_TYPE_BRIDGE_READY);
        assert_eq!(snapshot.events[1].event_type, BRIDGE_TYPE_HIGHLIGHT);
        assert_eq!(snapshot.events[1].kind.as_deref(), Some("kill"));
        assert_eq!(snapshot.events[1].label.as_deref(), Some("보스 처치"));
        assert_eq!(snapshot.events[2].event_type, BRIDGE_TYPE_PRESET_REQUEST);
        assert_eq!(snapshot.events[2].preset.as_deref(), Some("follow"));
        assert_eq!(snapshot.events[3].seq, 4);
    }

    #[tokio::test]
    async fn bridge_snapshot_finds_instance_minecraft_directories() {
        let workspace = TempWorkspace::new("bridge-instance");
        let dir = workspace
            .root
            .join("instances")
            .join("fullmoon")
            .join("minecraft")
            .join(BRIDGE_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(BRIDGE_EVENTS_FILE), BRIDGE_EVENTS_FIXTURE).unwrap();
        std::fs::write(dir.join(BRIDGE_STATE_FILE), BRIDGE_STATE_FIXTURE).unwrap();

        let snapshot = bridge_snapshot_in(&workspace.root).await;
        assert!(snapshot.active);
        assert_eq!(snapshot.events.len(), 4);
    }

    #[tokio::test]
    async fn bridge_snapshot_skips_malformed_foreign_and_oversized_lines() {
        let workspace = TempWorkspace::new("bridge-junk");
        let mut events = String::new();
        events.push_str("not json\n");
        events.push_str("{\"protocol\":2,\"seq\":1,\"type\":\"highlight\",\"atMs\":1}\n");
        events.push_str(&format!(
            "{{\"protocol\":1,\"seq\":2,\"type\":\"highlight\",\"atMs\":1,\"label\":\"{}\"}}\n",
            "a".repeat(MAX_BRIDGE_LINE_BYTES)
        ));
        events.push_str(
            "{\"protocol\":1,\"seq\":3,\"type\":\"highlight\",\"atMs\":1798598401000,\"kind\":\"manual\"}\n",
        );
        write_bridge(&workspace, &events, "{\"protocol\":2,\"active\":true}");

        let snapshot = bridge_snapshot_in(&workspace.root).await;
        assert!(!snapshot.active, "a future bridge state must not activate the bridge");
        assert_eq!(snapshot.protocol, None);
        assert_eq!(snapshot.events.len(), 1);
        assert_eq!(snapshot.events[0].seq, 3);
        assert!(snapshot.discarded >= 3);
    }

    #[test]
    fn bridge_tail_parser_drops_the_partial_first_line() {
        let bytes: &[u8] = b"{\"protocol\":1,\"seq\":1,\"type\":\"highlight\",\"atMs\":1,\"k\n\
            {\"protocol\":1,\"seq\":2,\"type\":\"highlight\",\"atMs\":2}\n";
        let (events, discarded) = parse_bridge_events(bytes, true);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].seq, 2);
        assert_eq!(discarded, 0);

        let (whole, discarded) = parse_bridge_events(bytes, false);
        assert_eq!(whole.len(), 1);
        assert_eq!(discarded, 1);
    }

    #[test]
    fn bridge_preset_range_falls_back_to_the_whole_replay_when_invalid() {
        assert_eq!(
            bridge_preset_range(Some(1000), Some(11000), 12000),
            (Some(1000), Some(11000))
        );
        assert_eq!(bridge_preset_range(Some(0), Some(0), 12000), (None, None));
        assert_eq!(bridge_preset_range(Some(5000), Some(4000), 12000), (None, None));
        assert_eq!(
            bridge_preset_range(Some(20000), Some(30000), 12000),
            (None, Some(12000))
        );
        assert_eq!(
            bridge_preset_range(None, Some(12000), 12000),
            (None, Some(12000))
        );
        assert_eq!(bridge_preset_range(None, Some(40), 12000), (None, None));
    }

    #[tokio::test]
    async fn missing_bridge_is_inactive_and_apply_leaves_the_recording_untouched() {
        let workspace = TempWorkspace::new("bridge-absent");
        let recording = workspace.write_fixture("no-bridge.mcpr");
        let original = std::fs::read(&recording).unwrap();
        let item = discover_in(&workspace.root).await.remove(0);

        let snapshot = bridge_snapshot_in(&workspace.root).await;
        assert!(!snapshot.active);
        assert!(snapshot.events.is_empty());
        assert_eq!(snapshot.discarded, 0);

        let result = apply_bridge_in(&workspace.root, &item.id).await.unwrap();
        assert!(!result.bridge_active);
        assert_eq!(result.highlights_requested, 0);
        assert_eq!(result.highlights_added, 0);
        assert!(result.preset.is_none());
        assert!(result.backup_path.is_none());
        assert_eq!(std::fs::read(&recording).unwrap(), original);
        assert!(!backup_path(&recording).exists());
    }

    #[tokio::test]
    async fn apply_bridge_injects_windowed_highlights_and_the_latest_preset_losslessly() {
        let workspace = TempWorkspace::new("bridge-apply");
        let recording = workspace.write_fixture("bridge.mcpr");
        let original_entry = zip_entry_bytes(&recording, ENTRY_RECORDING);
        write_bridge(&workspace, BRIDGE_EVENTS_FIXTURE, BRIDGE_STATE_FIXTURE);
        let item = discover_in(&workspace.root).await.remove(0);

        let applied = apply_bridge_in(&workspace.root, &item.id).await.unwrap();
        assert!(applied.bridge_active);
        assert_eq!(applied.highlights_requested, 2);
        assert_eq!(applied.highlights_added, 2);
        assert_eq!(applied.preset, Some(ReplayCameraPreset::Follow));
        assert!(applied.camera_keyframes >= 2);
        assert!(applied.backup_path.is_some());
        assert_eq!(zip_entry_bytes(&recording, ENTRY_RECORDING), original_entry);

        let inspected = inspect_in(&workspace.root, &item.id).await.unwrap();
        let labels: Vec<_> = inspected
            .markers
            .iter()
            .map(|marker| (marker.label.as_str(), marker.time_ms))
            .collect();
        assert!(labels.contains(&("보스 처치", 4000)));
        assert!(labels.contains(&("마지막 클러치", 9000)));
        assert_eq!(
            inspected
                .markers
                .iter()
                .filter(|marker| marker.label == "보스 처치")
                .count(),
            1
        );
        assert!(!inspected.camera_paths.is_empty());

        // A second apply must not duplicate markers.
        let again = apply_bridge_in(&workspace.root, &item.id).await.unwrap();
        assert_eq!(again.highlights_added, 0);
        let after = inspect_in(&workspace.root, &item.id).await.unwrap();
        assert_eq!(after.markers.len(), inspected.markers.len());
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        hex::encode(hasher.finalize())
    }

    #[tokio::test]
    async fn r4_bridge_roundtrip_restores_original_mcpr_bytes_and_sha256() {
        let workspace = TempWorkspace::new("r4-sha-roundtrip");
        let recording = workspace.write_fixture("r4-roundtrip.mcpr");
        let original = std::fs::read(&recording).unwrap();
        let original_sha = sha256_hex(&original);
        write_bridge(&workspace, BRIDGE_EVENTS_FIXTURE, BRIDGE_STATE_FIXTURE);
        let item = discover_in(&workspace.root).await.remove(0);

        let applied = apply_bridge_in(&workspace.root, &item.id).await.unwrap();
        assert!(applied.bridge_active);
        assert_eq!(applied.highlights_added, 2);
        assert_eq!(applied.preset, Some(ReplayCameraPreset::Follow));
        let backup = PathBuf::from(applied.backup_path.as_deref().unwrap());
        assert!(backup.is_file());
        let backup_bytes = std::fs::read(&backup).unwrap();
        assert_eq!(backup_bytes, original, "the first backup must be the exact original");
        assert_eq!(sha256_hex(&backup_bytes), original_sha);

        let injected = std::fs::read(&recording).unwrap();
        let injected_sha = sha256_hex(&injected);
        println!("R4_MCPR_SHA256_BEFORE={original_sha}");
        println!("R4_MCPR_SHA256_INJECTED={injected_sha}");
        assert_ne!(injected_sha, original_sha);
        let inspected = inspect_in(&workspace.root, &item.id).await.unwrap();
        assert!(inspected.markers.iter().any(|marker| marker.label == "보스 처치"));
        assert!(inspected.markers.iter().any(|marker| marker.label == "마지막 클러치"));
        assert!(!inspected.camera_paths.is_empty());

        let restored = restore_camera_in(&workspace.root, &item.id).await.unwrap();
        assert_eq!(restored.camera_keyframes, 3);
        let after = std::fs::read(&recording).unwrap();
        let after_sha = sha256_hex(&after);
        println!("R4_MCPR_SHA256_AFTER={after_sha}");
        assert_eq!(after, original, "restore must return 100% of the original bytes");
        assert_eq!(after_sha, original_sha);
    }

    #[tokio::test]
    async fn bridge_events_outside_the_recording_window_are_ignored() {
        let workspace = TempWorkspace::new("bridge-window");
        workspace.write_fixture("window.mcpr");
        // The fixture recording starts at 1_798_598_400_000 and lasts 12_000 ms.
        let events = concat!(
            "{\"protocol\":1,\"seq\":1,\"type\":\"highlight\",\"atMs\":1798598300000,\"kind\":\"kill\"}\n",
            "{\"protocol\":1,\"seq\":2,\"type\":\"highlight\",\"atMs\":1798598415000,\"kind\":\"kill\"}\n",
            "{\"protocol\":1,\"seq\":3,\"type\":\"highlight\",\"atMs\":1798598407000,\"kind\":\"kill\"}\n",
        );
        write_bridge(&workspace, events, BRIDGE_STATE_FIXTURE);
        let item = discover_in(&workspace.root).await.remove(0);

        let applied = apply_bridge_in(&workspace.root, &item.id).await.unwrap();
        assert_eq!(applied.highlights_requested, 1);
        assert_eq!(applied.highlights_added, 1);
        assert!(applied.preset.is_none());
    }
}
