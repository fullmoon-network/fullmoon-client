//! Fullmoon Clip Studio core.
//!
//! Universal multi-track editor backend: non-destructive project storage,
//! an explicit local-media registry (the webview never gets arbitrary path
//! access), proxy/peaks/frame caches, and a real FFmpeg filter_complex_script
//! renderer with low-priority execution, GPU-first probing, size-capped
//! two-pass H.264 and atomic destination writes.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Mutex as StdMutex, OnceLock,
    },
    time::Duration,
};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::Manager;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    sync::watch,
};

use crate::{
    clips,
    error::{Error, Result},
    model::Marker,
    paths,
};

// ── wire types (mirror launcher/src/studio/types.ts) ─────────

/// Matches `KEYFRAME_TIME_EPSILON` in `launcher/src/studio/model.ts`:
/// keyframes closer than 1 ms are one edit point, never two graph segments.
const KEYFRAME_TIME_EPSILON: f64 = 0.001;
/// Matches `MAX_KEYFRAMES_PER_CLIP` in `launcher/src/studio/model.ts`: the
/// editor caps a clip at 256 keyframes, so export must trim the same
/// chronological list after clamp, sort and dedupe.
const MAX_KEYFRAMES_PER_CLIP: usize = 256;
/// Matches `MAX_AUTO_CROSSFADE` in `launcher/src/studio/model.ts`: the editor
/// caps overlap crossfades at 2s, so FFmpeg must not recompute a longer fade
/// from a longer overlap when the export request is normalized again.
const MAX_AUTO_CROSSFADE: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StudioAssetKind {
    Video,
    Image,
    Audio,
}
impl Default for StudioAssetKind {
    fn default() -> Self {
        Self::Video
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StudioClipKind {
    Media,
    Image,
    Audio,
    Text,
    Sticker,
}
impl Default for StudioClipKind {
    fn default() -> Self {
        Self::Media
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StudioTrackKind {
    Video,
    Overlay,
    Text,
    Sticker,
    Audio,
}
impl Default for StudioTrackKind {
    fn default() -> Self {
        Self::Video
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StudioBlend {
    Normal,
    Screen,
    Multiply,
    Overlay,
    Lighten,
}
impl Default for StudioBlend {
    fn default() -> Self {
        Self::Normal
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StudioFit {
    Contain,
    Cover,
}
impl Default for StudioFit {
    fn default() -> Self {
        Self::Contain
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StudioColorPreset {
    None,
    Warm,
    Cool,
    Vivid,
    Mono,
    Cinematic,
}
impl Default for StudioColorPreset {
    fn default() -> Self {
        Self::None
    }
}
impl StudioColorPreset {
    fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Warm => "warm",
            Self::Cool => "cool",
            Self::Vivid => "vivid",
            Self::Mono => "mono",
            Self::Cinematic => "cinematic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StudioTransition {
    None,
    Fade,
    Dissolve,
    Slide,
    Zoom,
    Wipe,
}
impl Default for StudioTransition {
    fn default() -> Self {
        Self::None
    }
}
impl StudioTransition {
    fn is_active(self) -> bool {
        !matches!(self, Self::None)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StudioEasing {
    Linear,
    EaseInOut,
}
impl Default for StudioEasing {
    fn default() -> Self {
        Self::EaseInOut
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StudioCodec {
    H264,
    Hevc,
    Av1,
}
impl Default for StudioCodec {
    fn default() -> Self {
        Self::H264
    }
}
impl StudioCodec {
    fn software_encoder(self) -> &'static str {
        match self {
            Self::H264 => "libx264",
            Self::Hevc => "libx265",
            Self::Av1 => "libaom-av1",
        }
    }
}

fn default_five() -> f64 {
    5.0
}
fn default_one() -> f64 {
    1.0
}
fn default_true() -> bool {
    true
}
fn default_fps() -> u32 {
    60
}
fn default_width() -> u32 {
    1920
}
fn default_height() -> u32 {
    1080
}
fn default_version() -> u32 {
    1
}
fn default_transition_duration() -> f64 {
    0.35
}
fn default_scale_duration() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioAsset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: StudioAssetKind,
    pub path: String,
    #[serde(default)]
    pub source_clip_id: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default = "default_five")]
    pub duration_sec: f64,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub fps: f64,
    #[serde(default = "default_true")]
    pub has_audio: bool,
    /// Channels of the first audio stream (ffprobe `channels`). The preview
    /// mirrors FFmpeg's stereo downmix for 4/6/8-channel media, so track the
    /// real layout instead of guessing from the container.
    #[serde(default)]
    pub channels: u32,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub missing: bool,
}
impl Default for StudioAsset {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: StudioAssetKind::Video,
            path: String::new(),
            source_clip_id: None,
            url: None,
            duration_sec: 5.0,
            width: 0,
            height: 0,
            fps: 0.0,
            has_audio: false,
            channels: 0,
            size_bytes: 0,
            missing: false,
        }
    }
}

/// Why a single path in a media-bin import was skipped. One unusable file
/// must never fail the valid files that were dropped or picked with it.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum StudioMediaRejectReason {
    Missing,
    NotAFile,
    Unsupported,
    Empty,
    Unreadable,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StudioMediaRejection {
    pub name: String,
    pub path: String,
    pub reason: StudioMediaRejectReason,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StudioMediaImportResult {
    pub assets: Vec<StudioAsset>,
    pub rejected: Vec<StudioMediaRejection>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StudioChromaKey {
    pub enabled: bool,
    pub color: String,
    pub similarity: f64,
    pub blend: f64,
}
impl Default for StudioChromaKey {
    fn default() -> Self {
        Self {
            enabled: false,
            color: "#00FF00".into(),
            similarity: 0.25,
            blend: 0.12,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StudioText {
    pub content: String,
    pub font_size: f64,
    pub color: String,
    pub background: String,
    pub bold: bool,
    pub align: String,
}
impl Default for StudioText {
    fn default() -> Self {
        Self {
            content: "Text".into(),
            font_size: 42.0,
            color: "#FFFFFF".into(),
            background: "#0B101FE0".into(),
            bold: true,
            align: "center".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StudioSticker {
    pub glyph: String,
    pub size: f64,
    pub color: String,
    pub background: String,
}
impl Default for StudioSticker {
    fn default() -> Self {
        Self {
            glyph: "★".into(),
            size: 148.0,
            color: "#F5D06E".into(),
            background: "#0B101F99".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StudioKeyframe {
    pub id: String,
    pub at: f64,
    pub pos_x: f64,
    pub pos_y: f64,
    pub scale: f64,
    pub rotation: f64,
    pub opacity: f64,
    pub easing: StudioEasing,
}
impl Default for StudioKeyframe {
    fn default() -> Self {
        Self {
            id: String::new(),
            at: 0.0,
            pos_x: 0.0,
            pos_y: 0.0,
            scale: 1.0,
            rotation: 0.0,
            opacity: 1.0,
            easing: StudioEasing::EaseInOut,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioClip {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub kind: StudioClipKind,
    #[serde(default)]
    pub asset_id: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub start: f64,
    #[serde(default = "default_scale_duration")]
    pub duration: f64,
    #[serde(default)]
    pub source_start: f64,
    #[serde(default = "default_scale_duration")]
    pub source_span: f64,
    #[serde(default = "default_one")]
    pub speed: f64,
    #[serde(default)]
    pub freeze: f64,
    #[serde(default = "default_one")]
    pub volume: f64,
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
    #[serde(default)]
    pub normalize: bool,
    #[serde(default)]
    pub ducking: bool,
    #[serde(default = "default_one")]
    pub scale: f64,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default)]
    pub pos_x: f64,
    #[serde(default)]
    pub pos_y: f64,
    #[serde(default = "default_one")]
    pub opacity: f64,
    #[serde(default)]
    pub keyframes: Vec<StudioKeyframe>,
    #[serde(default)]
    pub chroma_key: StudioChromaKey,
    #[serde(default)]
    pub blend: StudioBlend,
    #[serde(default)]
    pub fit: StudioFit,
    #[serde(default)]
    pub color_preset: StudioColorPreset,
    #[serde(default)]
    pub transition: StudioTransition,
    #[serde(default = "default_transition_duration")]
    pub transition_duration: f64,
    #[serde(default)]
    pub crossfade: f64,
    #[serde(default)]
    pub background_blur: bool,
    #[serde(default)]
    pub text: Option<StudioText>,
    #[serde(default)]
    pub sticker: Option<StudioSticker>,
}
impl Default for StudioClip {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: StudioClipKind::Media,
            asset_id: None,
            name: String::new(),
            start: 0.0,
            duration: 1.0,
            source_start: 0.0,
            source_span: 1.0,
            speed: 1.0,
            freeze: 0.0,
            volume: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
            normalize: false,
            ducking: false,
            scale: 1.0,
            rotation: 0.0,
            pos_x: 0.0,
            pos_y: 0.0,
            opacity: 1.0,
            keyframes: Vec::new(),
            chroma_key: StudioChromaKey::default(),
            blend: StudioBlend::Normal,
            fit: StudioFit::Contain,
            color_preset: StudioColorPreset::None,
            transition: StudioTransition::None,
            transition_duration: 0.35,
            crossfade: 0.0,
            background_blur: false,
            text: None,
            sticker: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StudioTrack {
    pub id: String,
    pub kind: StudioTrackKind,
    pub name: String,
    pub locked: bool,
    pub muted: bool,
    pub solo: bool,
    pub clips: Vec<StudioClip>,
}
impl Default for StudioTrack {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: StudioTrackKind::Video,
            name: String::new(),
            locked: false,
            muted: false,
            solo: false,
            clips: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StudioMarker {
    pub id: String,
    pub time: f64,
    pub label: String,
    pub kind: String,
}
impl Default for StudioMarker {
    fn default() -> Self {
        Self {
            id: String::new(),
            time: 0.0,
            label: "Marker".into(),
            kind: "marker".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StudioProject {
    pub version: u32,
    pub id: String,
    pub name: String,
    pub source_clip_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub aspect: String,
    pub low_spec: bool,
    pub snap: bool,
    pub auto_crossfade: bool,
    pub assets: Vec<StudioAsset>,
    pub tracks: Vec<StudioTrack>,
    pub markers: Vec<StudioMarker>,
}
impl Default for StudioProject {
    fn default() -> Self {
        Self {
            version: default_version(),
            id: String::new(),
            name: "Untitled project".into(),
            source_clip_id: None,
            created_at: String::new(),
            updated_at: String::new(),
            width: default_width(),
            height: default_height(),
            fps: default_fps(),
            aspect: "16:9".into(),
            low_spec: false,
            snap: true,
            auto_crossfade: true,
            assets: Vec::new(),
            tracks: Vec::new(),
            markers: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioProjectSummary {
    pub id: String,
    pub name: String,
    pub updated_at: String,
    pub source_clip_id: Option<String>,
    pub track_count: usize,
    pub clip_count: usize,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioProxy {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub height: u32,
    pub cached: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioPeaks {
    pub asset_id: String,
    pub duration_sec: f64,
    pub sample_rate: u32,
    pub buckets: Vec<f64>,
    /// Full-bandwidth mono peak (linear 0..N) measured before the 8 kHz
    /// waveform downsample. Preview and FFmpeg export both consume this value
    /// for the deterministic normalize gain. Older cache files omit it.
    #[serde(default)]
    pub peak: Option<f64>,
    /// Channels reported by the probe/cache that produced `peak`. Old project
    /// JSON may lack `StudioAsset.channels`; the preview backfills it here so
    /// the explicit FFmpeg stereo downmix is still built.
    #[serde(default)]
    pub channels: u32,
    pub cached: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioRenderRequest {
    #[serde(default)]
    pub project: StudioProject,
    #[serde(default)]
    pub preset: String,
    #[serde(default)]
    pub codec: StudioCodec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    #[serde(default)]
    pub cap_mb: Option<u32>,
    #[serde(default)]
    pub bitrate_kbps: u32,
    #[serde(default)]
    pub destination: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioRenderResult {
    pub project_id: String,
    pub clip: Option<crate::model::Clip>,
    pub output_path: Option<String>,
    pub size_bytes: u64,
    pub duration_sec: f64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codec: StudioCodec,
    pub encoder: String,
    pub gpu: bool,
    pub passes: u8,
    pub filter_graph_path: String,
    pub audio_trim: f64,
}

/// Preview-side AAC trim probe request. `capped` mirrors whether the selected
/// delivery preset reserves the 128k capped audio track instead of 160k.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioPreviewTrimRequest {
    #[serde(default)]
    pub project: StudioProject,
    #[serde(default)]
    pub capped: bool,
}

/// Post-limiter delivery trim the preview should apply so its level matches
/// the AAC master. `probed=false` means the preview deliberately kept unity
/// (no audio, unmeasured timeline, or the bounded probe timed out).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioPreviewTrimResult {
    pub audio_trim: f64,
    pub capped: bool,
    pub has_audio: bool,
    pub probed: bool,
}

// ── paths / small helpers ────────────────────────────────────

fn studio_root(root: &Path) -> PathBuf {
    root.join("studio")
}
fn projects_dir(root: &Path) -> PathBuf {
    studio_root(root).join("projects")
}
fn recovery_file(root: &Path) -> PathBuf {
    studio_root(root).join(format!("recovery.{PROJECT_FILE_EXTENSION}"))
}
fn legacy_recovery_file(root: &Path) -> PathBuf {
    studio_root(root).join(format!("recovery.{LEGACY_PROJECT_EXTENSION}"))
}
fn media_registry_file(root: &Path) -> PathBuf {
    studio_root(root).join("media.json")
}
fn proxies_dir(root: &Path) -> PathBuf {
    studio_root(root).join("proxies")
}
fn peaks_dir(root: &Path) -> PathBuf {
    studio_root(root).join("peaks")
}
fn frames_dir(root: &Path) -> PathBuf {
    studio_root(root).join("frames")
}
fn renders_dir(root: &Path) -> PathBuf {
    studio_root(root).join("renders")
}

fn now_iso() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

/// `Rfc3339` formatting drops trailing fractional zeroes, so comparing
/// timestamps as raw strings misorders e.g. `...00.5Z` ahead of `...00.55Z`.
/// Project lists must order by the parsed instant instead.
fn timestamp_millis(value: &str) -> i64 {
    time::OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
        .map(|parsed| (parsed.unix_timestamp_nanos() / 1_000_000) as i64)
        .unwrap_or(0)
}

fn sanitize_key(value: &str, fallback: &str) -> String {
    let cleaned: String = value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(96)
        .collect();
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned
    }
}

fn sanitize_token(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(96)
        .collect();
    if cleaned.is_empty() {
        "item".into()
    } else {
        cleaned
    }
}

fn clamp(value: f64, lo: f64, hi: f64) -> f64 {
    if !value.is_finite() {
        lo
    } else {
        value.clamp(lo, hi)
    }
}

fn round_even(value: f64) -> u32 {
    let rounded = (value.max(2.0) / 2.0).round() * 2.0;
    rounded.clamp(2.0, 7680.0) as u32
}

async fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        paths::ensure_dir(parent).await?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let tmp = path.with_file_name(format!(
        ".{name}.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    tokio::fs::write(&tmp, bytes).await?;
    if tokio::fs::rename(&tmp, path).await.is_err() {
        if tokio::fs::try_exists(path).await.unwrap_or(false) {
            let _ = tokio::fs::remove_file(path).await;
        }
        tokio::fs::rename(&tmp, path).await?;
    }
    Ok(())
}

async fn replace_file(temp: &Path, destination: &Path) -> Result<()> {
    if tokio::fs::rename(temp, destination).await.is_ok() {
        return Ok(());
    }
    if tokio::fs::try_exists(destination).await.unwrap_or(false) {
        tokio::fs::remove_file(destination).await?;
    }
    tokio::fs::rename(temp, destination).await?;
    Ok(())
}

fn normalize_project(project: &mut StudioProject) {
    if project.version == 0 {
        project.version = 1;
    }
    project.id = sanitize_key(&project.id, &format!("project-{}", uuid::Uuid::new_v4().simple()));
    project.name = project.name.trim().chars().take(120).collect();
    if project.name.is_empty() {
        project.name = "Untitled project".into();
    }
    project.width = round_even(project.width as f64);
    project.height = round_even(project.height as f64);
    project.fps = project.fps.clamp(15, 60);
    if !matches!(project.aspect.as_str(), "16:9" | "9:16") {
        project.aspect = if project.height > project.width {
            "9:16".into()
        } else {
            "16:9".into()
        };
    }
    let stamp = now_iso();
    if project.created_at.trim().is_empty() {
        project.created_at = stamp.clone();
    }
    if project.updated_at.trim().is_empty() {
        project.updated_at = stamp;
    }
    project.assets.truncate(5000);
    project.tracks.truncate(2048);
    let mut clip_total = 0usize;
    for asset in &mut project.assets {
        asset.id = sanitize_key(&asset.id, &format!("asset-{}", uuid::Uuid::new_v4().simple()));
        asset.name = asset.name.trim().chars().take(200).collect();
        asset.url = None;
        asset.duration_sec = clamp(asset.duration_sec, 0.0, 86_400.0);
    }
    for track in &mut project.tracks {
        track.id = sanitize_key(&track.id, &format!("track-{}", uuid::Uuid::new_v4().simple()));
        track.name = track.name.trim().chars().take(80).collect();
        if track.name.is_empty() {
            track.name = format!("{:?}", track.kind);
        }
        track.clips.truncate(10_000);
        track.clips.sort_by(|a, b| {
            a.start
                .partial_cmp(&b.start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for clip in &mut track.clips {
            clip_total += 1;
            clip.id = sanitize_key(&clip.id, &format!("clip-{}", uuid::Uuid::new_v4().simple()));
            clip.start = clamp(clip.start, 0.0, 86_400.0);
            clip.duration = clamp(clip.duration, 0.05, 86_400.0);
            clip.source_start = clamp(clip.source_start, 0.0, 86_400.0);
            clip.source_span = clamp(clip.source_span, 0.0, 86_400.0);
            clip.speed = clamp(clip.speed, 0.25, 4.0);
            clip.freeze = clamp(clip.freeze, 0.0, 30.0);
            clip.volume = clamp(clip.volume, 0.0, 2.0);
            clip.fade_in = clamp(clip.fade_in, 0.0, 30.0);
            clip.fade_out = clamp(clip.fade_out, 0.0, 30.0);
            clip.scale = clamp(clip.scale, 0.02, 8.0);
            clip.rotation = clamp(clip.rotation, -360.0, 360.0);
            clip.pos_x = clamp(clip.pos_x, -4.0, 4.0);
            clip.pos_y = clamp(clip.pos_y, -4.0, 4.0);
            clip.opacity = clamp(clip.opacity, 0.0, 1.0);
            clip.transition_duration = clamp(clip.transition_duration, 0.0, 5.0);
            // Reset stale trailing fades before recomputing adjacent overlaps.
            clip.crossfade = 0.0;
            for kf in &mut clip.keyframes {
                kf.at = clamp(kf.at, 0.0, clip.duration);
                kf.pos_x = clamp(kf.pos_x, -4.0, 4.0);
                kf.pos_y = clamp(kf.pos_y, -4.0, 4.0);
                kf.scale = clamp(kf.scale, 0.02, 8.0);
                kf.rotation = clamp(kf.rotation, -360.0, 360.0);
                kf.opacity = clamp(kf.opacity, 0.0, 1.0);
            }
            clip.keyframes.sort_by(|a, b| {
                a.at.partial_cmp(&b.at)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            // A shared timestamp cannot define a span. Canonicalize by keeping
            // the later keyframe, matching the UI's transformAt() selection.
            let mut deduped_keyframes: Vec<StudioKeyframe> =
                Vec::with_capacity(clip.keyframes.len());
            for keyframe in clip.keyframes.drain(..) {
                if let Some(previous) = deduped_keyframes.last_mut() {
                    if (keyframe.at - previous.at).abs() <= KEYFRAME_TIME_EPSILON {
                        *previous = keyframe;
                        continue;
                    }
                }
                deduped_keyframes.push(keyframe);
            }
            clip.keyframes = deduped_keyframes;
            clip.keyframes.truncate(MAX_KEYFRAMES_PER_CLIP);
            if clip.text.is_none() && clip.kind == StudioClipKind::Text {
                clip.text = Some(StudioText::default());
            }
            if clip.sticker.is_none() && clip.kind == StudioClipKind::Sticker {
                clip.sticker = Some(StudioSticker::default());
            }
        }
        if clip_total > 50_000 {
            break;
        }
        // Compute overlap-derived crossfades defensively; the UI does the same.
        for index in 0..track.clips.len().saturating_sub(1) {
            let overlap = (track.clips[index].start + track.clips[index].duration
                - track.clips[index + 1].start)
                .max(0.0);
            track.clips[index].crossfade = if project.auto_crossfade {
                overlap
                    .min(track.clips[index].duration)
                    .min(track.clips[index + 1].duration)
                    .min(MAX_AUTO_CROSSFADE)
            } else {
                0.0
            };
        }
    }
    project.markers.truncate(2000);
    for marker in &mut project.markers {
        marker.time = clamp(marker.time, 0.0, 86_400.0);
        marker.label = marker.label.trim().chars().take(80).collect();
        if marker.label.is_empty() {
            marker.label = "Marker".into();
        }
    }
}

fn project_summary(project: &StudioProject, size_bytes: u64) -> StudioProjectSummary {
    StudioProjectSummary {
        id: project.id.clone(),
        name: project.name.clone(),
        updated_at: project.updated_at.clone(),
        source_clip_id: project.source_clip_id.clone(),
        track_count: project.tracks.len(),
        clip_count: project.tracks.iter().map(|t| t.clips.len()).sum(),
        size_bytes,
    }
}

fn project_duration(project: &StudioProject) -> f64 {
    project
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .map(|c| c.start + c.duration)
        .fold(0.0_f64, f64::max)
}

// ── `.fmproj` project file codec ─────────────────────────────

const PROJECT_FILE_EXTENSION: &str = "fmproj";
const LEGACY_PROJECT_EXTENSION: &str = "json";
const PROJECT_FILE_FORMAT: &str = "fullmoon-studio-project";
const PROJECT_FILE_VERSION: u32 = 1;

#[derive(Debug)]
enum ProjectFileError {
    Empty,
    MalformedJson,
    UnsupportedFormat(String),
    FutureVersion(u64),
    ChecksumMismatch,
    Partial(String),
    InvalidProject(String),
}

impl ProjectFileError {
    fn code(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::MalformedJson => "malformed-json",
            Self::UnsupportedFormat(_) => "unsupported-format",
            Self::FutureVersion(_) => "future-version",
            Self::ChecksumMismatch => "checksum-mismatch",
            Self::Partial(_) => "partial",
            Self::InvalidProject(_) => "invalid-project",
        }
    }
}

impl std::fmt::Display for ProjectFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "project file is empty"),
            Self::MalformedJson => {
                write!(f, "project file is not valid JSON (truncated or corrupted)")
            }
            Self::UnsupportedFormat(format) => {
                write!(f, "unsupported project file format: {format}")
            }
            Self::FutureVersion(version) => write!(
                f,
                "project version {version} is newer than supported version {PROJECT_FILE_VERSION}"
            ),
            Self::ChecksumMismatch => write!(f, "project file checksum does not match its payload"),
            Self::Partial(reason) => write!(f, "project file is partial: {reason}"),
            Self::InvalidProject(reason) => write!(f, "project file is invalid: {reason}"),
        }
    }
}

fn is_valid_project_checksum(value: &str) -> bool {
    let Some((prefix, hex)) = value.split_once(':') else {
        return false;
    };
    prefix.eq_ignore_ascii_case("fnv1a32")
        && hex.len() == 8
        && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// JS `JSON.stringify` prints whole floats without a trailing `.0`, so the
/// canonical form mirrors that to keep checksums compatible with the
/// TypeScript encoder in `launcher/src/studio/projectFile.ts`.
fn canonical_number(number: &serde_json::Number) -> String {
    if let Some(value) = number.as_i64() {
        return value.to_string();
    }
    if let Some(value) = number.as_u64() {
        return value.to_string();
    }
    let value = number.as_f64().unwrap_or(0.0);
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 1e15 {
        return format!("{}", value as i64);
    }
    number.to_string()
}

fn canonical_json_into(value: &serde_json::Value, out: &mut String) {
    match value {
        serde_json::Value::Null => out.push_str("null"),
        serde_json::Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        serde_json::Value::Number(number) => out.push_str(&canonical_number(number)),
        serde_json::Value::String(text) => {
            out.push_str(&serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into()));
        }
        serde_json::Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                canonical_json_into(item, out);
            }
            out.push(']');
        }
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (index, key) in keys.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".into()));
                out.push(':');
                if let Some(entry) = map.get(key.as_str()) {
                    canonical_json_into(entry, out);
                }
            }
            out.push('}');
        }
    }
}

/// FNV-1a 32-bit over canonical JSON, hashing UTF-16 code units exactly like
/// the TypeScript `.fmproj` encoder.
fn project_file_checksum(project: &serde_json::Value) -> String {
    let mut canonical = String::new();
    canonical_json_into(project, &mut canonical);
    let mut hash: u32 = 0x811c_9dc5;
    for unit in canonical.encode_utf16() {
        hash ^= unit as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("fnv1a32:{hash:08x}")
}

fn validate_project_shape(
    raw: &serde_json::Map<String, serde_json::Value>,
) -> std::result::Result<(), ProjectFileError> {
    match raw.get("id") {
        None | Some(serde_json::Value::Null) => {
            return Err(ProjectFileError::Partial("project id is missing".into()));
        }
        Some(serde_json::Value::String(id)) if !id.trim().is_empty() => {}
        Some(_) => {
            return Err(ProjectFileError::InvalidProject(
                "project id must be a non-empty string".into(),
            ));
        }
    }
    let tracks = match raw.get("tracks") {
        None | Some(serde_json::Value::Null) => {
            return Err(ProjectFileError::Partial("project tracks are missing".into()));
        }
        Some(serde_json::Value::Array(tracks)) => tracks,
        Some(_) => {
            return Err(ProjectFileError::InvalidProject(
                "project tracks must be an array".into(),
            ));
        }
    };
    for (track_index, track) in tracks.iter().enumerate() {
        let Some(track) = track.as_object() else {
            return Err(ProjectFileError::InvalidProject(format!(
                "track {track_index} must be an object"
            )));
        };
        match track.get("id") {
            None | Some(serde_json::Value::Null) => {
                return Err(ProjectFileError::Partial(format!(
                    "track {track_index} id is missing"
                )));
            }
            Some(serde_json::Value::String(id)) if !id.trim().is_empty() => {}
            Some(_) => {
                return Err(ProjectFileError::InvalidProject(format!(
                    "track {track_index} id must be a non-empty string"
                )));
            }
        }
        let clips = match track.get("clips") {
            None | Some(serde_json::Value::Null) => {
                return Err(ProjectFileError::Partial(format!(
                    "track {track_index} clips are missing"
                )));
            }
            Some(serde_json::Value::Array(clips)) => clips,
            Some(_) => {
                return Err(ProjectFileError::InvalidProject(format!(
                    "track {track_index} clips must be an array"
                )));
            }
        };
        for (clip_index, clip) in clips.iter().enumerate() {
            let Some(clip) = clip.as_object() else {
                return Err(ProjectFileError::InvalidProject(format!(
                    "track {track_index} clip {clip_index} must be an object"
                )));
            };
            match clip.get("id") {
                None | Some(serde_json::Value::Null) => {
                    return Err(ProjectFileError::Partial(format!(
                        "track {track_index} clip {clip_index} id is missing"
                    )));
                }
                Some(serde_json::Value::String(id)) if !id.trim().is_empty() => {}
                Some(_) => {
                    return Err(ProjectFileError::InvalidProject(format!(
                        "track {track_index} clip {clip_index} id must be a non-empty string"
                    )));
                }
            }
        }
    }
    if let Some(assets) = raw.get("assets") {
        let Some(assets) = assets.as_array() else {
            return Err(ProjectFileError::InvalidProject(
                "project assets must be an array".into(),
            ));
        };
        for (asset_index, asset) in assets.iter().enumerate() {
            let valid = asset
                .as_object()
                .and_then(|asset| asset.get("id"))
                .and_then(|id| id.as_str())
                .map(|id| !id.trim().is_empty())
                .unwrap_or(false);
            if !valid {
                return Err(ProjectFileError::InvalidProject(format!(
                    "asset {asset_index} must be an object with an id"
                )));
            }
        }
    }
    if let Some(markers) = raw.get("markers") {
        if !markers.is_array() {
            return Err(ProjectFileError::InvalidProject(
                "project markers must be an array".into(),
            ));
        }
    }
    Ok(())
}

fn decode_project_value(
    value: serde_json::Value,
) -> std::result::Result<StudioProject, ProjectFileError> {
    if !value.is_object() {
        return Err(ProjectFileError::InvalidProject(
            "project file must be a JSON object".into(),
        ));
    }

    let payload = if value.get("format").is_some() {
        let format = value
            .get("format")
            .and_then(|format| format.as_str())
            .unwrap_or_default()
            .to_owned();
        if format != PROJECT_FILE_FORMAT {
            return Err(ProjectFileError::UnsupportedFormat(format));
        }
        let file_version = value
            .get("version")
            .and_then(|version| version.as_u64())
            .filter(|version| *version >= 1)
            .ok_or_else(|| {
                ProjectFileError::InvalidProject(
                    "project file version must be a positive integer".into(),
                )
            })?;
        if file_version > PROJECT_FILE_VERSION as u64 {
            return Err(ProjectFileError::FutureVersion(file_version));
        }
        let project = match value.get("project") {
            Some(project) if project.is_object() => project.clone(),
            _ => {
                return Err(ProjectFileError::Partial(
                    "project file envelope is missing its project payload".into(),
                ));
            }
        };
        if let Some(checksum) = value.get("checksum") {
            let checksum = checksum.as_str().ok_or_else(|| {
                ProjectFileError::InvalidProject("project file checksum is malformed".into())
            })?;
            if !is_valid_project_checksum(checksum) {
                return Err(ProjectFileError::InvalidProject(
                    "project file checksum is malformed".into(),
                ));
            }
            if project_file_checksum(&project) != checksum.to_ascii_lowercase() {
                return Err(ProjectFileError::ChecksumMismatch);
            }
        }
        project
    } else if value.get("project").is_some()
        && value.get("tracks").is_none()
        && value.get("id").is_none()
    {
        return Err(ProjectFileError::Partial(
            "project file envelope is missing its format marker".into(),
        ));
    } else {
        value
    };

    let Some(raw_project) = payload.as_object() else {
        return Err(ProjectFileError::InvalidProject(
            "project payload must be a JSON object".into(),
        ));
    };

    let raw_version = match raw_project.get("version") {
        None | Some(serde_json::Value::Null) => 0u64,
        Some(serde_json::Value::Number(number)) => number.as_u64().ok_or_else(|| {
            ProjectFileError::InvalidProject(
                "project version must be a non-negative integer".into(),
            )
        })?,
        Some(_) => {
            return Err(ProjectFileError::InvalidProject(
                "project version must be a non-negative integer".into(),
            ));
        }
    };
    if raw_version > PROJECT_FILE_VERSION as u64 {
        return Err(ProjectFileError::FutureVersion(raw_version));
    }

    validate_project_shape(raw_project)?;

    let mut project: StudioProject = serde_json::from_value(payload).map_err(|err| {
        let message = err.to_string();
        if message.starts_with("missing field") {
            ProjectFileError::Partial(message)
        } else {
            ProjectFileError::InvalidProject(message)
        }
    })?;
    project.version = PROJECT_FILE_VERSION;
    normalize_project(&mut project);
    Ok(project)
}

fn decode_project_file(bytes: &[u8]) -> std::result::Result<StudioProject, ProjectFileError> {
    if bytes.iter().all(|byte| byte.is_ascii_whitespace()) {
        return Err(ProjectFileError::Empty);
    }
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| ProjectFileError::MalformedJson)?;
    decode_project_value(value)
}

fn encode_project_file(project: &StudioProject) -> Result<Vec<u8>> {
    let payload = serde_json::to_value(project)?;
    let envelope = serde_json::json!({
        "format": PROJECT_FILE_FORMAT,
        "version": PROJECT_FILE_VERSION,
        "checksum": project_file_checksum(&payload),
        "project": payload,
    });
    Ok(serde_json::to_vec_pretty(&envelope)?)
}

// ── project / recovery persistence ───────────────────────────

/// A project from a newer build must never be written into a v1 envelope:
/// the decoder would reject the file we just produced. Reject the write
/// before it happens instead (the TypeScript codec does the same).
fn ensure_supported_project_version(project: &StudioProject) -> Result<()> {
    if project.version > PROJECT_FILE_VERSION {
        return Err(Error::Invalid(format!(
            "project version {} is newer than supported version {PROJECT_FILE_VERSION}",
            project.version
        )));
    }
    Ok(())
}

fn project_file_path(root: &Path, id: &str) -> PathBuf {
    projects_dir(root).join(format!("{id}.{PROJECT_FILE_EXTENSION}"))
}

fn legacy_project_file_path(root: &Path, id: &str) -> PathBuf {
    projects_dir(root).join(format!("{id}.{LEGACY_PROJECT_EXTENSION}"))
}

async fn save_project_in(root: &Path, mut project: StudioProject) -> Result<StudioProjectSummary> {
    ensure_supported_project_version(&project)?;
    normalize_project(&mut project);
    project.updated_at = now_iso();
    let bytes = encode_project_file(&project)?;
    if bytes.len() > 64 * 1024 * 1024 {
        return Err(Error::Invalid("project is too large".into()));
    }
    let file = project_file_path(root, &project.id);
    atomic_write(&file, &bytes).await?;
    // A successful `.fmproj` save supersedes the legacy bare `<id>.json`;
    // best-effort cleanup keeps list/load from resurrecting an older revision.
    let _ = tokio::fs::remove_file(legacy_project_file_path(root, &project.id)).await;
    Ok(project_summary(&project, bytes.len() as u64))
}

async fn list_projects_in(root: &Path) -> Vec<StudioProjectSummary> {
    let dir = projects_dir(root);
    let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        paths.push(entry.path());
    }
    let mut items = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    // `.fmproj` wins over a legacy `.json` twin for the same project id; a
    // corrupt `.fmproj` never lets an older legacy revision resurface.
    let fmproj_stems: HashSet<String> = paths
        .iter()
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some(PROJECT_FILE_EXTENSION))
        .filter_map(|path| path.file_stem().and_then(|stem| stem.to_str()))
        .map(|stem| stem.to_owned())
        .collect();
    for extension in [PROJECT_FILE_EXTENSION, LEGACY_PROJECT_EXTENSION] {
        for path in &paths {
            if path.extension().and_then(|e| e.to_str()) != Some(extension) {
                continue;
            }
            if extension == LEGACY_PROJECT_EXTENSION
                && path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .map(|stem| fmproj_stems.contains(stem))
                    .unwrap_or(false)
            {
                continue;
            }
            let Ok(bytes) = tokio::fs::read(path).await else {
                continue;
            };
            let Ok(project) = decode_project_file(&bytes) else {
                continue;
            };
            if !seen.insert(project.id.clone()) {
                continue;
            }
            items.push(project_summary(&project, bytes.len() as u64));
        }
    }
    items.sort_by(|a, b| timestamp_millis(&b.updated_at).cmp(&timestamp_millis(&a.updated_at)));
    items
}

async fn load_project_in(root: &Path, id: &str) -> Result<StudioProject> {
    let key = sanitize_key(id, "");
    if key.is_empty() {
        return Err(Error::Invalid("project id is empty".into()));
    }
    let bytes = match tokio::fs::read(project_file_path(root, &key)).await {
        Ok(bytes) => bytes,
        Err(_) => tokio::fs::read(legacy_project_file_path(root, &key))
            .await
            .map_err(|_| Error::NotFound(format!("project {key}")))?,
    };
    let project = decode_project_file(&bytes)
        .map_err(|err| Error::Invalid(format!("project {key} is corrupt ({}): {err}", err.code())))?;
    Ok(project)
}

async fn delete_project_in(root: &Path, id: &str) -> Result<()> {
    let key = sanitize_key(id, "");
    if key.is_empty() {
        return Err(Error::Invalid("project id is empty".into()));
    }
    let mut removed = false;
    for path in [
        project_file_path(root, &key),
        legacy_project_file_path(root, &key),
    ] {
        match tokio::fs::remove_file(&path).await {
            Ok(()) => removed = true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    if removed {
        Ok(())
    } else {
        Err(Error::NotFound(format!("project {key}")))
    }
}

async fn save_recovery_in(root: &Path, mut project: StudioProject) -> Result<()> {
    ensure_supported_project_version(&project)?;
    normalize_project(&mut project);
    project.updated_at = now_iso();
    let bytes = encode_project_file(&project)?;
    atomic_write(&recovery_file(root), &bytes).await?;
    let _ = tokio::fs::remove_file(legacy_recovery_file(root)).await;
    Ok(())
}

async fn load_recovery_in(root: &Path) -> Option<StudioProject> {
    let bytes = match tokio::fs::read(recovery_file(root)).await {
        Ok(bytes) => bytes,
        Err(_) => tokio::fs::read(legacy_recovery_file(root)).await.ok()?,
    };
    let mut project = decode_project_file(&bytes).ok()?;
    normalize_project(&mut project);
    Some(project)
}

// ── media registry ───────────────────────────────────────────

const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "mkv", "webm", "m4v", "avi", "ts", "flv"];
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];
const AUDIO_EXTENSIONS: &[&str] = &["mp3", "wav", "ogg", "oga", "m4a", "aac", "flac"];

/// Pick the literal, non-sequence demuxer for a Studio image asset.
///
/// FFmpeg's generic `image2` demuxer interprets `[1]`/`[...]` and `%d` tokens
/// in image paths as sequence patterns. A legitimate filename such as
/// `클립 [1].png` then fails to open even though the file exists. Image-pipe
/// demuxers read one literal path and keep their loop/framerate options, while
/// the GIF demuxer keeps animated GIFs readable.
fn image_demuxer(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some("png_pipe"),
        "jpg" | "jpeg" => Some("jpeg_pipe"),
        "webp" => Some("webp_pipe"),
        "bmp" => Some("bmp_pipe"),
        "gif" => Some("gif"),
        _ => None,
    }
}

fn extension_kind(path: &Path) -> Option<(String, StudioAssetKind)> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        Some((ext, StudioAssetKind::Video))
    } else if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        Some((ext, StudioAssetKind::Image))
    } else if AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        Some((ext, StudioAssetKind::Audio))
    } else {
        None
    }
}

#[derive(Debug, Clone)]
struct MediaProbe {
    kind: StudioAssetKind,
    /// Container duration (the longest stream). Used for clip/source bounds.
    duration_sec: f64,
    /// Video stream duration when ffprobe reports one; 0 when there is no
    /// video stream. Freeze-only clips use this so a longer audio stream in
    /// the same container cannot push the held-frame seek past video EOF.
    video_duration_sec: f64,
    width: u32,
    height: u32,
    fps: f64,
    has_audio: bool,
    channels: u32,
}

/// Extensions can legally hold the other kind of stream: an HE-AAC audio-only
/// `.mp4` and a video-only recording saved with an audio extension (`.m4a`,
/// `.ogg`) are both real files. Once ffprobe has seen the real streams,
/// reclassify in both directions so an audio-only MP4 routes to the audio
/// inspector/track instead of a missing video layer, and a silent recording
/// never stays audio-typed (which would make the exporter request `[i:a]`
/// from a file that has no audio stream).
fn effective_asset_kind(
    kind: StudioAssetKind,
    has_video: bool,
    has_audio: bool,
) -> StudioAssetKind {
    match (kind, has_video, has_audio) {
        (StudioAssetKind::Video, false, true) => StudioAssetKind::Audio,
        (StudioAssetKind::Audio, true, false) => StudioAssetKind::Video,
        _ => kind,
    }
}

fn parse_rate(raw: &str) -> f64 {
    let raw = raw.trim();
    if let Some((num, den)) = raw.split_once('/') {
        let n = num.parse::<f64>().unwrap_or(0.0);
        let d = den.parse::<f64>().unwrap_or(0.0);
        if d > 0.0 && n.is_finite() {
            return n / d;
        }
    }
    raw.parse::<f64>().unwrap_or(0.0)
}

fn is_iso_bmff_format(format_name: &str) -> bool {
    format_name
        .split(',')
        .any(|name| matches!(name.trim(), "mov" | "mp4" | "m4a" | "3gp" | "3g2" | "mj2"))
}

fn parse_ffprobe_count(value: &serde_json::Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|raw| raw.trim().parse().ok()))
}

async fn probe_media(
    settings: &crate::model::ClipSettings,
    path: &Path,
    kind: StudioAssetKind,
) -> Result<MediaProbe> {
    probe_media_inner(settings, path, kind, false).await
}

/// Import-time verification for MP4/MOV-family files. A faststart MP4 keeps
/// its `moov` index at the front, so truncating the trailing `mdat` still lets
/// ordinary ffprobe metadata probing succeed and report the original frame
/// count. Counting packets catches the missing tail without decoding frames;
/// it runs only at import so render-time re-probes stay metadata-only.
async fn probe_media_verified(
    settings: &crate::model::ClipSettings,
    path: &Path,
    kind: StudioAssetKind,
) -> Result<MediaProbe> {
    probe_media_inner(settings, path, kind, true).await
}

async fn probe_media_inner(
    settings: &crate::model::ClipSettings,
    path: &Path,
    kind: StudioAssetKind,
    verify_packets: bool,
) -> Result<MediaProbe> {
    let mut command = crate::performance::background(&clips::tool_for(settings, "ffprobe"));
    command.args([
        "-v",
        "error",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
    ]);
    if verify_packets {
        command.arg("-count_packets");
    }
    if kind == StudioAssetKind::Image {
        if let Some(demuxer) = image_demuxer(path) {
            command.args(["-f", demuxer]);
        }
    }
    command.arg(path);
    let timeout = if verify_packets {
        Duration::from_secs(120)
    } else {
        Duration::from_secs(30)
    };
    let output = tokio::time::timeout(timeout, command.output())
        .await
        .map_err(|_| Error::Invalid(format!("timed out inspecting {}", path.display())))?
        .map_err(|e| Error::Invalid(format!("ffprobe could not start: {e}")))?;
    if !output.status.success() {
        return Err(Error::Invalid(format!(
            "ffprobe could not read {}",
            path.display()
        )));
    }
    if verify_packets && String::from_utf8_lossy(&output.stderr).contains("partial file") {
        return Err(Error::Invalid(format!(
            "truncated media file: {}",
            path.display()
        )));
    }
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let format = &json["format"];
    let streams = json["streams"].as_array().cloned().unwrap_or_default();
    if verify_packets && is_iso_bmff_format(format["format_name"].as_str().unwrap_or("")) {
        for stream in &streams {
            // Audio `nb_frames` is sample-based for PCM and packet-based for
            // compressed codecs, and subtitle clocks are not one-per-packet.
            // Only video has a consistent one-frame-per-packet contract here.
            if stream["codec_type"].as_str() != Some("video") {
                continue;
            }
            let Some(declared) = parse_ffprobe_count(&stream["nb_frames"]) else {
                continue;
            };
            if declared == 0 {
                continue;
            }
            let readable = parse_ffprobe_count(&stream["nb_read_packets"]).unwrap_or(0);
            if readable < declared {
                return Err(Error::Invalid(format!(
                    "truncated media file: {} declares {declared} frames but only {readable} packets are readable",
                    path.display()
                )));
            }
        }
    }
    let mut width = 0u32;
    let mut height = 0u32;
    let mut fps = 0.0f64;
    let mut has_audio = false;
    let mut has_video = false;
    let mut channels = 0u32;
    let mut stream_duration = 0.0f64;
    let mut video_duration_sec = 0.0f64;
    for stream in &streams {
        let codec_type = stream["codec_type"].as_str().unwrap_or("");
        if codec_type == "video" {
            has_video = true;
            if width == 0 {
                width = stream["width"].as_u64().unwrap_or(0) as u32;
                height = stream["height"].as_u64().unwrap_or(0) as u32;
                let avg = stream["avg_frame_rate"].as_str().unwrap_or("");
                let r = stream["r_frame_rate"].as_str().unwrap_or("");
                let parsed = parse_rate(avg);
                fps = if parsed > 0.0 { parsed } else { parse_rate(r) };
                if let Some(d) = stream["duration"]
                    .as_str()
                    .and_then(|value| value.parse::<f64>().ok())
                {
                    if d.is_finite() && d > 0.0 {
                        video_duration_sec = d;
                    }
                }
            }
        }
        if codec_type == "audio" {
            has_audio = true;
            if channels == 0 {
                channels = stream["channels"].as_u64().unwrap_or(0) as u32;
            }
        }
        if let Some(d) = stream["duration"]
            .as_str()
            .and_then(|v| v.parse::<f64>().ok())
        {
            if d.is_finite() && d > stream_duration {
                stream_duration = d;
            }
        }
    }
    let mut duration = format["duration"]
        .as_str()
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0);
    if !duration.is_finite() || duration <= 0.0 {
        duration = stream_duration;
    }
    let kind = effective_asset_kind(kind, has_video, has_audio);
    match kind {
        StudioAssetKind::Image => {
            duration = 5.0;
            video_duration_sec = 0.0;
            fps = 0.0;
            has_audio = false;
            channels = 0;
        }
        StudioAssetKind::Audio => {
            width = 0;
            height = 0;
            video_duration_sec = 0.0;
            fps = 0.0;
            // `has_audio` keeps the ffprobe stream truth: a video-only file
            // labelled audio by a stale project must not claim an audio
            // stream, or export would reference `[i:a]` and fail to bind.
        }
        StudioAssetKind::Video => {
            if video_duration_sec <= 0.0 {
                video_duration_sec = duration;
            }
        }
    }
    if duration <= 0.0 {
        return Err(Error::Invalid(format!(
            "no playable duration found in {}",
            path.display()
        )));
    }
    Ok(MediaProbe {
        kind,
        duration_sec: duration,
        video_duration_sec,
        width,
        height,
        fps: if fps.is_finite() { fps } else { 0.0 },
        has_audio,
        channels,
    })
}

pub(crate) async fn load_registry(root: &Path) -> Vec<StudioAsset> {
    match tokio::fs::read(media_registry_file(root)).await {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

async fn save_registry(root: &Path, assets: &[StudioAsset]) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(assets)?;
    atomic_write(&media_registry_file(root), &bytes).await
}

/// Serializes only the short media.json read-merge-write step. Replay video
/// probes stay concurrent, while simultaneous handoffs can no longer overwrite
/// one another's registry entries.
fn media_registry_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn asset_id_for_path(path: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    format!("asset-{}", hex::encode(&digest[..8]))
}

fn media_display_name(raw: &str) -> String {
    Path::new(raw)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| raw.to_owned())
}

fn reject_media(result: &mut StudioMediaImportResult, raw: &str, reason: StudioMediaRejectReason) {
    result.rejected.push(StudioMediaRejection {
        name: media_display_name(raw),
        path: raw.to_owned(),
        reason,
    });
}

/// Import a batch of local paths. Every entry is validated on its own: an
/// unsupported, 0-byte, missing or corrupt file lands in `rejected` with a
/// reason while the valid media in the same drop/pick is still imported.
pub(crate) async fn import_media_in(root: &Path, raw_paths: &[String]) -> Result<StudioMediaImportResult> {
    if raw_paths.len() > 1000 {
        return Err(Error::Invalid("import at most 1000 files at once".into()));
    }
    let settings = clips::load_settings().await;
    let mut result = StudioMediaImportResult::default();
    let mut seen = HashSet::new();
    for raw in raw_paths {
        let raw = raw.trim();
        if raw.is_empty() || raw.len() > 4096 {
            continue;
        }
        let candidate = PathBuf::from(raw);
        let canonical = match tokio::fs::canonicalize(&candidate).await {
            Ok(path) => path,
            Err(_) => {
                reject_media(&mut result, raw, StudioMediaRejectReason::Missing);
                continue;
            }
        };
        let metadata = match tokio::fs::metadata(&canonical).await {
            Ok(metadata) if metadata.is_file() => metadata,
            Ok(_) => {
                reject_media(&mut result, raw, StudioMediaRejectReason::NotAFile);
                continue;
            }
            Err(_) => {
                reject_media(&mut result, raw, StudioMediaRejectReason::Missing);
                continue;
            }
        };
        if !seen.insert(canonical.clone()) {
            continue;
        }
        let (extension, kind) = match extension_kind(&canonical) {
            Some(found) => found,
            None => {
                reject_media(&mut result, raw, StudioMediaRejectReason::Unsupported);
                continue;
            }
        };
        if metadata.len() == 0 {
            reject_media(&mut result, raw, StudioMediaRejectReason::Empty);
            continue;
        }
        let probe_result = if matches!(extension.as_str(), "mp4" | "m4v" | "mov") {
            probe_media_verified(&settings, &canonical, kind).await
        } else {
            probe_media(&settings, &canonical, kind).await
        };
        let probe = match probe_result {
            Ok(probe) => probe,
            Err(_) => {
                reject_media(&mut result, raw, StudioMediaRejectReason::Unreadable);
                continue;
            }
        };
        let kind = probe.kind;
        let id = asset_id_for_path(&canonical);
        let name = canonical
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "media".into());
        let asset = StudioAsset {
            id: id.clone(),
            name,
            kind,
            path: canonical.to_string_lossy().into_owned(),
            source_clip_id: None,
            url: None,
            duration_sec: probe.duration_sec,
            width: probe.width,
            height: probe.height,
            fps: probe.fps,
            has_audio: probe.has_audio,
            channels: probe.channels,
            size_bytes: metadata.len(),
            missing: false,
        };
        result.assets.push(asset);
    }
    if !result.assets.is_empty() {
        let _registry_guard = media_registry_lock().lock().await;
        let mut registry = load_registry(root).await;
        for asset in &result.assets {
            if let Some(existing) = registry.iter_mut().find(|known| known.id == asset.id) {
                *existing = asset.clone();
            } else {
                registry.push(asset.clone());
            }
        }
        save_registry(root, &registry).await?;
    }
    Ok(result)
}

async fn resolve_asset_in(root: &Path, asset: &StudioAsset) -> Result<PathBuf> {
    // Clip-library assets stay anchored to their clip id, never to a raw path
    // that could have been edited in the project JSON.
    if let Some(clip_id) = asset.source_clip_id.as_deref().filter(|s| !s.trim().is_empty()) {
        if let Ok(clip) = clips::find_clip(clip_id).await {
            let canonical = clips::checked_path(&clip.path).await?;
            if extension_kind(&canonical).is_some() {
                return Ok(canonical);
            }
        }
    }
    let registry = load_registry(root).await;
    if let Some(known) = registry.iter().find(|a| a.id == asset.id) {
        let canonical = tokio::fs::canonicalize(&known.path).await?;
        if extension_kind(&canonical).is_some() {
            return Ok(canonical);
        }
    }
    // Also accept a copied project whose asset id was regenerated, but only
    // when its path is byte-for-byte one of the explicitly imported files.
    if !asset.path.trim().is_empty() {
        if let Ok(canonical) = tokio::fs::canonicalize(&asset.path).await {
            for known in &registry {
                if let Ok(known_canonical) = tokio::fs::canonicalize(&known.path).await {
                    if known_canonical == canonical && extension_kind(&canonical).is_some() {
                        return Ok(canonical);
                    }
                }
            }
        }
    }
    Err(Error::Invalid(
        "asset is not in the local Studio media registry".into(),
    ))
}

// ── Tauri commands: projects and recovery ────────────────────

#[tauri::command]
pub async fn studio_project_save(project: StudioProject) -> Result<StudioProjectSummary> {
    save_project_in(&paths::root(), project).await
}

#[tauri::command]
pub async fn studio_project_list() -> Result<Vec<StudioProjectSummary>> {
    Ok(list_projects_in(&paths::root()).await)
}

#[tauri::command]
pub async fn studio_project_load(id: String) -> Result<StudioProject> {
    load_project_in(&paths::root(), &id).await
}

#[tauri::command]
pub async fn studio_project_delete(id: String) -> Result<()> {
    delete_project_in(&paths::root(), &id).await
}

#[tauri::command]
pub async fn studio_recovery_save(project: StudioProject) -> Result<()> {
    save_recovery_in(&paths::root(), project).await
}

#[tauri::command]
pub async fn studio_recovery_load() -> Result<Option<StudioProject>> {
    Ok(load_recovery_in(&paths::root()).await)
}

#[tauri::command]
pub async fn studio_recovery_clear() -> Result<()> {
    let root = paths::root();
    for file in [recovery_file(&root), legacy_recovery_file(&root)] {
        match tokio::fs::remove_file(file).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

// ── Tauri commands: media import / preview ───────────────────

#[tauri::command]
pub async fn studio_media_import(paths: Vec<String>) -> Result<StudioMediaImportResult> {
    import_media_in(&paths::root(), &paths).await
}

#[tauri::command]
pub async fn studio_media_preview(app: tauri::AppHandle, asset: StudioAsset) -> Result<String> {
    let path = resolve_asset_in(&paths::root(), &asset).await?;
    app.asset_protocol_scope()
        .allow_file(&path)
        .map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(path.to_string_lossy().into_owned())
}

// ── low-priority helper execution ────────────────────────────

async fn run_capped(
    ffmpeg: &Path,
    args: Vec<OsString>,
    cwd: Option<&Path>,
    timeout: Duration,
) -> Result<std::process::Output> {
    run_capped_with_cancel(ffmpeg, args, cwd, timeout, None).await
}

async fn run_capped_with_cancel(
    ffmpeg: &Path,
    args: Vec<OsString>,
    cwd: Option<&Path>,
    timeout: Duration,
    cancel: Option<RenderCancel>,
) -> Result<std::process::Output> {
    check_cancelled(&cancel)?;
    let mut command = crate::performance::background(ffmpeg);
    command
        .args(args)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let pending = tokio::time::timeout(timeout, command.output());
    tokio::pin!(pending);
    let output = tokio::select! {
        result = &mut pending => result,
        _ = wait_for_cancel(cancel) => return Err(Error::Cancelled),
    };
    let output = output
        .map_err(|_| Error::Invalid("background media job timed out".into()))??;
    Ok(output)
}

fn stderr_tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim();
    if trimmed.chars().count() <= 400 {
        trimmed.to_owned()
    } else {
        trimmed.chars().rev().take(400).collect::<String>().chars().rev().collect()
    }
}

fn parse_ebur128_true_peak_db(stderr: &[u8]) -> f64 {
    let text = String::from_utf8_lossy(stderr);
    let tail = text.rsplit("True peak:").next().unwrap_or("");
    tail.lines()
        .find_map(|line| {
            let idx = line.find("Peak:")?;
            line[idx + "Peak:".len()..]
                .trim()
                .trim_end_matches("dBFS")
                .trim()
                .parse::<f64>()
                .ok()
        })
        .unwrap_or(f64::NAN)
}

async fn ffmpeg_true_peak_db_async(
    ffmpeg: &Path,
    path: &Path,
    timeout: Duration,
    cancel: Option<RenderCancel>,
) -> Result<f64> {
    let args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-nostats".into(),
        "-i".into(),
        path.as_os_str().to_os_string(),
        "-vn".into(),
        "-af".into(),
        "ebur128=peak=true".into(),
        "-f".into(),
        "null".into(),
        "-".into(),
    ];
    let output = run_capped_with_cancel(ffmpeg, args, None, timeout, cancel).await?;
    if !output.status.success() {
        return Err(Error::Invalid(format!(
            "decoded AAC true-peak probe failed: {}",
            stderr_tail(&output.stderr)
        )));
    }
    let peak = parse_ebur128_true_peak_db(&output.stderr);
    if peak.is_nan() {
        return Err(Error::Invalid(
            "could not read decoded AAC true peak".into(),
        ));
    }
    Ok(peak)
}

// ── proxy cache (480p / 720p) ────────────────────────────────

/// Removes an unpublished temporary output when a transcode future is
/// cancelled, times out, or returns an error before the atomic rename.
/// `Drop` is synchronous because async cleanup cannot run when a future is
/// cancelled.
struct TempOutputGuard {
    path: Option<PathBuf>,
}

impl TempOutputGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for TempOutputGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

async fn proxy_for(root: &Path, asset: &StudioAsset, height: u32) -> Result<(PathBuf, bool)> {
    if !matches!(height, 480 | 720) {
        return Err(Error::Invalid("proxy height must be 480 or 720".into()));
    }
    if asset.kind != StudioAssetKind::Video {
        return Err(Error::Invalid("only video assets get proxies".into()));
    }
    let source = resolve_asset_in(root, asset).await?;
    let key = sanitize_key(&asset.id, "asset");
    let cache = proxies_dir(root).join(format!("{key}-{height}.mp4"));
    if tokio::fs::metadata(&cache)
        .await
        .map(|m| m.len() > 0)
        .unwrap_or(false)
    {
        return Ok((cache, true));
    }
    paths::ensure_dir(&proxies_dir(root)).await?;
    let settings = clips::load_settings().await;
    let ffmpeg = clips::tool_for(&settings, "ffmpeg");
    let temp = proxies_dir(root).join(format!(
        ".{key}-{height}-{}.mp4",
        uuid::Uuid::new_v4().simple()
    ));
    let mut temp_guard = TempOutputGuard::new(temp.clone());
    let scale = if asset.width >= asset.height && asset.width > 0 {
        format!("scale=-2:min(ih\\,{height})")
    } else {
        format!("scale=min(iw\\,{height}):-2")
    };
    let args = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-y".into(),
        "-threads".into(),
        "1".into(),
        "-filter_threads".into(),
        "1".into(),
        "-i".into(),
        source.as_os_str().into(),
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "0:a:0?".into(),
        "-vf".into(),
        scale.into(),
        "-r".into(),
        "30".into(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "veryfast".into(),
        "-crf".into(),
        "28".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "96k".into(),
        "-movflags".into(),
        "+faststart".into(),
        "-f".into(),
        "mp4".into(),
        temp.as_os_str().into(),
    ];
    let output = run_capped(&ffmpeg, args, None, Duration::from_secs(180)).await?;
    if !output.status.success() {
        return Err(Error::Invalid(format!(
            "proxy encode failed: {}",
            stderr_tail(&output.stderr)
        )));
    }
    replace_file(&temp, &cache).await?;
    temp_guard.disarm();
    Ok((cache, false))
}

#[tauri::command]
pub async fn studio_proxy(asset: StudioAsset, height: u32) -> Result<StudioProxy> {
    let (path, cached) = proxy_for(&paths::root(), &asset, height).await?;
    Ok(StudioProxy {
        path: path.to_string_lossy().into_owned(),
        url: None,
        height,
        cached,
    })
}

// ── audio peaks cache (JSON stored with .v2.peaks suffix) ───────

/// v2 invalidates caches written before quad/5.1/7.1 normalize peaks were
/// measured after the stereo downmix. v1 files stored the raw channel peak
/// (e.g. 0.5 instead of 1.207) and would reintroduce the loudness mismatch.
fn peaks_cache_path(root: &Path, asset_id: &str) -> PathBuf {
    peaks_dir(root).join(format!("{}.v2.peaks", sanitize_key(asset_id, "asset")))
}

fn compute_peaks(samples: &[u8], buckets: usize) -> Vec<f64> {
    let count = samples.len() / 2;
    if count == 0 {
        return vec![0.0; buckets];
    }
    let mut out = Vec::with_capacity(buckets);
    for bucket in 0..buckets {
        let start = bucket * count / buckets;
        let end = ((bucket + 1) * count / buckets).max(start + 1).min(count);
        let mut peak = 0i32;
        for index in start..end {
            let lo = samples[index * 2] as i8 as i32;
            let hi = samples[index * 2 + 1] as i32;
            let sample = (hi << 8) | (lo & 0xff);
            let value = (sample as i16 as i32).abs();
            if value > peak {
                peak = value;
            }
        }
        out.push(((peak as f64 / 32768.0) * 1000.0).round() / 1000.0);
    }
    out
}

fn peak_from_buckets(buckets: &[f64]) -> f64 {
    buckets
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .fold(0.0_f64, f64::max)
        .clamp(0.0, 1.0)
}

/// Channel layouts where the exporter downmixes to stereo (`aformat=
/// channel_layouts=stereo`) before the shared limiter and the preview mirrors
/// the same matrix (`stereoDownmixTaps()` in model.ts): quad, 5.1 and 7.1.
fn has_ffmpeg_stereo_downmix(channels: u32) -> bool {
    matches!(channels, 4 | 6 | 8)
}

fn audio_peak_filter(channels: u32) -> &'static str {
    if has_ffmpeg_stereo_downmix(channels) {
        "aformat=sample_fmts=fltp:channel_layouts=stereo,astats=metadata=0:reset=0"
    } else {
        "astats=metadata=0:reset=0"
    }
}

async fn analyze_audio_peak(ffmpeg: &Path, source: &Path, channels: u32) -> Result<f64> {
    /* Keep stereo channels separate: the preview and FFmpeg mixer process
     * anti-phase L/R independently, so they must not cancel in normalize.
     * astats reports Overall Peak level dB as the maximum across all channels.
     * Quad/5.1/7.1 are downmixed first because the exporter and the preview
     * both limit the stereo mix, not the raw surround channels. */
    let args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-nostats".into(),
        "-nostdin".into(),
        "-i".into(),
        source.as_os_str().into(),
        "-vn".into(),
        "-af".into(),
        audio_peak_filter(channels).into(),
        "-f".into(),
        "null".into(),
        "-".into(),
    ];
    let output = run_capped(ffmpeg, args, None, Duration::from_secs(45)).await?;
    if !output.status.success() {
        return Err(Error::Invalid(format!(
            "audio peak analysis failed: {}",
            stderr_tail(&output.stderr)
        )));
    }
    let text = String::from_utf8_lossy(&output.stderr);
    let raw = text
        .lines()
        .filter_map(|line| {
            let idx = line.find("Peak level dB:")?;
            Some(line[idx + "Peak level dB:".len()..].trim())
        })
        .last()
        .ok_or_else(|| Error::Invalid("audio peak analysis produced no peak".into()))?;
    if raw.starts_with("-inf") {
        return Ok(0.0);
    }
    let db = raw
        .parse::<f64>()
        .map_err(|_| Error::Invalid(format!("invalid audio peak: {raw}")))?;
    let peak = 10f64.powf(db / 20.0);
    if !peak.is_finite() {
        return Err(Error::Invalid(format!("invalid audio peak: {raw}")));
    }
    Ok(peak.max(0.0))
}

async fn peaks_for(root: &Path, asset: &StudioAsset) -> Result<StudioPeaks> {
    let cache = peaks_cache_path(root, &asset.id);
    if let Ok(bytes) = tokio::fs::read(&cache).await {
        if let Ok(mut cached) = serde_json::from_slice::<StudioPeaks>(&bytes) {
            if cached.peak.is_some_and(f64::is_finite) {
                cached.cached = true;
                cached.asset_id = asset.id.clone();
                return Ok(cached);
            }
        }
    }
    if !asset.has_audio && asset.kind == StudioAssetKind::Image {
        return Ok(StudioPeaks {
            asset_id: asset.id.clone(),
            duration_sec: asset.duration_sec,
            sample_rate: 8000,
            buckets: vec![],
            peak: Some(0.0),
            channels: 0,
            cached: false,
        });
    }
    let source = resolve_asset_in(root, asset).await?;
    let settings = clips::load_settings().await;
    let probe = probe_media(&settings, &source, asset.kind).await?;
    if !probe.has_audio {
        return Ok(StudioPeaks {
            asset_id: asset.id.clone(),
            duration_sec: probe.duration_sec,
            sample_rate: 8000,
            buckets: vec![],
            peak: Some(0.0),
            channels: probe.channels,
            cached: false,
        });
    }
    paths::ensure_dir(&peaks_dir(root)).await?;
    let key = sanitize_key(&asset.id, "asset");
    let temp = peaks_dir(root).join(format!(
        ".{key}-{}.pcm",
        uuid::Uuid::new_v4().simple()
    ));
    let ffmpeg = clips::tool_for(&settings, "ffmpeg");
    let full_band_peak = analyze_audio_peak(&ffmpeg, &source, probe.channels).await?;
    let args = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-y".into(),
        "-threads".into(),
        "1".into(),
        "-i".into(),
        source.as_os_str().into(),
        "-vn".into(),
        "-ac".into(),
        "1".into(),
        "-ar".into(),
        "8000".into(),
        "-t".into(),
        "900".into(),
        "-f".into(),
        "s16le".into(),
        temp.as_os_str().into(),
    ];
    let output = run_capped(&ffmpeg, args, None, Duration::from_secs(45)).await?;
    if !output.status.success() {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(Error::Invalid(format!(
            "waveform extraction failed: {}",
            stderr_tail(&output.stderr)
        )));
    }
    let samples = tokio::fs::read(&temp).await?;
    let _ = tokio::fs::remove_file(&temp).await;
    let buckets = compute_peaks(&samples, 160);
    let result = StudioPeaks {
        asset_id: asset.id.clone(),
        duration_sec: probe.duration_sec,
        sample_rate: 8000,
        buckets,
        peak: Some(full_band_peak),
        channels: probe.channels,
        cached: false,
    };
    let bytes = serde_json::to_vec(&result)?;
    atomic_write(&cache, &bytes).await?;
    Ok(result)
}

#[tauri::command]
pub async fn studio_peaks(asset: StudioAsset) -> Result<StudioPeaks> {
    peaks_for(&paths::root(), &asset).await
}

// ── frame cache (thumbnail / hover / timeline strip) ─────────

fn frame_cache_path(root: &Path, asset_id: &str, width: u32, at_sec: f64) -> PathBuf {
    let ms = (clamp(at_sec, 0.0, 86_400.0) * 1000.0).round() as u64;
    frames_dir(root).join(format!(
        "{}-{}-{}.jpg",
        sanitize_key(asset_id, "asset"),
        width,
        ms
    ))
}

fn data_url_jpeg(bytes: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes))
}

async fn frame_for(root: &Path, asset: &StudioAsset, at_sec: f64, width: u32) -> Result<Option<String>> {
    if asset.kind == StudioAssetKind::Audio {
        return Ok(None);
    }
    let width = width.clamp(64, 640);
    let source = resolve_asset_in(root, asset).await?;
    let at = if asset.kind == StudioAssetKind::Image {
        0.0
    } else {
        clamp(at_sec, 0.0, (asset.duration_sec - 0.05).max(0.0))
    };
    let cache = frame_cache_path(root, &asset.id, width, at);
    if let Ok(bytes) = tokio::fs::read(&cache).await {
        if !bytes.is_empty() {
            return Ok(Some(data_url_jpeg(&bytes)));
        }
    }
    paths::ensure_dir(&frames_dir(root)).await?;
    let key = sanitize_key(&asset.id, "asset");
    let temp = frames_dir(root).join(format!(
        ".{key}-{}-{}.jpg",
        width,
        uuid::Uuid::new_v4().simple()
    ));
    let settings = clips::load_settings().await;
    let ffmpeg = clips::tool_for(&settings, "ffmpeg");
    let mut args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-y".into(),
        "-threads".into(),
        "1".into(),
    ];
    if asset.kind == StudioAssetKind::Image {
        if let Some(demuxer) = image_demuxer(&source) {
            args.push("-f".into());
            args.push(demuxer.into());
        }
    } else {
        args.push("-ss".into());
        args.push(format!("{at:.3}").into());
    }
    args.extend([
        OsString::from("-i"),
        source.as_os_str().to_owned(),
        OsString::from("-frames:v"),
        OsString::from("1"),
        OsString::from("-vf"),
        OsString::from(format!("scale={width}:-2")),
        OsString::from("-q:v"),
        OsString::from("4"),
        OsString::from("-f"),
        OsString::from("image2"),
        temp.as_os_str().to_owned(),
    ]);
    match run_capped(&ffmpeg, args, None, Duration::from_secs(20)).await {
        Ok(output) if output.status.success() => {
            let bytes = tokio::fs::read(&temp).await.unwrap_or_default();
            let _ = tokio::fs::remove_file(&temp).await;
            if bytes.is_empty() {
                return Ok(None);
            }
            let _ = atomic_write(&cache, &bytes).await;
            Ok(Some(data_url_jpeg(&bytes)))
        }
        _ => {
            let _ = tokio::fs::remove_file(&temp).await;
            Ok(None)
        }
    }
}

#[tauri::command]
pub async fn studio_frame(asset: StudioAsset, at_sec: f64, width: u32) -> Result<Option<String>> {
    frame_for(&paths::root(), &asset, at_sec, width).await
}

// ── render graph helpers ─────────────────────────────────────

#[derive(Clone)]
struct ResolvedMedia {
    path: PathBuf,
    kind: StudioAssetKind,
    duration_sec: f64,
    /// Video stream duration from ffprobe (container duration fallback).
    video_duration_sec: f64,
    /// Native video frame rate from ffprobe. Media clip in-points are snapped
    /// to this grid so FFmpeg's accurate seek starts audio and video on the
    /// same source frame instead of leaving audio up to one frame ahead.
    fps: f64,
    has_audio: bool,
    /// Full-bandwidth mono peak used by the shared normalize gain contract.
    peak: f64,
}

#[derive(Clone)]
struct RenderInput {
    path: PathBuf,
    image: bool,
    start_sec: Option<f64>,
    image_duration: f64,
}

fn parse_hex_color(raw: &str, fallback: &str) -> (String, u8) {
    fn clean(value: &str, fallback: &str) -> String {
        let v = value.trim().trim_start_matches('#');
        let valid = if v.len() == 3 {
            v.chars()
                .all(|c| c.is_ascii_hexdigit())
                .then(|| v.chars().flat_map(|c| [c, c]).collect::<String>())
        } else if v.len() == 6 || v.len() == 8 {
            v.chars()
                .all(|c| c.is_ascii_hexdigit())
                .then(|| v.to_string())
        } else {
            None
        };
        valid.unwrap_or_else(|| fallback.trim_start_matches('#').to_string())
    }
    let value = clean(raw, fallback);
    let rgb = value.chars().take(6).collect::<String>().to_ascii_uppercase();
    let alpha = if value.len() >= 8 {
        u8::from_str_radix(&value[6..8], 16).unwrap_or(255)
    } else {
        255
    };
    (format!("0x{rgb}"), alpha)
}

/// Escape a font path for use inside the single-quoted `fontfile='...'`
/// option of an FFmpeg filtergraph.
///
/// FFmpeg parses the value twice: first the filtergraph tokenizer (where the
/// outer `'...'` protects whitespace and graph metacharacters such as `,;[]`),
/// then the option parser (where `\`, `:`, and `'` are special). A literal
/// apostrophe therefore has to carry `\'` into the option parser while also
/// closing and reopening the graph quote. On Windows, path separators are
/// normalized to `/`; on POSIX a backslash is a legal filename character and
/// must be escaped rather than rewritten.
fn filter_escape_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    let text = text.replace('\\', "/");
    let mut escaped = String::with_capacity(text.len() * 2);
    for ch in text.chars() {
        match ch {
            '\\' | ':' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            '\'' => {
                // Option-level `\'`, encoded across a graph quote boundary:
                // literal backslash inside quotes, close quote, escaped
                // literal quote, reopen quote.
                escaped.push('\\');
                escaped.push_str("'\\''");
            }
            _ => escaped.push(ch),
        }
    }
    escaped
}

fn drawtext_font_option(font: Option<&str>) -> String {
    match font {
        Some(path) => format!("fontfile='{}'", filter_escape_path(Path::new(path))),
        None => "font='Sans'".to_string(),
    }
}

fn find_font(bold: bool) -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(font) = std::env::var("FULLMOON_STUDIO_FONT") {
        if !font.trim().is_empty() {
            candidates.push(font);
        }
    }
    let home_font = dirs::home_dir()
        .map(|h| h.join(".local/share/fonts/NotoSansCJK-VF.ttc"))
        .filter(|p| p.is_file());
    if let Some(home) = home_font {
        candidates.push(home.to_string_lossy().into_owned());
    }
    if bold {
        candidates.extend([
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-KR-Bold.otf",
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Bold.ttc",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "C:/Windows/Fonts/malgunbd.ttf",
        ].map(String::from));
    }
    candidates.extend([
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-KR-Regular.otf",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "C:/Windows/Fonts/malgun.ttf",
        "C:/Windows/Fonts/arial.ttf",
    ].map(String::from));
    if let Some(found) = candidates.into_iter().find(|p| Path::new(p).is_file()) {
        return Some(found);
    }
    let pattern = if bold {
        "Noto Sans CJK KR:style=Bold"
    } else {
        "Noto Sans CJK KR"
    };
    if let Ok(output) = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", pattern])
        .output()
    {
        if output.status.success() {
            let found = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if !found.is_empty() && Path::new(&found).is_file() {
                return Some(found);
            }
        }
    }
    None
}

/* Return the selected font's line-height ratio from hhea/head.
 * FFmpeg drawtext gets the same line advance as the preview's CSS line-height
 * so automatically wrapped multi-line captions keep their vertical rhythm. */
fn font_line_metrics(path: &Path) -> Option<f64> {
    let data = std::fs::read(path).ok()?;
    let u16_at = |at: usize| -> Option<u16> {
        let bytes = data.get(at..at + 2)?;
        Some(u16::from_be_bytes([bytes[0], bytes[1]]))
    };
    let u32_at = |at: usize| -> Option<u32> {
        let bytes = data.get(at..at + 4)?;
        Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    let i16_at = |at: usize| -> Option<i16> {
        let bytes = data.get(at..at + 2)?;
        Some(i16::from_be_bytes([bytes[0], bytes[1]]))
    };
    let mut font_offset = 0usize;
    if data.starts_with(b"ttcf") {
        let count = u32_at(8)? as usize;
        if count == 0 {
            return None;
        }
        font_offset = u32_at(12)? as usize;
    }
    let table_count = u16_at(font_offset + 4)? as usize;
    let mut head = None;
    let mut hhea = None;
    for index in 0..table_count {
        let record = font_offset + 12 + index * 16;
        let tag = data.get(record..record + 4)?;
        let table_offset = u32_at(record + 8)? as usize;
        if tag == b"head" {
            head = Some(table_offset);
        } else if tag == b"hhea" {
            hhea = Some(table_offset);
        }
    }
    let upem = u16_at(head? + 18)? as f64;
    let ascender = i16_at(hhea? + 4)? as f64;
    let descender = i16_at(hhea? + 6)? as f64;
    let line_gap = i16_at(hhea? + 8)? as f64;
    if upem <= 0.0 {
        return None;
    }
    Some((ascender - descender + line_gap) / upem)
}

fn keyframe_value_expr_with_var(
    keyframes: &[StudioKeyframe],
    field: fn(&StudioKeyframe) -> f64,
    fallback: f64,
    clip_start: f64,
    time_var: &str,
) -> String {
    if keyframes.is_empty() {
        return format!("{fallback:.6}");
    }
    let mut sorted: Vec<&StudioKeyframe> = keyframes.iter().collect();
    sorted.sort_by(|a, b| {
        a.at.partial_cmp(&b.at)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    // Normalized projects have no duplicate timestamps, but plans can be built
    // from legacy in-memory data. Collapse them before emitting nested if()
    // segments so a zero-length span cannot overwrite the next segment.
    let mut unique: Vec<&StudioKeyframe> = Vec::with_capacity(sorted.len());
    for keyframe in sorted {
        if let Some(previous) = unique.last_mut() {
            if (keyframe.at - previous.at).abs() <= KEYFRAME_TIME_EPSILON {
                *previous = keyframe;
                continue;
            }
        }
        unique.push(keyframe);
    }
    let sorted = unique;
    if sorted.len() == 1 {
        return format!("{:.6}", field(sorted[0]));
    }
    // Build a balanced search tree over the interpolation segments instead of
    // a linear if() chain. FFmpeg's expression parser rejects deeply nested
    // expressions, while the editor allows MAX_KEYFRAMES_PER_CLIP keyframes;
    // dropping or thinning keyframes makes export visibly diverge from
    // transformAt(). A balanced tree keeps O(log n) nesting and preserves
    // every segment.
    let expr = keyframe_expr_tree(&sorted, 0, sorted.len() - 1, field, clip_start, time_var);
    let first_at = clip_start + sorted[0].at.max(0.0);
    let last_at = clip_start + sorted[sorted.len() - 1].at.max(0.0);
    format!(
        "if(lt({time_var},{first_at:.4}),{:.6},if(lt({time_var},{last_at:.4}),{expr},{:.6}))",
        field(sorted[0]),
        field(sorted[sorted.len() - 1])
    )
}

fn keyframe_segment_expr(
    a: &StudioKeyframe,
    b: &StudioKeyframe,
    field: fn(&StudioKeyframe) -> f64,
    clip_start: f64,
    time_var: &str,
) -> String {
    let ga = clip_start + a.at.max(0.0);
    let gb = clip_start + b.at.max(0.0);
    let span = (gb - ga).max(0.0001);
    let va = field(a);
    let vb = field(b);
    let p = format!("(({time_var}-{ga:.4})/{span:.4})");
    let eased = if a.easing == StudioEasing::EaseInOut {
        format!("(({p})*({p})*(3-2*({p})))")
    } else {
        p
    };
    format!("({va:.6}+({:.6})*{eased})", vb - va)
}

fn keyframe_expr_tree(
    keyframes: &[&StudioKeyframe],
    lo: usize,
    hi: usize,
    field: fn(&StudioKeyframe) -> f64,
    clip_start: f64,
    time_var: &str,
) -> String {
    if hi - lo == 1 {
        return keyframe_segment_expr(
            keyframes[lo],
            keyframes[lo + 1],
            field,
            clip_start,
            time_var,
        );
    }
    let mid = lo + (hi - lo) / 2;
    let split = clip_start + keyframes[mid].at.max(0.0);
    let left = keyframe_expr_tree(keyframes, lo, mid, field, clip_start, time_var);
    let right = keyframe_expr_tree(keyframes, mid, hi, field, clip_start, time_var);
    format!("if(lt({time_var},{split:.4}),{left},{right})")
}

fn keyframe_value_expr(
    keyframes: &[StudioKeyframe],
    field: fn(&StudioKeyframe) -> f64,
    fallback: f64,
    clip_start: f64,
) -> String {
    keyframe_value_expr_with_var(keyframes, field, fallback, clip_start, "t")
}

fn keyframe_varies(
    keyframes: &[StudioKeyframe],
    field: fn(&StudioKeyframe) -> f64,
    fallback: f64,
) -> bool {
    if keyframes.len() < 2 {
        return false;
    }
    let first = field(&keyframes[0]);
    keyframes
        .iter()
        .skip(1)
        .any(|keyframe| (field(keyframe) - first).abs() > 0.0001)
        && !keyframes.iter().all(|keyframe| (field(keyframe) - fallback).abs() < 0.000001)
}

fn keyframe_value_at(
    keyframes: &[StudioKeyframe],
    field: fn(&StudioKeyframe) -> f64,
    fallback: f64,
    local_time: f64,
) -> f64 {
    if keyframes.is_empty() {
        return fallback;
    }
    let mut sorted: Vec<&StudioKeyframe> = keyframes.iter().collect();
    sorted.sort_by(|a, b| {
        a.at.partial_cmp(&b.at)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if sorted.len() == 1 {
        return field(sorted[0]);
    }
    let time = local_time.max(0.0);
    if time <= sorted[0].at {
        return field(sorted[0]);
    }
    if time >= sorted[sorted.len() - 1].at {
        return field(sorted[sorted.len() - 1]);
    }
    for index in 0..sorted.len() - 1 {
        let a = sorted[index];
        let b = sorted[index + 1];
        if time <= b.at {
            let span = (b.at - a.at).max(1e-6);
            let raw = ((time - a.at) / span).clamp(0.0, 1.0);
            let eased = if a.easing == StudioEasing::EaseInOut {
                raw * raw * (3.0 - 2.0 * raw)
            } else {
                raw
            };
            return field(a) + (field(b) - field(a)) * eased;
        }
    }
    field(sorted[sorted.len() - 1])
}

fn clip_static_scale(clip: &StudioClip) -> f64 {
    clamp(
        clip.keyframes
            .first()
            .map(|keyframe| keyframe.scale)
            .unwrap_or(clip.scale),
        0.02,
        8.0,
    )
}

fn clip_min_scale(clip: &StudioClip) -> f64 {
    if clip.keyframes.is_empty() {
        return clip_static_scale(clip);
    }
    clip.keyframes
        .iter()
        .map(|keyframe| keyframe.scale)
        .fold(f64::INFINITY, f64::min)
        .clamp(0.02, 8.0)
}

fn clip_scale_varies(clip: &StudioClip) -> bool {
    keyframe_varies(&clip.keyframes, |keyframe| keyframe.scale, clip.scale)
}

fn keyframe_rotation_radians(
    keyframes: &[StudioKeyframe],
    fallback_deg: f64,
    clip_start: f64,
) -> (String, bool) {
    let rotating = keyframes
        .iter()
        .any(|k| k.rotation.abs() > 0.01 || (k.rotation - fallback_deg).abs() > 0.01)
        || fallback_deg.abs() > 0.01;
    let field = |k: &StudioKeyframe| k.rotation.to_radians();
    let expr = keyframe_value_expr(keyframes, field, fallback_deg.to_radians(), clip_start);
    (expr, rotating)
}

fn color_grade_chain(preset: StudioColorPreset) -> String {
    match preset {
        StudioColorPreset::None => String::new(),
        StudioColorPreset::Warm => {
            ",eq=contrast=1.04:saturation=1.16:brightness=0.025,colorbalance=rs=0.04:bs=-0.03".into()
        }
        StudioColorPreset::Cool => {
            ",eq=contrast=1.06:saturation=0.92:brightness=-0.01,colorbalance=rs=-0.03:bs=0.05".into()
        }
        StudioColorPreset::Vivid => ",eq=contrast=1.12:saturation=1.45:brightness=0.01".into(),
        StudioColorPreset::Mono => ",hue=s=0,eq=contrast=1.12".into(),
        StudioColorPreset::Cinematic => {
            ",eq=contrast=1.16:saturation=0.84:brightness=-0.018,colorbalance=rm=0.04:bm=-0.03".into()
        }
    }
}

type RgbMatrix = [[f64; 3]; 3];

fn rgb_matrix_mul(left: &RgbMatrix, right: &RgbMatrix) -> RgbMatrix {
    let mut out = [[0.0; 3]; 3];
    for (row, out_row) in out.iter_mut().enumerate() {
        for (col, out_cell) in out_row.iter_mut().enumerate() {
            *out_cell = (0..3).map(|k| left[row][k] * right[k][col]).sum();
        }
    }
    out
}

/* CSS Filter Effects matrices, matching COLOR_PRESETS in the preview. The
 * preview applies these as CSS `filter` functions to the flattened graphic
 * element (text + background) before compositing, which filters straight RGB
 * and preserves alpha. */
fn css_saturate(amount: f64) -> RgbMatrix {
    let s = amount;
    [
        [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
        [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
        [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
    ]
}

fn css_sepia(amount: f64) -> RgbMatrix {
    let s = amount;
    [
        [0.393 + 0.607 * (1.0 - s), 0.769 - 0.769 * (1.0 - s), 0.189 - 0.189 * (1.0 - s)],
        [0.349 - 0.349 * (1.0 - s), 0.686 + 0.314 * (1.0 - s), 0.168 - 0.168 * (1.0 - s)],
        [0.272 - 0.272 * (1.0 - s), 0.534 - 0.534 * (1.0 - s), 0.131 + 0.869 * (1.0 - s)],
    ]
}

fn css_grayscale() -> RgbMatrix {
    [[0.2126, 0.7152, 0.0722]; 3]
}

fn css_hue_rotate(degrees: f64) -> RgbMatrix {
    let radians = degrees.to_radians();
    let c = radians.cos();
    let s = radians.sin();
    [
        [0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928],
        [0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283],
        [0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072],
    ]
}

fn rgb_mixer_filter(matrix: &RgbMatrix) -> String {
    let channels = [
        ("rr", matrix[0][0]),
        ("rg", matrix[0][1]),
        ("rb", matrix[0][2]),
        ("gr", matrix[1][0]),
        ("gg", matrix[1][1]),
        ("gb", matrix[1][2]),
        ("br", matrix[2][0]),
        ("bg", matrix[2][1]),
        ("bb", matrix[2][2]),
    ];
    let mut filter = String::from("colorchannelmixer=");
    for (index, (name, value)) in channels.into_iter().enumerate() {
        if index > 0 {
            filter.push(':');
        }
        filter.push_str(&format!("{name}={value:.8}"));
    }
    filter
}

/* swscale expands 8-bit full-range RGB to 16-bit as v*256 and folds it back
 * with (v+128)>>8. Doing the CSS contrast in that 16-bit domain keeps the
 * matrix/contrast rounding within one 8-bit step of the browser while leaving
 * alpha untouched (lutrgb only writes RGB). */
const GRAPHIC_RGB16_MAX: f64 = 65280.0;
const GRAPHIC_RGB16_HALF: f64 = 32640.0;

fn rgb16_contrast_filter(amount: f64) -> String {
    let offset = GRAPHIC_RGB16_HALF * (1.0 - amount);
    let offset_term = if offset >= 0.0 {
        format!("+{offset:.4}")
    } else {
        format!("{offset:.4}")
    };
    let expr = format!(
        "clip(val*{amount:.8}{offset_term}+0.5,0,{GRAPHIC_RGB16_MAX:.0})"
    );
    format!("lutrgb=r='{expr}':g='{expr}':b='{expr}'")
}

/* Text/sticker score the same presets as media in the Inspector, but their
 * RGBA layers must not go through the media chain: FFmpeg's YUV filters
 * (`hue`, `eq`, `colorbalance`) auto-scale rgba/gbrap to yuva444p and back,
 * which corrupts straight RGB and luminance. Keep the grade in planar RGB and
 * mirror the exact CSS function order (including intermediate clamps) so the
 * preview and export agree on text, caption boxes and stickers. */
fn graphic_color_grade_filters(preset: StudioColorPreset) -> Vec<String> {
    match preset {
        StudioColorPreset::None => Vec::new(),
        StudioColorPreset::Warm => vec![
            rgb_mixer_filter(&css_sepia(0.18)),
            rgb_mixer_filter(&css_saturate(1.16)),
            rgb16_contrast_filter(1.04),
        ],
        StudioColorPreset::Cool => vec![
            rgb_mixer_filter(&rgb_matrix_mul(&css_hue_rotate(8.0), &css_saturate(0.92))),
            rgb16_contrast_filter(1.06),
        ],
        StudioColorPreset::Vivid => vec![
            rgb_mixer_filter(&css_saturate(1.45)),
            rgb16_contrast_filter(1.12),
        ],
        StudioColorPreset::Mono => vec![
            rgb_mixer_filter(&css_grayscale()),
            rgb16_contrast_filter(1.12),
        ],
        StudioColorPreset::Cinematic => vec![
            rgb16_contrast_filter(1.16),
            rgb_mixer_filter(&rgb_matrix_mul(&css_sepia(0.10), &css_saturate(0.84))),
        ],
    }
}

/* Keep caption line breaks identical to `wrapCaptionText()` in the editor.
 * Widths are thousandths of an em and deliberately conservative: each bucket
 * is at least the widest advance measured across the bundled Pretendard
 * Regular/SemiBold/ExtraBold faces (CSS weight 700 resolves to ExtraBold) and
 * Noto Sans CJK, so every wrapped line fits the 82% * 1920 safe-area budget
 * after 0.24em box padding in both the preview and FFmpeg drawtext. */
const CAPTION_LINE_BUDGET_MILLI: f64 = 1_574_400.0; // 0.82 * 1920 * 1000
const CAPTION_HORIZONTAL_PADDING_MILLI: i32 = 480;

fn caption_breakable(ch: char) -> bool {
    let cp = ch as u32;
    (0x1100..=0x11FF).contains(&cp)
        || (0x2E80..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7AF).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE30..=0xFE4F).contains(&cp)
        || (0xFF00..=0xFFEF).contains(&cp)
        || (0x20000..=0x3FFFD).contains(&cp)
        || (0x2600..=0x27BF).contains(&cp)
        || (0x1F000..=0x1FAFF).contains(&cp)
}

fn caption_char_width_milli(ch: char) -> i32 {
    if ch.is_whitespace() {
        return 350;
    }
    if caption_breakable(ch) {
        let cp = ch as u32;
        return if (0x2600..=0x27BF).contains(&cp) || (0x1F000..=0x1FAFF).contains(&cp) {
            1200
        } else {
            1040
        };
    }
    match ch {
        'W' | '%' => 1060,
        'M' | 'm' | 'w' | '@' | '#' | '&' => 920,
        'i' | 'I' | 'l' | 'j' | 't' | 'f' | 'r' | '|' | '.' | ',' | ':' | ';' | '\''
        | '!' => 440,
        'A'..='Z' => 800,
        'a'..='z' | '0'..='9' => 720,
        c if (c as u32) < 128 => 700,
        _ => 920,
    }
}

fn caption_max_line_milli(font_size: f64) -> i32 {
    let size = if font_size.is_finite() { font_size.max(1.0) } else { 42.0 };
    (((CAPTION_LINE_BUDGET_MILLI / size).floor() as i32) - CAPTION_HORIZONTAL_PADDING_MILLI)
        .max(2000)
}

/* Emoji grapheme clusters: ZWJ families, skin-tone modifiers, variation
 * selectors, tag sequences, keycaps and regional-indicator flags are measured
 * and wrapped as one unit, matching `wrapCaptionText()` in the editor. */
fn caption_is_emoji_cp(cp: u32) -> bool {
    (0x2600..=0x27BF).contains(&cp) || (0x1F000..=0x1FAFF).contains(&cp)
}

fn caption_is_regional_indicator(cp: u32) -> bool {
    (0x1F1E6..=0x1F1FF).contains(&cp)
}

fn caption_is_keycap_base(cp: u32) -> bool {
    (0x30..=0x39).contains(&cp) || cp == 0x23 || cp == 0x2A
}

fn caption_cluster_start(ch: char) -> bool {
    let cp = ch as u32;
    caption_is_emoji_cp(cp) || caption_is_keycap_base(cp)
}

fn caption_cluster_end(chars: &[char], start: usize) -> usize {
    let cp = chars[start] as u32;
    if caption_is_keycap_base(cp)
        && start + 2 < chars.len()
        && chars[start + 1] as u32 == 0xFE0F
        && chars[start + 2] as u32 == 0x20E3
    {
        return start + 3;
    }
    if !caption_is_emoji_cp(cp) {
        return start + 1;
    }
    let mut i = start + 1;
    if caption_is_regional_indicator(cp)
        && i < chars.len()
        && caption_is_regional_indicator(chars[i] as u32)
    {
        return i + 1;
    }
    while i < chars.len() {
        let next = chars[i] as u32;
        if next == 0xFE0E
            || next == 0xFE0F
            || (0x1F3FB..=0x1F3FF).contains(&next)
            || next == 0x20E3
            || (0xE0020..=0xE007F).contains(&next)
        {
            i += 1;
            continue;
        }
        if next == 0x200D && i + 1 < chars.len() && caption_is_emoji_cp(chars[i + 1] as u32) {
            i += 2;
            continue;
        }
        break;
    }
    i
}

fn caption_cluster_width_milli(chars: &[char], start: usize, end: usize) -> i32 {
    if end - start == 1 {
        caption_char_width_milli(chars[start])
    } else {
        1200
    }
}

fn caption_range_width_milli(chars: &[char]) -> i32 {
    let mut width = 0i32;
    let mut i = 0usize;
    while i < chars.len() {
        let end = caption_cluster_end(chars, i);
        width += caption_cluster_width_milli(chars, i, end);
        i = end;
    }
    width
}

fn append_caption_literal(
    atom: &str,
    max_width: i32,
    line: &mut String,
    line_width: &mut i32,
    wrapped: &mut Vec<String>,
) {
    let chars: Vec<char> = atom.chars().collect();
    let mut k = 0usize;
    while k < chars.len() {
        let end = caption_cluster_end(&chars, k);
        let width = caption_cluster_width_milli(&chars, k, end);
        if !line.is_empty() && *line_width + width > max_width {
            wrapped.push(std::mem::take(line));
            *line_width = 0;
        }
        line.extend(&chars[k..end]);
        *line_width += width;
        k = end;
    }
}

fn wrap_caption_text(content: &str, font_size: f64) -> String {
    let max_width = caption_max_line_milli(font_size);
    let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
    let mut wrapped = Vec::new();
    for paragraph in normalized.split('\n') {
        let chars: Vec<char> = paragraph.chars().collect();
        let mut line = String::new();
        let mut line_width = 0i32;
        let mut pending = String::new();
        let mut pending_width = 0i32;
        let mut i = 0usize;
        while i < chars.len() {
            let ch = chars[i];
            if ch.is_whitespace() {
                pending.push(ch);
                pending_width += caption_char_width_milli(ch);
                i += 1;
                continue;
            }
            let mut atom = String::new();
            if caption_cluster_start(ch) {
                let end = caption_cluster_end(&chars, i);
                atom.extend(&chars[i..end]);
                i = end;
            } else if caption_breakable(ch) {
                atom.push(ch);
                i += 1;
            } else {
                while i < chars.len() {
                    let next = chars[i];
                    if next.is_whitespace() || caption_breakable(next) {
                        break;
                    }
                    atom.push(next);
                    i += 1;
                }
            }
            let atom_width = caption_range_width_milli(&atom.chars().collect::<Vec<char>>());
            if line.is_empty() {
                if pending_width > 0 {
                    if pending_width + atom_width <= max_width {
                        line.push_str(&pending);
                        line_width = pending_width;
                    }
                    pending.clear();
                    pending_width = 0;
                }
                if line_width + atom_width <= max_width {
                    line.push_str(&atom);
                    line_width += atom_width;
                } else {
                    append_caption_literal(&atom, max_width, &mut line, &mut line_width, &mut wrapped);
                }
            } else if line_width + pending_width + atom_width <= max_width {
                line.push_str(&pending);
                line.push_str(&atom);
                line_width += pending_width + atom_width;
                pending.clear();
                pending_width = 0;
            } else {
                wrapped.push(std::mem::take(&mut line));
                line_width = 0;
                pending.clear();
                pending_width = 0;
                if atom_width <= max_width {
                    line = atom;
                    line_width = atom_width;
                } else {
                    append_caption_literal(&atom, max_width, &mut line, &mut line_width, &mut wrapped);
                }
            }
        }
        if pending_width > 0 && line_width + pending_width <= max_width {
            line.push_str(&pending);
        }
        wrapped.push(line);
    }
    wrapped.join("\n")
}

fn blend_mode_name(blend: StudioBlend) -> &'static str {
    match blend {
        StudioBlend::Normal => "normal",
        StudioBlend::Screen => "screen",
        StudioBlend::Multiply => "multiply",
        StudioBlend::Overlay => "overlay",
        StudioBlend::Lighten => "lighten",
    }
}

/// FFmpeg's atempo filter windows `sample_rate / 24` samples rounded up to a
/// power of two (2048 samples at 48 kHz) and its first output advances half a
/// window. Resampling first pins that half-window to 1024 samples, making the
/// priming silence needed to keep the clip's audio on the video's source
/// timestamp deterministic for every input file.
const ATEMPO_RATE: f64 = 48_000.0;
const ATEMPO_HALF_WINDOW_SEC: f64 = 1024.0 / ATEMPO_RATE;

fn atempo_stages(speed: f64) -> Vec<f64> {
    let mut remaining = clamp(speed, 0.25, 4.0);
    if (remaining - 1.0).abs() < 0.0001 {
        return Vec::new();
    }
    let mut values = Vec::new();
    while remaining > 2.0001 {
        values.push(2.0);
        remaining /= 2.0;
    }
    while remaining < 0.4999 {
        values.push(0.5);
        remaining /= 0.5;
    }
    values.push(remaining);
    values
}

fn atempo_chain(speed: f64) -> String {
    atempo_stages(speed)
        .into_iter()
        .map(|value| format!(",atempo={value:.4}"))
        .collect::<String>()
}

/// Silence that must prime the atempo stage chain so its first output sample
/// corresponds to the clip's source in-point instead of advancing WSOLA by
/// half a window. Each stage adds another half-window in its own input time
/// (48 kHz after the first stage), propagated through preceding tempo
/// factors. Priming with silence avoids leaking audible pre-roll from before
/// the trim in-point.
fn atempo_prime_sec(speed: f64) -> f64 {
    let mut product = 1.0;
    let mut windows = 0.0;
    for stage in atempo_stages(speed) {
        windows += product;
        product *= stage;
    }
    windows * ATEMPO_HALF_WINDOW_SEC
}

/// `adelay` defaults to whole milliseconds, which quantizes a clip start by
/// up to 24 samples at 48 kHz. Emit an explicit sample count so contiguous
/// split segments land on the audio sample grid instead of overlapping (a
/// peak-doubling pop) or leaving silent holes at the seam.
fn audio_delay_samples_arg(seconds: f64) -> Option<String> {
    let samples = (seconds.max(0.0) * 48_000.0).round() as u64;
    (samples > 0).then(|| format!("{samples}S:all=1"))
}

/// FFmpeg's accurate `-ss` seek keeps the first video frame whose PTS is at or
/// after the requested time. Snap the clip in-point to that frame so video and
/// audio consume the same source instant. A 0.1 ms guard keeps container
/// timebase rounding from making `-ss` skip the intended frame; it is far
/// below one audio sample and one output frame.
fn align_source_start_to_frame(start: f64, fps: f64) -> f64 {
    if !start.is_finite() || start <= 0.0 || !fps.is_finite() || fps <= 0.0 {
        return start.max(0.0);
    }
    let frame = (start * fps - 1e-6).ceil().max(0.0);
    (frame / fps - 0.0001).max(0.0)
}

#[derive(Clone, Copy, Debug)]
struct ClipSourceTiming {
    source_start: f64,
    source_span: f64,
    /// Input-domain silence that primes the atempo chain so speed changes
    /// begin on the same source timestamp as the video frame grid.
    atempo_prime: f64,
}

impl ClipSourceTiming {
    fn input_start(self) -> f64 {
        self.source_start.max(0.0)
    }
}

fn render_clip_timing(clip: &StudioClip, asset: &ResolvedMedia) -> ClipSourceTiming {
    let align_to_video = clip.kind == StudioClipKind::Media
        && asset.kind == StudioAssetKind::Video
        && asset.fps > 0.0;
    clip_source_timing(clip, asset, align_to_video)
}

/// Timestamp of the last frame a constant-frame-rate video of `duration` and
/// `fps` can expose. Used by freeze-only clips whose `source_start` points at
/// the exclusive source end: seeking there can land past EOF, most visibly
/// below 20 fps where the 50 ms end guard spans more than a whole frame.
fn last_video_frame_time(duration: f64, fps: f64) -> f64 {
    if !duration.is_finite() || duration <= 0.0 {
        return 0.0;
    }
    if fps.is_finite() && fps > 0.0 {
        let frames = ((duration * fps) + 1e-3).floor().max(1.0);
        ((frames - 1.0) / fps).max(0.0)
    } else {
        (duration - 0.1).max(0.0)
    }
}

fn clip_source_timing(
    clip: &StudioClip,
    asset: &ResolvedMedia,
    align_to_video: bool,
) -> ClipSourceTiming {
    let (requested_start, source_span) = effective_source_range(clip, asset);
    let freeze_only = clip.source_span <= 0.0001
        && clip.freeze > 0.002
        && clip.duration <= clip.freeze + 0.06;
    let source_start = if freeze_only {
        // A head trim that consumed the whole source leaves `source_start`
        // at the exclusive source end. Clamp the held frame to the last
        // decodable frame so export never seeks past EOF and renders only the
        // canvas; higher frame rates keep the same frame as before.
        let video_duration = if asset.video_duration_sec > 0.0 {
            asset.video_duration_sec
        } else {
            asset.duration_sec
        };
        let clamped = clip
            .source_start
            .min(last_video_frame_time(video_duration, asset.fps));
        if align_to_video {
            align_source_start_to_frame(clamped, asset.fps)
                .min((asset.duration_sec - 0.001).max(0.0))
        } else {
            clamped
        }
    } else if align_to_video {
        align_source_start_to_frame(requested_start, asset.fps)
            .min((asset.duration_sec - 0.001).max(0.0))
    } else {
        requested_start
    };
    let atempo_prime = if source_span > 0.0001 {
        atempo_prime_sec(clip.speed)
    } else {
        0.0
    };
    ClipSourceTiming {
        source_start,
        source_span,
        atempo_prime,
    }
}

/// Clip-local fade envelope shared by visual layers and the audio chain.
fn clip_fades(clip: &StudioClip, siblings: &[StudioClip]) -> (f64, f64) {
    let overlap_prev = siblings
        .iter()
        .filter(|other| other.id != clip.id && other.crossfade > 0.0)
        .filter_map(|other| {
            let end = other.start + other.duration;
            if other.start < clip.start && end > clip.start {
                Some(other.crossfade.min(end - clip.start))
            } else {
                None
            }
        })
        .fold(0.0_f64, f64::max);
    let fade_in = clip.fade_in.max(overlap_prev).min(clip.duration);
    let mut fade_out = clip.fade_out.max(clip.crossfade);
    if clip.transition.is_active() && siblings.len() >= 2 {
        fade_out = fade_out.max(clip.transition_duration);
    }
    (fade_in.max(0.0), fade_out.clamp(0.0, clip.duration))
}

fn effective_source_range(clip: &StudioClip, asset: &ResolvedMedia) -> (f64, f64) {
    let max_start = (asset.duration_sec - 0.05).max(0.0);
    let start = clamp(clip.source_start, 0.0, max_start);
    let remaining = (asset.duration_sec - start).max(0.04);
    // The editor normalizes every media/audio clip to
    // duration = source_span / speed + freeze. A zero span with a matching
    // freeze hold is therefore a deliberate "head trim consumed the source,
    // only the held tail remains" state, not the legacy sentinel for a
    // missing source_span. Keep the remaining.min(30s) fallback only for the
    // legacy shape (zero span with no freeze hold behind it).
    let freeze_only = clip.source_span <= 0.0001
        && clip.freeze > 0.002
        && clip.duration <= clip.freeze + 0.06;
    let span = if freeze_only {
        0.0
    } else if clip.source_span > 0.0001 {
        clip.source_span.clamp(0.0, remaining)
    } else {
        remaining.min(30.0)
    };
    (start, span)
}

/// Nearest sample on the fixed 48 kHz audio mix grid. Positive fade lengths
/// are separately floored to one sample, so a sub-sample fade never becomes an
/// invalid `afade` with ns=0. Zero-length fades are not emitted at all.
fn audio_fade_samples(seconds: f64) -> u64 {
    (seconds.max(0.0) * 48_000.0).round() as u64
}

/// One mixed audio clip after its clip-local chain has been emitted.
/// `start`/`end` are timeline seconds (after `adelay`), used to derive the
/// same ducking windows the preview computes in `audioMixAt()`.
#[derive(Clone)]
struct AudioMixEntry {
    ducking: bool,
    label: String,
    start: f64,
    end: f64,
}

struct RenderGraph<'a> {
    parts: Vec<String>,
    inputs: Vec<RenderInput>,
    canvas: String,
    audio: Vec<AudioMixEntry>,
    next_id: usize,
    opacity_seq: usize,
    job_dir: &'a Path,
    width: u32,
    height: u32,
    fps: u32,
    total: f64,
    audio_only: bool,
    audio_trim: f64,
    // diagnostics the unit tests assert against
    used_chroma: bool,
    used_overlay: bool,
    used_drawtext: bool,
    used_blur: bool,
    used_blend: bool,
    used_audio: bool,
}

/// Audio mix contract shared with `launcher/src/studio/model.ts`
/// (`STUDIO_DUCKING_GAIN` / `STUDIO_NORMALIZE_*` / `STUDIO_MIX_CEILING`).
/// Ducking drops to 0.28 whenever an audible non-ducking ("voice") clip is on
/// the timeline. Normalize is a real peak leveler: `target / peak` clamped to
/// +/-12 dB, using the same `StudioPeaks.peak` value the preview receives.
/// The master soft-knee limiter is a pointwise `aeval` curve identical to the
/// preview WaveShaperNode, so stacked clips land on the same ceiling. The aeval
/// stage runs at 192 kHz (4x) and downsamples back to 48 kHz so inter-sample
/// peaks from high-frequency or dense material are also shaped. The 0.88
/// target / 0.89 ceiling leave ~1 dBFS codec headroom for lossy AAC delivery.
const AUDIO_DUCKING_GAIN: f64 = 0.28;
const AUDIO_NORMALIZE_TARGET_PEAK: f64 = 0.88;
const AUDIO_NORMALIZE_MIN_GAIN: f64 = 0.25;
const AUDIO_NORMALIZE_MAX_GAIN: f64 = 4.0;
const AUDIO_MIX_CEILING: f64 = 0.89;
const AUDIO_LIMITER_KNEE: f64 = 0.88;
const AUDIO_LIMITER_OVERSAMPLE_RATE: u32 = 192_000;
/// Native AAC-LC can reconstruct dense full-band noise above the shared
/// limiter ceiling. The export checks an audio-only AAC probe and applies a
/// post-limiter trim only when the decoded true peak would cross this target.
const AUDIO_AAC_TRUE_PEAK_TARGET_DB: f64 = -0.25;
const AUDIO_AAC_TRIM_SAFETY: f64 = 0.96;
const AUDIO_AAC_TRIM_MIN: f64 = 0.25;
const AUDIO_AAC_TRIM_ATTEMPTS: usize = 4;
/// Hard cap on audio-only AAC probe encodes. The first `ATTEMPTS` probes step
/// toward the target; any remaining probes halve the trim so a non-monotonic
/// AAC reconstruction bump can never leave the delivered master above target.
const AUDIO_AAC_TRIM_MAX_PROBES: usize = 6;
/// Preview probes re-run the same audio-only AAC round trip as export, so the
/// preview's post-limiter gain matches the delivered master. Bound the
/// timeline and wall time to keep editing responsive on long timelines.
/// 360s lets 120s+ projects reach at least one probe inside the 20s budget;
/// the deadline-aware probe keeps the measured/targeted trim on expiry instead
/// of discarding it and reverting to unity.
const AUDIO_PREVIEW_TRIM_MAX_DURATION: f64 = 360.0;
const AUDIO_PREVIEW_TRIM_TIMEOUT: Duration = Duration::from_secs(20);

fn preview_deadline_hit(deadline: Option<std::time::Instant>) -> bool {
    deadline.is_some_and(|at| std::time::Instant::now() >= at)
}

fn preview_probe_timeout(deadline: Option<std::time::Instant>) -> Duration {
    match deadline {
        Some(at) => at
            .saturating_duration_since(std::time::Instant::now())
            .min(Duration::from_secs(45 * 60)),
        None => Duration::from_secs(45 * 60),
    }
}

/// Cooperative cancellation shared by the Tauri render command, the AAC
/// preflight probes, and the main FFmpeg encode. Dropping a Tauri future is
/// not cancellation: the user gets an explicit request that kills the child
/// process and lets the scratch guard remove every partial file.
#[derive(Clone)]
struct RenderCancel(watch::Receiver<bool>);

impl RenderCancel {
    fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }

    async fn wait(mut self) {
        if self.is_cancelled() {
            return;
        }
        loop {
            if self.0.changed().await.is_err() {
                // The registry entry is gone, so no later cancel can reach
                // this job. Fail closed instead of encoding without a handle.
                return;
            }
            if self.is_cancelled() {
                return;
            }
        }
    }
}

async fn wait_for_cancel(cancel: Option<RenderCancel>) {
    match cancel {
        Some(cancel) => cancel.wait().await,
        None => std::future::pending::<()>().await,
    }
}

fn check_cancelled(cancel: &Option<RenderCancel>) -> Result<()> {
    if cancel.as_ref().is_some_and(RenderCancel::is_cancelled) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

type RenderCancelMap = HashMap<String, watch::Sender<bool>>;

fn render_cancel_registry() -> &'static StdMutex<RenderCancelMap> {
    static REGISTRY: OnceLock<StdMutex<RenderCancelMap>> = OnceLock::new();
    REGISTRY.get_or_init(|| StdMutex::new(HashMap::new()))
}

fn register_render_cancel(render_id: &str) -> RenderCancel {
    let (tx, rx) = watch::channel(false);
    let mut registry = render_cancel_registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(previous) = registry.insert(render_id.to_string(), tx) {
        let _ = previous.send(true);
    }
    RenderCancel(rx)
}

fn finish_render_cancel(render_id: &str) {
    let mut registry = render_cancel_registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    registry.remove(render_id);
}

fn request_render_cancel(render_id: &str) {
    let mut registry = render_cancel_registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(tx) = registry.get(render_id) {
        if tx.send(true).is_err() {
            registry.remove(render_id);
        }
    }
}

/// Pick the preview's delivery trim after a bounded probe. If the preview
/// budget expired while the last measured probe still overshot the true-peak
/// target, return the targeted next step (which already carries the 0.96
/// safety factor) instead of discarding the measurement and falling back to
/// unity. Export (no deadline) finishes the sweep and returns its measured best.
fn bounded_preview_trim(best_trim: f64, best_peak: f64, pending: Option<f64>) -> f64 {
    match pending {
        Some(next) if best_peak > AUDIO_AAC_TRUE_PEAK_TARGET_DB && next.is_finite() => {
            best_trim.min(next.clamp(AUDIO_AAC_TRIM_MIN, 1.0))
        }
        _ => best_trim,
    }
}

fn normalize_gain_for_peak(peak: f64) -> f64 {
    if !peak.is_finite() || peak <= 0.0001 {
        return 1.0;
    }
    (AUDIO_NORMALIZE_TARGET_PEAK / peak).clamp(AUDIO_NORMALIZE_MIN_GAIN, AUDIO_NORMALIZE_MAX_GAIN)
}

/// Pointwise limiter expression for one channel. Below 0.88 it is transparent;
/// between 0.88 and 1.0 a quadratic knee rises to 0.89, then `sgn()` preserves
/// the polarity of clipped inputs. `studioLimiterCurve()` in model.ts mirrors
/// this exact formula for WebAudio's WaveShaperNode.
fn audio_limiter_expr(channel: usize) -> String {
    let v = format!("val({channel})");
    let a = format!("min(1,abs({v}))");
    let span = 1.0 - AUDIO_LIMITER_KNEE;
    let t = format!("(({a}-{AUDIO_LIMITER_KNEE:.2})/{span:.2})");
    let range = AUDIO_MIX_CEILING - AUDIO_LIMITER_KNEE;
    format!(
        "if(gt(abs({v}),{AUDIO_LIMITER_KNEE:.2}),sgn({v})*({AUDIO_LIMITER_KNEE:.2}+{range:.2}*(2*{t}-{t}*{t})),{v})"
    )
}

fn audio_limiter_exprs() -> String {
    format!("{}|{}", audio_limiter_expr(0), audio_limiter_expr(1))
}

/// Shorts/Reels background blur mirrors the editor preview: the CSS layer
/// bleeds 8% past the stage (`inset: -8%`) for a 1.16x centered cover crop, and
/// its blur radius is proportional to the stage short side (24px at 1080px).
const BG_BLUR_ZOOM: f64 = 1.16;
const BG_BLUR_RADIUS_AT_1080: f64 = 24.0;

impl<'a> RenderGraph<'a> {
    fn new(
        job_dir: &'a Path,
        width: u32,
        height: u32,
        fps: u32,
        total: f64,
        audio_only: bool,
        audio_trim: f64,
    ) -> Self {
        let mut graph = Self {
            parts: Vec::new(),
            inputs: Vec::new(),
            canvas: "canvas0".into(),
            audio: Vec::new(),
            next_id: 0,
            opacity_seq: 0,
            job_dir,
            width,
            height,
            fps,
            total,
            audio_only,
            audio_trim,
            used_chroma: false,
            used_overlay: false,
            used_drawtext: false,
            used_blur: false,
            used_blend: false,
            used_audio: false,
        };
        if !audio_only {
            graph.parts.push(format!(
                "color=c=0x070B1A:s={}x{}:r={}:d={:.3},format=gbrap[canvas0]",
                width, height, fps, total
            ));
        }
        graph
    }

    fn label(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}{}", self.next_id)
    }

    fn add_input(&mut self, input: RenderInput) -> usize {
        let index = self.inputs.len();
        self.inputs.push(input);
        index
    }

    fn overlay_geometry(&self, clip: &StudioClip) -> (String, String) {
        let x_value = keyframe_value_expr(&clip.keyframes, |k| k.pos_x, clip.pos_x, clip.start);
        let y_value = keyframe_value_expr(&clip.keyframes, |k| k.pos_y, clip.pos_y, clip.start);
        (
            format!("(W-w)/2+({x_value})*W*0.43"),
            format!("(H-h)/2+({y_value})*H*0.43"),
        )
    }

    fn fade_suffix(&mut self, clip: &StudioClip, siblings: &[StudioClip]) -> Result<String> {
        let (fade_in, fade_out) = clip_fades(clip, siblings);
        if fade_in <= 0.0 && fade_out <= 0.0 {
            return Ok(String::new());
        }
        // FFmpeg's fade filter rounds duration to an integer frame count:
        // 50ms at 30fps becomes two frames, not the preview's continuous ramp.
        // Sample transitionAlpha() on the actual *timeline* frame grid after
        // setpts, independently of keyframed opacity and background alpha.
        let alpha_at = |time: f64| {
            let local = time - clip.start;
            let mut alpha = 1.0;
            if fade_in > 0.0 {
                alpha *= (local / fade_in).clamp(0.0, 1.0);
            }
            if fade_out > 0.0 {
                alpha *= ((clip.duration - local) / fade_out).clamp(0.0, 1.0);
            }
            alpha
        };
        let fps = self.fps as f64;
        let first_frame = (clip.start * fps).floor().max(0.0) as u64;
        let initial = alpha_at(first_frame as f64 / fps);
        let mut frames = BTreeSet::new();
        let mut sample_range = |start: f64, end: f64| {
            let first = ((start * fps).floor().max(0.0) as u64).max(first_frame + 1);
            let last = (end * fps).ceil().max(0.0) as u64;
            frames.extend(first..=last);
        };
        // Include the first frame after each ramp to restore unity/zero. Only
        // the fading ranges need commands (<= 2 * (5s * fps + 2)), even on a
        // multi-hour clip. A set deduplicates overlapping in/out envelopes;
        // their gains multiply, just as they do in transitionAlpha().
        if fade_in > 0.0 {
            sample_range(clip.start, clip.start + fade_in);
        }
        if fade_out > 0.0 {
            sample_range(
                clip.start + clip.duration - fade_out,
                clip.start + clip.duration,
            );
        }
        let instance = self.label("fade");
        let file_name = format!("{instance}.cmd");
        let mut commands = String::new();
        for frame in frames {
            let time = frame as f64 / fps;
            // sendcmd applies entries on the first PTS at/after their time.
            // Midpoints avoid decimal rounding deferring a value by one frame.
            let command_time = (frame as f64 - 0.5) / fps;
            commands.push_str(&format!(
                "{command_time:.6} colorchannelmixer@{instance} aa {:.6};\n",
                alpha_at(time)
            ));
        }
        std::fs::write(self.job_dir.join(&file_name), commands)
            .map_err(|e| Error::Invalid(format!("could not write visual fade curve: {e}")))?;
        Ok(format!(
            ",sendcmd=f={file_name},colorchannelmixer@{instance}=aa={initial:.6}"
        ))
    }

    fn build_audio_node(
        &mut self,
        input_index: usize,
        clip: &StudioClip,
        asset: &ResolvedMedia,
        siblings: &[StudioClip],
        timing: ClipSourceTiming,
    ) -> bool {
        if !asset.has_audio || clip.volume <= 0.0001 {
            return false;
        }
        let source_span = timing.source_span;
        let clip_duration = clip.duration.max(0.05);
        let mut chain = if source_span <= 0.0001 && clip.freeze > 0.002 {
            // The preview pauses the element at the start of a fully held
            // freeze, so export must emit silence instead of reading the rest
            // of the asset. The clip still registers its ducking window below,
            // matching audioMixAt()'s active-clip contract.
            format!(
                "anullsrc=r=48000:cl=stereo,atrim=duration={clip_duration:.4},asetpts=PTS-STARTPTS"
            )
        } else {
            let tempo = atempo_chain(clip.speed);
            let mut chain = if tempo.is_empty() {
                format!(
                    "[{input_index}:a]atrim=start=0:duration={source_span:.4},asetpts=PTS-STARTPTS"
                )
            } else {
                // Prime WSOLA with inaudible silence before stretching. The
                // atempo chain consumes this lead-in as its internal window,
                // so output t=0 maps to the clip's aligned source in-point
                // rather than playing audio from before the trim cut.
                format!(
                    "[{input_index}:a]atrim=start=0:duration={source_span:.4},asetpts=PTS-STARTPTS,aresample={ATEMPO_RATE:.0},adelay={:.4}:all=1{tempo}",
                    timing.atempo_prime * 1000.0
                )
            };
            chain.push_str(&format!(
                ",apad=whole_dur={clip_duration:.4},atrim=duration={clip_duration:.4},asetpts=PTS-STARTPTS"
            ));
            chain
        };
        // Preview `clipAudioGain()` applies the same peak-derived normalize
        // gain; fold it into this volume step so a clip with both normalize
        // and ducking lands on volume*normalize*0.28 in both renderers.
        let mut gain = clip.volume;
        if clip.normalize {
            gain *= normalize_gain_for_peak(asset.peak);
        }
        chain.push_str(&format!(",volume={gain:.4}"));
        // Apply every positive envelope, just like `clipAudioGain()`; a 2ms
        // cutoff silently discarded short explicit fades and auto-overlaps.
        // Convert before sample-count afade so source rates (8/44.1/96 kHz,
        // etc.) cannot change the length. Integer samples also avoid rounding
        // tiny positive durations to d=0 in a four-decimal time string.
        chain.push_str(",aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo");
        let (fade_in, fade_out) = clip_fades(clip, siblings);
        let fade_in = fade_in.min(clip_duration);
        let fade_out = fade_out.min(clip_duration);
        if fade_in > 0.0 {
            chain.push_str(&format!(
                ",afade=t=in:ss=0:ns={}",
                audio_fade_samples(fade_in).max(1)
            ));
        }
        if fade_out > 0.0 {
            chain.push_str(&format!(
                ",afade=t=out:ss={}:ns={}",
                audio_fade_samples(clip_duration - fade_out),
                audio_fade_samples(fade_out).max(1)
            ));
        }
        if let Some(delay) = audio_delay_samples_arg(clip.start) {
            chain.push_str(&format!(",adelay={delay}"));
        }
        let label = self.label("a");
        self.parts.push(format!("{chain}[{label}]"));
        let start = clip.start.max(0.0);
        self.audio.push(AudioMixEntry {
            ducking: clip.ducking,
            label,
            start,
            end: start + clip_duration,
        });
        self.used_audio = true;
        true
    }

    fn overlay_layer(
        &mut self,
        layer: &str,
        clip: &StudioClip,
        blend: StudioBlend,
    ) -> Result<()> {
        let (x, y) = self.overlay_geometry(clip);
        let enable = format!("between(t,{:.4},{:.4})", clip.start, clip.start + clip.duration);
        self.used_overlay = true;
        if blend == StudioBlend::Normal {
            let next = self.label("canvas");
            self.parts.push(format!(
                "[{}][{}]overlay=format=gbrp:x='{}':y='{}':enable='{}':eof_action=pass:shortest=0[{}]",
                self.canvas, layer, x, y, enable, next
            ));
            self.canvas = next;
            return Ok(());
        }
        // Alpha-aware, spatially and temporally localised blend. FFmpeg's
        // blend filter ignores alpha and `enable`, so a naive full-frame blend
        // tints the whole canvas. Instead:
        //   1. place the RGBA layer on a transparent full-frame carrier,
        //   2. extract that layer alpha into a full-frame mask (0 outside the
        //      clip, 0 where the clip is transparent, partial while fading),
        //   3. blend the carrier against the canvas in planar RGB (GBRAP),
        //      not FFmpeg's default yuv420 overlay path, so multiply/overlay
        //      run on the same RGB channels as CSS mix-blend-mode (c3 stays opaque),
        //   4. maskedmerge keeps the canvas wherever the mask is 0.
        let carrier = self.label("blendcarrier");
        self.parts.push(format!(
            "color=c=0x000000@0.0:s={}x{}:r={}:d={:.3},format=gbrap[{}]",
            self.width, self.height, self.fps, self.total, carrier
        ));
        let full_source = self.label("blendfull");
        self.parts.push(format!(
            "[{carrier}][{layer}]overlay=format=gbrp:x='{x}':y='{y}':enable='{enable}':eof_action=pass:shortest=0[{full_source}]"
        ));
        // A filtergraph output pad can only be consumed once. Split the
        // full-frame carrier so the alpha mask and RGB blend read the same
        // frame instead of FFmpeg silently reusing another branch's input.
        let full = self.label("blendfull");
        let full_mask = self.label("blendfullmask");
        self.parts
            .push(format!("[{full_source}]split=2[{full}][{full_mask}]"));
        let mask = self.label("blendmask");
        self.parts.push(format!(
            "[{full_mask}]alphaextract,format=gray,format=gbrap[{mask}]"
        ));
        let base = self.label("blendbase");
        let carry = self.label("blendmerge");
        self.parts.push(format!("[{}]split=2[{base}][{carry}]", self.canvas));
        let mode = blend_mode_name(blend);
        let mixed = self.label("blendmix");
        self.parts.push(format!(
            "[{base}][{full}]blend=c0_mode={mode}:c1_mode={mode}:c2_mode={mode}:c3_mode=lighten:shortest=0[{mixed}]"
        ));
        let next = self.label("canvas");
        self.parts.push(format!(
            "[{carry}][{mixed}][{mask}]maskedmerge=planes=15[{next}]"
        ));
        self.canvas = next;
        self.used_blend = true;
        Ok(())
    }

    fn opacity_chain(&mut self, clip: &StudioClip) -> Result<String> {
        if !keyframe_varies(&clip.keyframes, |keyframe| keyframe.opacity, clip.opacity) {
            let opacity = keyframe_value_at(&clip.keyframes, |keyframe| keyframe.opacity, clip.opacity, 0.0)
                .clamp(0.0, 1.0);
            return Ok(format!("colorchannelmixer=aa={opacity:.4}"));
        }
        self.opacity_seq += 1;
        let id = self.opacity_seq;
        let file_name = format!("opacity-{id}.cmd");
        let instance = format!("opacity{id}");
        let duration = clip.duration.max(0.05);
        let frames = ((duration * self.fps as f64).ceil() as usize + 1).max(2);
        // sendcmd executes one command per frame. Keep the graph bounded for
        // very long clips by lowering the opacity sample rate, never by
        // dropping the keyframe curve altogether.
        let stride = (frames + 1799) / 1800;
        let stride = stride.max(1);
        let initial = keyframe_value_at(
            &clip.keyframes,
            |keyframe| keyframe.opacity,
            clip.opacity,
            0.0,
        )
        .clamp(0.0, 1.0);
        let mut commands = String::new();
        let mut frame = stride;
        while frame < frames {
            let target_time = (frame as f64 / self.fps as f64).min(duration);
            let value = keyframe_value_at(
                &clip.keyframes,
                |keyframe| keyframe.opacity,
                clip.opacity,
                target_time,
            )
            .clamp(0.0, 1.0);
            // sendcmd runs each entry on the first frame whose PTS is at or
            // after its timestamp. Place the target frame's value halfway
            // before it so it lands on frame N, not frame N-1.
            let command_time = (frame as f64 - 0.5) / self.fps as f64;
            commands.push_str(&format!(
                "{command_time:.6} colorchannelmixer@{instance} aa {value:.6};\n"
            ));
            frame += stride;
        }
        std::fs::write(self.job_dir.join(&file_name), commands)
            .map_err(|e| Error::Invalid(format!("could not write opacity curve: {e}")))?;
        Ok(format!(
            "sendcmd=f={file_name},colorchannelmixer@{instance}=aa={initial:.4}"
        ))
    }

    fn build_media_layer(
        &mut self,
        input_index: usize,
        clip: &StudioClip,
        asset: &ResolvedMedia,
        siblings: &[StudioClip],
        timing: ClipSourceTiming,
    ) -> Result<()> {
        let clip_duration = clip.duration.max(0.05);
        let is_image = asset.kind == StudioAssetKind::Image
            || clip.kind == StudioClipKind::Image;
        let base = if is_image {
            format!(
                "[{input_index}:v]trim=duration={clip_duration:.4},setpts=PTS-STARTPTS,fps={},format=rgba",
                self.fps
            )
        } else {
            let source_span = timing.source_span;
            let speed = clamp(clip.speed, 0.25, 4.0);
            let mut chain = if source_span <= 0.0001 && clip.freeze > 0.002 {
                // Preview baseDuration() is zero for a fully held freeze, so it
                // keeps the frame at source_start for the whole clip. Trim to
                // that single frame and clone it across the clip duration.
                format!(
                    "[{input_index}:v]trim=end_frame=1,tpad=stop_mode=clone:stop_duration={clip_duration:.4},fps={}",
                    self.fps
                )
            } else {
                // fps can round a short retimed source down to zero frames;
                // padding afterwards cannot recover the lost picture. Clone
                // before setpts too: it clears the frame-rate metadata tpad
                // needs to turn stop_duration into frames. Pad in source time,
                // then let the downstream trim bound the finite safety hold.
                let source_pad = clip_duration * speed;
                format!(
                    "[{input_index}:v]trim=start=0:duration={source_span:.4},tpad=stop_mode=clone:stop_duration={source_pad:.4},setpts=(PTS-STARTPTS)/{speed:.4},fps={}",
                    self.fps
                )
            };
            // Preview `baseDuration()` plays the trimmed source for
            // `source_span / speed` seconds and then holds its final frame
            // until the clip's out-point. Frontend-saved projects clamp
            // `freeze` to 10 s while leaving an extended `duration` intact, so
            // padding only `freeze` ended the layer early and exposed the
            // canvas for the rest of the clip. Pad the actual timeline
            // remainder (bounded by the clip duration) instead.
            let tail_hold = (clip_duration - source_span / speed).max(0.0);
            if tail_hold > 0.002 {
                chain.push_str(&format!(
                    ",tpad=stop_mode=clone:stop_duration={tail_hold:.4}"
                ));
            }
            chain.push_str(&format!(
                ",trim=duration={clip_duration:.4},setpts=PTS-STARTPTS,format=rgba"
            ));
            chain
        };

        let base_label = self.label("src");
        self.parts.push(format!("{base}[{base_label}]"));

        // Shorts/Reels: a cover-cropped blurred copy sits behind the contained
        // foreground. It is independent of the foreground transform, matching
        // the editor preview, and fades with the clip.
        let raw_label = if clip.background_blur {
            self.used_blur = true;
            let bg_raw = self.label("bgraw");
            let fg_raw = self.label("fgraw");
            self.parts
                .push(format!("[{base_label}]split=2[{bg_raw}][{fg_raw}]"));
            // Same geometry as the preview's `inset: -8%` bleed (1.16x cover
            // crop) and the same normalized blur: boxblur=24:2 at a 1080px
            // short side, scaled with the canvas like the CSS cqw blur.
            let short_side = self.width.min(self.height) as f64;
            let blur_radius = (BG_BLUR_RADIUS_AT_1080 * short_side / 1080.0)
                .round()
                .max(1.0) as u32;
            let blur_w = (self.width as f64 * BG_BLUR_ZOOM).round().max(1.0) as u32;
            let blur_h = (self.height as f64 * BG_BLUR_ZOOM).round().max(1.0) as u32;
            let fades = self.fade_suffix(clip, siblings)?;
            let bg_chain = format!(
                "[{bg_raw}]scale={}:{}:force_original_aspect_ratio=increase,crop={}:{},boxblur={}:2,eq=saturation=1.15,format=rgba,colorchannelmixer=aa=0.8200,setpts=PTS+{:.4}/TB{}",
                blur_w,
                blur_h,
                self.width,
                self.height,
                blur_radius,
                clip.start,
                fades
            );
            let bg_layer = self.label("bglayer");
            self.parts.push(format!("{bg_chain}[{bg_layer}]"));
            let next = self.label("canvas");
            self.parts.push(format!(
                "[{}][{}]overlay=format=gbrp:x=0:y=0:enable='between(t,{:.4},{:.4})':eof_action=pass:shortest=0[{}]",
                self.canvas,
                bg_layer,
                clip.start,
                clip.start + clip_duration,
                next
            ));
            self.canvas = next;
            self.used_overlay = true;
            fg_raw
        } else {
            base_label
        };

        let scale_animated = clip_scale_varies(clip);
        let static_scale = clip_static_scale(clip);
        let layer_w;
        let layer_h;
        let mut chain = format!("[{raw_label}]");
        let mut first = true;
        let mut push = |part: String| {
            if !first {
                chain.push(',');
            }
            first = false;
            chain.push_str(&part);
        };

        if clip.chroma_key.enabled {
            let (key_color, _) = parse_hex_color(&clip.chroma_key.color, "#00FF00");
            push(format!(
                "chromakey={key_color}:{:.4}:{:.4}",
                clamp(clip.chroma_key.similarity, 0.01, 0.8),
                clamp(clip.chroma_key.blend, 0.0, 1.0)
            ));
            self.used_chroma = true;
        }

        if scale_animated {
            let min_scale = clip_min_scale(clip);
            // zoompan can only zoom in (z >= 1) and `pad` rejects an input
            // larger than the canvas. Pre-fit down to the smallest keyframe
            // scale only when it shrinks the layer; an all-zoom-in curve
            // (min > 1, e.g. 1.2x..2.0x, also what out-of-range keyframe
            // timestamps clamped into the clip produce) must pre-fit at 100%
            // of the canvas, otherwise scale=768x432 + pad=640:360 makes
            // FFmpeg fail with EINVAL and write an empty file.
            let prefit_scale = min_scale.min(1.0);
            let min_w = round_even(self.width as f64 * prefit_scale).max(2);
            let min_h = round_even(self.height as f64 * prefit_scale).max(2);
            match clip.fit {
                StudioFit::Contain => push(format!(
                    "scale=w={min_w}:h={min_h}:force_original_aspect_ratio=decrease:force_divisible_by=2"
                )),
                StudioFit::Cover => {
                    push(format!(
                        "scale=w={min_w}:h={min_h}:force_original_aspect_ratio=increase:force_divisible_by=2"
                    ));
                    push(format!("crop={min_w}:{min_h}"));
                }
            }
            push(format!(
                "pad={}:{}:(ow-iw)/2:(oh-ih)/2:color=0x00000000",
                self.width, self.height
            ));
            // zoompan is the only FFmpeg filter that scales continuously with
            // stable output dimensions. Pre-fit at prefit_scale and zoom by
            // scale/prefit_scale, which is always >= 1.
            let scale_expr = keyframe_value_expr_with_var(
                &clip.keyframes,
                |keyframe| keyframe.scale,
                static_scale,
                0.0,
                "in_time",
            );
            push(format!(
                "zoompan=z='({scale_expr})/{prefit_scale:.6}':x='(iw-iw/zoom)/2':y='(ih-ih/zoom)/2':d=1:s={}x{}:fps={}",
                self.width, self.height, self.fps
            ));
            layer_w = self.width;
            layer_h = self.height;
        } else {
            let box_w = round_even(self.width as f64 * static_scale).max(2);
            let box_h = round_even(self.height as f64 * static_scale).max(2);
            match clip.fit {
                StudioFit::Contain => push(format!(
                    "scale=w={box_w}:h={box_h}:force_original_aspect_ratio=decrease:force_divisible_by=2"
                )),
                StudioFit::Cover => {
                    push(format!(
                        "scale=w={box_w}:h={box_h}:force_original_aspect_ratio=increase:force_divisible_by=2"
                    ));
                    push(format!("crop={box_w}:{box_h}"));
                }
            }
            layer_w = box_w;
            layer_h = box_h;
        }

        // Opacity curves are sampled per frame through sendcmd while the layer
        // still carries local timestamps. This drives colorchannelmixer at the
        // native filter speed instead of an expensive per-pixel geq pass.
        push(self.opacity_chain(clip)?);
        push(format!("setpts=PTS+{:.4}/TB", clip.start));

        let (angle_expr, rotating) =
            keyframe_rotation_radians(&clip.keyframes, clip.rotation, clip.start);
        if rotating {
            let diag = round_even(((layer_w as f64).powi(2) + (layer_h as f64).powi(2)).sqrt());
            push(format!(
                "rotate=angle='{angle_expr}':ow={diag}:oh={diag}:fillcolor=none"
            ));
        }
        let grade = color_grade_chain(clip.color_preset);
        if !grade.is_empty() {
            push(grade.trim_start_matches(',').to_string());
        }
        push("setsar=1".into());
        let fades = self.fade_suffix(clip, siblings)?;
        if !fades.is_empty() {
            for item in fades.trim_start_matches(',').split(',') {
                push(item.to_string());
            }
        }
        let layer = self.label("layer");
        self.parts.push(format!("{chain}[{layer}]"));
        self.overlay_layer(&layer, clip, clip.blend)
    }

    fn build_text_layer(
        &mut self,
        clip: &StudioClip,
        siblings: &[StudioClip],
    ) -> Result<()> {
        let duration = clip.duration.max(0.05);
        let is_sticker = clip.kind == StudioClipKind::Sticker;
        let (content, font_size, color, background, bold, align, padding_ratio) = if is_sticker {
            let sticker = clip.sticker.clone().unwrap_or_default();
            (
                sticker.glyph,
                sticker.size,
                sticker.color,
                sticker.background,
                true,
                "center".to_string(),
                0.18,
            )
        } else {
            let text = clip.text.clone().unwrap_or_default();
            (
                text.content,
                text.font_size,
                text.color,
                text.background,
                text.bold,
                text.align,
                0.24,
            )
        };
        let file_name = self.label("text");
        let text_file = self.job_dir.join(format!("{file_name}.txt"));
        let display_text = if is_sticker {
            content
        } else {
            wrap_caption_text(&content, font_size)
        };
        std::fs::write(&text_file, display_text.as_bytes())
            .map_err(|e| Error::Invalid(format!("could not write caption: {e}")))?;

        let scale_animated = clip_scale_varies(clip);
        let static_scale = clip_static_scale(clip);
        let draw_scale = if scale_animated {
            clip_min_scale(clip)
        } else {
            static_scale
        };
        let font_px = (font_size * self.width as f64 / 1920.0 * draw_scale)
            .clamp(1.0, 4096.0)
            .round() as u32;
        let font = find_font(bold);
        let font_opt = drawtext_font_option(font.as_deref());
        // Match `.studio-graphic { line-height: 1.16 }` on captions. The
        // selected Noto CJK face has a taller natural line box (1.448em), so
        // drawtext needs a negative line_spacing plus y_align=font to keep
        // wrapped multi-line captions at the same height and vertical center.
        // Stickers override line-height to 1 in CSS and keep their previous
        // single-line centering unchanged.
        let (line_opts, y_expr) = if is_sticker {
            (String::new(), "(h-text_h)/2".to_string())
        } else {
            const PREVIEW_LINE_HEIGHT: f64 = 1.16;
            let line_ratio = font
                .as_deref()
                .and_then(|path| font_line_metrics(Path::new(path)))
                .unwrap_or(PREVIEW_LINE_HEIGHT);
            let line_count = display_text.split('\n').count().max(1) as f64;
            let line_spacing = ((PREVIEW_LINE_HEIGHT - line_ratio) * font_px as f64).round() as i32;
            let line_advance = (line_ratio * font_px as f64 + line_spacing as f64).max(1.0);
            let text_height = line_advance * line_count;
            let text_y = (self.height as f64 - text_height) * 0.5
                + (PREVIEW_LINE_HEIGHT - line_ratio) * 0.5 * font_px as f64;
            (
                format!(":line_spacing={line_spacing}:y_align=font"),
                format!("{text_y:.2}"),
            )
        };
        let (fg_rgb, fg_alpha) = parse_hex_color(&color, "#FFFFFF");
        let (bg_rgb, bg_alpha) = parse_hex_color(&background, "#00000000");
        let align = match align.as_str() {
            "left" | "right" => align.as_str(),
            _ => "center",
        };
        let drawtext_common = format!(
            "drawtext={font_opt}:textfile={file_name}.txt:expansion=none:text_align={align}:fontsize={font_px}{line_opts}:x='(w-text_w)/2':y='{y_expr}'"
        );
        let mask_source = format!(
            "color=c=0x000000@0.0:s={}x{}:r={}:d={duration:.3},format=rgba",
            self.width, self.height, self.fps
        );
        let text_mask = self.label("textmask");
        let text_color_src = self.label("textsrc");
        let text_layer = self.label("textlayer");
        let text_alpha = if fg_alpha < 255 {
            format!(",colorchannelmixer=aa={:.6}", fg_alpha as f64 / 255.0)
        } else {
            String::new()
        };
        let text_drawtext = format!("{drawtext_common}:fontcolor=white:box=0");
        let merged_label;
        if bg_alpha > 2 {
            let box_mask_raw = self.label("boxmaskraw");
            let text_mask_raw = self.label("textmaskraw");
            let box_mask = self.label("boxmask");
            let box_src = self.label("boxsrc");
            let box_layer = self.label("boxlayer");
            let box_border = (font_px as f64 * padding_ratio).round() as u32;
            let box_drawtext = format!(
                "{drawtext_common}:fontcolor=white:box=1:boxcolor=white:boxborderw={box_border}"
            );
            let box_alpha = if bg_alpha < 255 {
                format!(",colorchannelmixer=aa={:.6}", bg_alpha as f64 / 255.0)
            } else {
                String::new()
            };
            /* drawtext's own alpha compositing premultiplies semi-transparent
             * font/box colours into the RGBA canvas (e.g. 0x0B101F@0.878 came
             * out as (9,14,27,a195) instead of straight (11,16,31,a224)).
             * Draw only opaque white coverage masks, then combine them with
             * the straight CSS colours and multiply alpha explicitly. */
            self.parts.push(format!(
                "{mask_source},split=2[{box_mask_raw}][{text_mask_raw}]"
            ));
            self.parts.push(format!(
                "[{box_mask_raw}]{box_drawtext},alphaextract,format=gray[{box_mask}]"
            ));
            self.parts.push(format!(
                "[{text_mask_raw}]{text_drawtext},alphaextract,format=gray[{text_mask}]"
            ));
            self.parts.push(format!(
                "color=c={bg_rgb}:s={}x{}:r={}:d={duration:.3},format=gbrap[{box_src}]",
                self.width, self.height, self.fps
            ));
            self.parts.push(format!(
                "[{box_src}][{box_mask}]alphamerge{box_alpha}[{box_layer}]"
            ));
            self.parts.push(format!(
                "color=c={fg_rgb}:s={}x{}:r={}:d={duration:.3},format=gbrap[{text_color_src}]",
                self.width, self.height, self.fps
            ));
            self.parts.push(format!(
                "[{text_color_src}][{text_mask}]alphamerge{text_alpha}[{text_layer}]"
            ));
            merged_label = self.label("graphicmerge");
            self.parts.push(format!(
                "[{box_layer}][{text_layer}]overlay=format=gbrp[{merged_label}]"
            ));
        } else {
            self.parts.push(format!(
                "{mask_source},{text_drawtext},alphaextract,format=gray[{text_mask}]"
            ));
            self.parts.push(format!(
                "color=c={fg_rgb}:s={}x{}:r={}:d={duration:.3},format=gbrap[{text_color_src}]",
                self.width, self.height, self.fps
            ));
            self.parts.push(format!(
                "[{text_color_src}][{text_mask}]alphamerge{text_alpha}[{text_layer}]"
            ));
            merged_label = text_layer;
        }

        let mut chain = format!("[{merged_label}]");
        let mut first = true;
        let mut push = |part: String| {
            if !first {
                chain.push(',');
            }
            first = false;
            chain.push_str(&part);
        };

        // Match the preview CSS filter on the flattened graphic element:
        // grade straight RGB (alpha untouched) before geometric resampling.
        let grade_filters = graphic_color_grade_filters(clip.color_preset);
        if !grade_filters.is_empty() {
            push("format=gbrap16".into());
            for filter in &grade_filters {
                push(filter.clone());
            }
            push("format=gbrap".into());
        }

        // Opacity keyframes run on the local clip timeline (0..duration).
        // Keep them on straight RGBA so premultiplying for scale/rotate can
        // still restore the exact colour contribution at anti-aliased edges.
        push(self.opacity_chain(clip)?);

        let (angle_expr, rotating) =
            keyframe_rotation_radians(&clip.keyframes, clip.rotation, clip.start);
        let geometric = scale_animated || rotating;
        if geometric {
            push("premultiply=inplace=1".into());
        }
        if scale_animated {
            let min_scale = clip_min_scale(clip);
            let scale_expr = keyframe_value_expr_with_var(
                &clip.keyframes,
                |keyframe| keyframe.scale,
                static_scale,
                0.0,
                "in_time",
            );
            push(format!(
                "zoompan=z='({scale_expr})/{min_scale:.6}':x='(iw-iw/zoom)/2':y='(ih-ih/zoom)/2':d=1:s={}x{}:fps={}",
                self.width, self.height, self.fps
            ));
        }
        push(format!("setpts=PTS+{:.4}/TB", clip.start));
        if rotating {
            let diag = round_even(
                ((self.width as f64).powi(2) + (self.height as f64).powi(2)).sqrt(),
            );
            push(format!(
                "rotate=angle='{angle_expr}':ow={diag}:oh={diag}:fillcolor=none"
            ));
        }
        if geometric {
            push("unpremultiply=inplace=1".into());
        }
        push("setsar=1".into());
        let fades = self.fade_suffix(clip, siblings)?;
        if !fades.is_empty() {
            for item in fades.trim_start_matches(',').split(',') {
                push(item.to_string());
            }
        }
        self.used_drawtext = true;
        let layer = self.label("graphic");
        self.parts.push(format!("{chain}[{layer}]"));
        // The full-canvas graphic layer already contains the centered text, so
        // overlay only applies position keyframes, blend and enable timing.
        self.overlay_layer(&layer, clip, clip.blend)
    }

    fn finalize(mut self) -> Result<String> {
        if !self.audio_only {
            self.parts.push(format!(
                "[{}]format=yuv420p,setsar=1[vout]",
                self.canvas
            ));
        }
        let entries = std::mem::take(&mut self.audio);
        if entries.is_empty() {
            self.parts.push(format!(
                "anullsrc=r=48000:cl=stereo,atrim=duration={:.4},aformat=sample_fmts=fltp:channel_layouts=stereo[aout]",
                self.total
            ));
        } else {
            // Preview `audioMixAt()` treats every active audible clip whose
            // `ducking` flag is off as a voice and drops every ducking clip to
            // 0.28 for as long as it overlaps. Replicate that with explicit
            // timeline windows instead of a level-dependent sidechain: a quiet
            // or muted voice must duck exactly like a loud one.
            let voice_windows = merge_audio_windows(
                entries
                    .iter()
                    .filter(|entry| !entry.ducking)
                    .map(|entry| (entry.start, entry.end))
                    .collect(),
            );
            let mut labels: Vec<String> = Vec::with_capacity(entries.len());
            for entry in &entries {
                let windows = if entry.ducking {
                    intersect_audio_windows(&voice_windows, entry.start, entry.end)
                } else {
                    Vec::new()
                };
                if windows.is_empty() {
                    labels.push(entry.label.clone());
                    continue;
                }
                let ducked = self.label("duck");
                self.parts.push(format!(
                    "[{}]aeval=exprs='{}':c=stereo,aformat=sample_fmts=fltp:channel_layouts=stereo[{}]",
                    entry.label,
                    audio_duck_exprs(&windows),
                    ducked
                ));
                labels.push(ducked);
            }
            let mixed = self.mix_labels(&labels, "mixraw");
            let trim = if (self.audio_trim - 1.0).abs() > 1e-6 {
                format!(",volume={:.6}", self.audio_trim)
            } else {
                String::new()
            };
            self.parts.push(format!(
                "[{mixed}]aresample={AUDIO_LIMITER_OVERSAMPLE_RATE},aeval=exprs='{}':c=stereo,aresample=48000{trim},apad=whole_dur={:.4},atrim=duration={:.4},aformat=sample_fmts=fltp:channel_layouts=stereo[aout]",
                audio_limiter_exprs(),
                self.total,
                self.total
            ));
        }
        Ok(self.parts.join(";\n"))
    }

    fn mix_labels(&mut self, labels: &[String], prefix: &str) -> String {
        if labels.len() == 1 {
            return labels[0].clone();
        }
        let label = self.label(prefix);
        let inputs = labels
            .iter()
            .map(|label| format!("[{label}]"))
            .collect::<String>();
        self.parts.push(format!(
            "{inputs}amix=inputs={}:duration=longest:normalize=0:dropout_transition=0[{label}]",
            labels.len()
        ));
        label
    }
}

/// Merge overlapping `[start, end)` voice windows into disjoint spans.
fn merge_audio_windows(mut windows: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    windows.retain(|(start, end)| end > start);
    windows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (start, end) in windows {
        if let Some(last) = merged.last_mut() {
            if start <= last.1 {
                last.1 = last.1.max(end);
                continue;
            }
        }
        merged.push((start, end));
    }
    merged
}

/// Clip a ducking clip's `[start, end)` against the merged voice windows.
fn intersect_audio_windows(voice: &[(f64, f64)], start: f64, end: f64) -> Vec<(f64, f64)> {
    voice
        .iter()
        .filter_map(|&(a, b)| {
            let lo = a.max(start);
            let hi = b.min(end);
            (hi > lo).then_some((lo, hi))
        })
        .collect()
}

/// First 48 kHz sample at or after `seconds`, clamped at zero. A tiny guard
/// keeps exact sample-grid timestamps inclusive despite binary floating point
/// (`1.0 * 48000.0` can land just above the integer).
fn audio_duck_sample(seconds: f64) -> u64 {
    (seconds.max(0.0) * 48_000.0 - 1e-6).ceil() as u64
}

/// Per-sample `aeval` gain expressions for a ducking clip, matching
/// `audioMixAt()`'s `time >= start && time < end` contract on the 48 kHz
/// sample grid. FFmpeg's `volume` `enable` timeline gate is evaluated once per
/// audio filter frame (here 1024-4096 samples after `aformat`), so the export
/// stepped late by up to one whole frame; `adelay` also leaves its frame PTS
/// one ulp below the boundary, which broke `gte(t,...)`. `aeval`'s `n` is the
/// global output sample index of the (already delayed) clip label, so integer
/// sample comparison puts the 0.28 step on the exact sample the preview uses.
fn audio_duck_exprs(windows: &[(f64, f64)]) -> String {
    let condition = windows
        .iter()
        .map(|(start, end)| {
            let first = audio_duck_sample(*start);
            let after_last = audio_duck_sample(*end);
            format!("gte(n,{first})*lt(n,{after_last})")
        })
        .collect::<Vec<_>>()
        .join("+");
    let gain = format!("if({condition},{AUDIO_DUCKING_GAIN:.4},1)");
    format!("val(0)*{gain}|val(1)*{gain}")
}

// ── plan assembly ────────────────────────────────────────────

struct RenderPlan {
    inputs: Vec<RenderInput>,
    script: String,
    flags: PlanFlags,
}

#[derive(Debug, Clone, Default)]
struct PlanFlags {
    chroma: bool,
    overlay: bool,
    drawtext: bool,
    blur: bool,
    blend: bool,
    audio: bool,
}

fn build_render_plan(
    project: &StudioProject,
    resolved: &HashMap<String, ResolvedMedia>,
    job_dir: &Path,
    width: u32,
    height: u32,
    fps: u32,
    total: f64,
) -> Result<RenderPlan> {
    build_render_plan_with_audio(project, resolved, job_dir, width, height, fps, total, false, 1.0)
}

fn build_render_plan_with_audio(
    project: &StudioProject,
    resolved: &HashMap<String, ResolvedMedia>,
    job_dir: &Path,
    width: u32,
    height: u32,
    fps: u32,
    total: f64,
    audio_only: bool,
    audio_trim: f64,
) -> Result<RenderPlan> {
    let mut graph = RenderGraph::new(job_dir, width, height, fps, total, audio_only, audio_trim);
    let solo_any = project.tracks.iter().any(|track| track.solo);
    let active = |track: &StudioTrack| !track.muted && (!solo_any || track.solo);

    // Visual tracks are stored top-to-bottom, so composite them bottom-to-top.
    for track in project.tracks.iter().rev() {
        if track.kind == StudioTrackKind::Audio || !active(track) {
            continue;
        }
        for clip in &track.clips {
            match clip.kind {
                StudioClipKind::Text | StudioClipKind::Sticker => {
                    if !audio_only {
                        graph.build_text_layer(clip, &track.clips)?;
                    }
                }
                StudioClipKind::Audio => {
                    let Some(asset_id) = clip.asset_id.as_deref() else {
                        continue;
                    };
                    let Some(asset) = resolved.get(asset_id) else {
                        return Err(Error::Invalid(format!(
                            "clip {} references an unknown asset",
                            clip.id
                        )));
                    };
                    let timing = render_clip_timing(clip, asset);
                    // A legacy/restored project can hold a silent recording
                    // (or any video/image) as an audio-kind clip. Keep its
                    // picture on visual tracks and only open an input when the
                    // clip actually contributes picture or audio.
                    let is_image = asset.kind == StudioAssetKind::Image;
                    let has_picture = !audio_only && asset.kind != StudioAssetKind::Audio;
                    let has_audio = asset.has_audio && clip.volume > 0.0001;
                    if !has_picture && !has_audio {
                        continue;
                    }
                    let input_index = graph.add_input(RenderInput {
                        path: asset.path.clone(),
                        image: is_image,
                        start_sec: if is_image { None } else { Some(timing.input_start()) },
                        image_duration: clip.duration + 0.5,
                    });
                    if has_picture {
                        graph.build_media_layer(input_index, clip, asset, &track.clips, timing)?;
                    }
                    if has_audio {
                        graph.build_audio_node(input_index, clip, asset, &track.clips, timing);
                    }
                }
                StudioClipKind::Media | StudioClipKind::Image => {
                    let Some(asset_id) = clip.asset_id.as_deref() else {
                        return Err(Error::Invalid(format!(
                            "clip {} has no media asset",
                            clip.id
                        )));
                    };
                    let Some(asset) = resolved.get(asset_id) else {
                        return Err(Error::Invalid(format!(
                            "clip {} references an unknown asset",
                            clip.id
                        )));
                    };
                    let is_image = asset.kind == StudioAssetKind::Image
                        || clip.kind == StudioClipKind::Image;
                    let has_clip_audio = clip.kind == StudioClipKind::Media
                        && asset.has_audio
                        && clip.volume > 0.0001;
                    if audio_only {
                        if !has_clip_audio || clip.volume <= 0.0001 {
                            continue;
                        }
                        let timing = render_clip_timing(clip, asset);
                        let input_index = graph.add_input(RenderInput {
                            path: asset.path.clone(),
                            image: false,
                            start_sec: Some(timing.input_start()),
                            image_duration: clip.duration + 0.5,
                        });
                        graph.build_audio_node(input_index, clip, asset, &track.clips, timing);
                        continue;
                    }
                    let timing = render_clip_timing(clip, asset);
                    let input_index = graph.add_input(RenderInput {
                        path: asset.path.clone(),
                        image: is_image,
                        start_sec: if is_image { None } else { Some(timing.input_start()) },
                        image_duration: clip.duration + 0.5,
                    });
                    if asset.kind != StudioAssetKind::Audio {
                        graph.build_media_layer(input_index, clip, asset, &track.clips, timing)?;
                    }
                    if has_clip_audio {
                        graph.build_audio_node(input_index, clip, asset, &track.clips, timing);
                    }
                }
            }
        }
    }

    // Audio-only tracks. They can also hold a media clip from an older project.
    for track in &project.tracks {
        if track.kind != StudioTrackKind::Audio || !active(track) {
            continue;
        }
        for clip in &track.clips {
            if clip.kind == StudioClipKind::Text || clip.kind == StudioClipKind::Sticker {
                continue;
            }
            let Some(asset_id) = clip.asset_id.as_deref() else {
                continue;
            };
            let Some(asset) = resolved.get(asset_id) else {
                return Err(Error::Invalid(format!(
                    "clip {} references an unknown asset",
                    clip.id
                )));
            };
            // A silent recording or muted clip contributes no audio. Skip its
            // input entirely so FFmpeg never opens a stream the graph cannot
            // reference (and can never be mis-addressed as `[i:a]`).
            if !asset.has_audio || clip.volume <= 0.0001 {
                continue;
            }
            let timing = render_clip_timing(clip, asset);
            let input_index = graph.add_input(RenderInput {
                path: asset.path.clone(),
                image: false,
                start_sec: Some(timing.input_start()),
                image_duration: clip.duration + 0.5,
            });
            graph.build_audio_node(input_index, clip, asset, &track.clips, timing);
        }
    }

    let flags = PlanFlags {
        chroma: graph.used_chroma,
        overlay: graph.used_overlay,
        drawtext: graph.used_drawtext,
        blur: graph.used_blur,
        blend: graph.used_blend,
        audio: graph.used_audio,
    };
    let inputs = graph.inputs.clone();
    let script = graph.finalize()?;
    Ok(RenderPlan {
        inputs,
        script,
        flags,
    })
}

async fn compute_aac_audio_trim(
    ffmpeg: &Path,
    project: &StudioProject,
    resolved: &HashMap<String, ResolvedMedia>,
    job_dir: &Path,
    width: u32,
    height: u32,
    fps: u32,
    total: f64,
    capped: bool,
    deadline: Option<std::time::Instant>,
    cancel: Option<RenderCancel>,
) -> Result<(f64, bool)> {
    let script_path = job_dir.join("audio-true-peak-filter.txt");
    let probe_path = job_dir.join("audio-true-peak.m4a");
    let bitrate = delivery_audio_bitrate(capped);
    let mut trim = 1.0_f64;
    let mut best_trim = 1.0_f64;
    let mut best_peak = f64::INFINITY;
    let mut pending_trim: Option<f64> = None;
    let mut has_audio = false;
    let mut measured = false;
    for attempt in 0..AUDIO_AAC_TRIM_MAX_PROBES {
        check_cancelled(&cancel)?;
        // Preview gets a bounded wall-clock window. Stop starting new probes
        // once it is spent instead of cancelling the whole future and losing
        // the trim already measured on a long timeline.
        if preview_deadline_hit(deadline) {
            break;
        }
        let plan = build_render_plan_with_audio(
            project, resolved, job_dir, width, height, fps, total, true, trim,
        )?;
        if !plan.flags.audio {
            break;
        }
        has_audio = true;
        tokio::fs::write(&script_path, plan.script.as_bytes()).await?;
        let mut args: Vec<OsString> = vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-nostdin".into(),
            "-y".into(),
            "-threads".into(),
            "2".into(),
            "-filter_threads".into(),
            "1".into(),
        ];
        args.extend(input_args(&plan.inputs, fps));
        args.extend([
            "-filter_complex_script".into(),
            script_path.as_os_str().to_os_string(),
            "-map".into(),
            "[aout]".into(),
            "-vn".into(),
            "-c:a".into(),
            "aac".into(),
            "-aac_pns".into(),
            "0".into(),
            "-aac_tns".into(),
            "0".into(),
            "-b:a".into(),
            bitrate.into(),
            "-ar".into(),
            "48000".into(),
            "-ac".into(),
            "2".into(),
            "-t".into(),
            format!("{total:.4}").into(),
            "-movflags".into(),
            "+faststart".into(),
            "-f".into(),
            "mp4".into(),
            probe_path.as_os_str().to_os_string(),
        ]);
        let output = match run_capped_with_cancel(
            ffmpeg,
            args,
            Some(job_dir),
            preview_probe_timeout(deadline),
            cancel.clone(),
        )
        .await
        {
            Ok(output) => output,
            Err(err) => {
                if preview_deadline_hit(deadline) {
                    break;
                }
                let _ = tokio::fs::remove_file(&script_path).await;
                let _ = tokio::fs::remove_file(&probe_path).await;
                return Err(err);
            }
        };
        if !output.status.success() {
            if preview_deadline_hit(deadline) {
                break;
            }
            let _ = tokio::fs::remove_file(&script_path).await;
            let _ = tokio::fs::remove_file(&probe_path).await;
            return Err(Error::Invalid(format!(
                "AAC true-peak probe failed: {}",
                stderr_tail(&output.stderr)
            )));
        }
        let true_peak = match ffmpeg_true_peak_db_async(
            ffmpeg,
            &probe_path,
            preview_probe_timeout(deadline),
            cancel.clone(),
        )
        .await
        {
            Ok(peak) => peak,
            Err(err) => {
                if preview_deadline_hit(deadline) {
                    break;
                }
                let _ = tokio::fs::remove_file(&script_path).await;
                let _ = tokio::fs::remove_file(&probe_path).await;
                return Err(err);
            }
        };
        measured = true;
        if !true_peak.is_finite() {
            if true_peak.is_infinite() && true_peak.is_sign_negative() {
                best_trim = trim;
                best_peak = true_peak;
                pending_trim = None;
                break;
            }
            let _ = tokio::fs::remove_file(&script_path).await;
            let _ = tokio::fs::remove_file(&probe_path).await;
            return Err(Error::Invalid(format!(
                "decoded AAC true peak was not finite: {true_peak}"
            )));
        }
        if true_peak < best_peak {
            best_peak = true_peak;
            best_trim = trim;
        }
        // Native AAC-LC's reconstruction is slightly non-monotonic with input
        // level on pathological high-frequency/noise material. Keep a small
        // safety step, remember the best already-measured trim so a later
        // probe can never regress a passing baseline, and fall back to a
        // bounded halving sweep when the targeted steps bounce.
        let Some(next) = next_aac_trim(attempt, trim, true_peak) else {
            pending_trim = None;
            break;
        };
        pending_trim = Some(next);
        trim = next;
    }
    let _ = tokio::fs::remove_file(&script_path).await;
    let _ = tokio::fs::remove_file(&probe_path).await;
    if !has_audio {
        return Ok((1.0, measured));
    }
    Ok((
        bounded_preview_trim(best_trim, best_peak, pending_trim),
        measured,
    ))
}

/// Pick the next AAC preflight trim after `true_peak_db` was measured at
/// `trim`. Returns `None` once the probe budget is spent or the measured peak
/// is already at/below target. The first `AUDIO_AAC_TRIM_ATTEMPTS` probes take
/// a targeted step toward the true-peak target; later probes halve the trim
/// (still bounded by `AUDIO_AAC_TRIM_MAX_PROBES`) so non-monotonic AAC
/// reconstruction cannot end with a master that still exceeds the target.
fn next_aac_trim(attempt: usize, trim: f64, true_peak_db: f64) -> Option<f64> {
    if true_peak_db <= AUDIO_AAC_TRUE_PEAK_TARGET_DB || !trim.is_finite() {
        return None;
    }
    if attempt + 1 >= AUDIO_AAC_TRIM_MAX_PROBES {
        return None;
    }
    let next = if attempt + 1 < AUDIO_AAC_TRIM_ATTEMPTS {
        let scale = 10_f64.powf((AUDIO_AAC_TRUE_PEAK_TARGET_DB - true_peak_db) / 20.0)
            * AUDIO_AAC_TRIM_SAFETY;
        let max_trim = (trim - 0.005).max(AUDIO_AAC_TRIM_MIN);
        (trim * scale).clamp(AUDIO_AAC_TRIM_MIN, max_trim)
    } else {
        (trim * 0.5).max(AUDIO_AAC_TRIM_MIN)
    };
    if next.is_finite() && next < trim - 1e-4 {
        Some(next)
    } else {
        None
    }
}

fn input_args(inputs: &[RenderInput], fps: u32) -> Vec<OsString> {
    let mut args = Vec::new();
    for input in inputs {
        if input.image {
            if let Some(demuxer) = image_demuxer(&input.path) {
                args.push("-f".into());
                args.push(demuxer.into());
                if demuxer == "gif" {
                    // `gif` has no image2 `loop`/`framerate` options. The
                    // generic input loop keeps a GIF alive for the full clip.
                    args.extend(["-stream_loop".into(), "-1".into()]);
                } else {
                    args.extend([
                        "-loop".into(),
                        "1".into(),
                        "-framerate".into(),
                        OsString::from(fps.to_string()),
                    ]);
                }
                args.extend([
                    "-t".into(),
                    OsString::from(format!("{:.3}", input.image_duration + 1.0)),
                ]);
            } else {
                args.extend([
                    "-loop".into(),
                    "1".into(),
                    "-framerate".into(),
                    OsString::from(fps.to_string()),
                    "-t".into(),
                    OsString::from(format!("{:.3}", input.image_duration + 1.0)),
                ]);
            }
        } else if let Some(start) = input.start_sec {
            if start > 0.0005 {
                args.extend([OsString::from("-ss"), OsString::from(format!("{start:.6}"))]);
            }
        }
        args.extend([
            OsString::from("-i"),
            input.path.as_os_str().to_os_string(),
        ]);
    }
    args
}

fn gpu_encoder_candidates(codec: StudioCodec) -> Vec<&'static str> {
    match codec {
        StudioCodec::H264 => vec![
            "h264_nvenc",
            "h264_qsv",
            "h264_amf",
            "h264_vaapi",
            "h264_videotoolbox",
        ],
        StudioCodec::Hevc => vec![
            "hevc_nvenc",
            "hevc_qsv",
            "hevc_amf",
            "hevc_vaapi",
            "hevc_videotoolbox",
        ],
        StudioCodec::Av1 => vec!["av1_nvenc", "av1_qsv", "av1_amf", "av1_vaapi"],
    }
}

/// Linux VA-API render node for hardware encode. `FULLMOON_VAAPI_DEVICE`
/// overrides discovery (an empty value disables VA-API probing).
fn vaapi_device() -> Option<String> {
    if let Ok(explicit) = std::env::var("FULLMOON_VAAPI_DEVICE") {
        let trimmed = explicit.trim();
        return if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    let mut nodes: Vec<(u32, PathBuf)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/dev/dri") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(index) = name
                .strip_prefix("renderD")
                .and_then(|rest| rest.parse::<u32>().ok())
            else {
                continue;
            };
            nodes.push((index, entry.path()));
        }
    }
    nodes.sort_by_key(|(index, _)| *index);
    // Opening read+write mirrors what FFmpeg needs; an unreadable node (for
    // example root:render without membership) silently falls back to software.
    nodes
        .into_iter()
        .find(|(_, path)| {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
                .is_ok()
        })
        .map(|(_, path)| path.to_string_lossy().into_owned())
}

/// VA-API encoders consume hardware frames. Every timeline filter stays in
/// software and only the final `[vout]` surface is uploaded as NV12.
fn write_vaapi_filter_script(script: &Path, job_dir: &Path) -> std::io::Result<PathBuf> {
    let mut body = std::fs::read_to_string(script)?;
    if !body.ends_with('\n') {
        body.push('\n');
    }
    body.push_str(";[vout]format=nv12,hwupload[vout_vaapi]\n");
    let target = job_dir.join("filter-vaapi.txt");
    std::fs::write(&target, body)?;
    Ok(target)
}

async fn probe_gpu_encoder(
    ffmpeg: &Path,
    encoder: &str,
    cancel: Option<RenderCancel>,
) -> Result<bool> {
    check_cancelled(&cancel)?;
    let mut command = crate::performance::background(ffmpeg);
    if encoder.ends_with("_vaapi") {
        let Some(device) = vaapi_device() else {
            return Ok(false);
        };
        command.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-vaapi_device",
            &device,
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=128x72:r=30:d=0.12",
            "-vf",
            "format=nv12,hwupload",
            "-frames:v",
            "2",
            "-an",
            "-c:v",
            encoder,
            "-b:v",
            "600k",
        ]);
    } else {
        command.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=128x72:r=30:d=0.12",
            "-frames:v",
            "2",
            "-an",
        ]);
        match encoder {
            "h264_nvenc" | "hevc_nvenc" | "av1_nvenc" => {
                command.args(["-c:v", encoder, "-preset", "p4"]);
            }
            "h264_qsv" | "hevc_qsv" | "av1_qsv" => {
                command.args(["-c:v", encoder, "-preset", "medium"]);
            }
            "h264_amf" | "hevc_amf" | "av1_amf" => {
                command.args(["-c:v", encoder, "-quality", "speed"]);
            }
            "h264_videotoolbox" | "hevc_videotoolbox" => {
                command.args(["-c:v", encoder, "-allow_sw", "0"]);
            }
            _ => return Ok(false),
        }
    }
    command
        .args(["-f", "null", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let pending = tokio::time::timeout(Duration::from_secs(5), command.status());
    tokio::pin!(pending);
    let status = tokio::select! {
        result = &mut pending => result,
        _ = wait_for_cancel(cancel) => return Err(Error::Cancelled),
    };
    Ok(matches!(status, Ok(Ok(status)) if status.success()))
}

/// Audio bitrate reserved for capped exports (matches `ffmpeg_pass_args`).
const CAPPED_AUDIO_KBPS: f64 = 128.0;

fn delivery_audio_bitrate(capped: bool) -> &'static str {
    if capped { "128k" } else { "160k" }
}

/// Video bitrate budget (kbps) for a byte cap after the 6% container margin and
/// the audio track. `None` means the cap cannot even afford the 80 kbps floor
/// that `codec_args` clamps to, so no encode attempt could ever fit.
fn cap_video_budget_kbps(limit_bytes: u64, duration_sec: f64) -> Option<f64> {
    if limit_bytes == 0 || duration_sec <= 0.0 {
        return None;
    }
    let budget = (limit_bytes as f64 * 0.94 * 8.0) / (duration_sec * 1000.0) - CAPPED_AUDIO_KBPS;
    if budget < 80.0 {
        None
    } else {
        Some(budget)
    }
}

/// Shrink a target bitrate by the measured byte overshoot (0.88 safety factor)
/// so the next attempt lands under the cap.
fn shrink_rate_for_cap(rate_kbps: u32, limit_bytes: u64, bytes: u64) -> u32 {
    ((rate_kbps as f64) * 0.88 * (limit_bytes as f64 / bytes as f64))
        .floor()
        .clamp(64.0, 80_000.0) as u32
}

fn codec_args(
    encoder: &str,
    codec: StudioCodec,
    rate_kbps: u32,
    capped: bool,
    pass: u8,
    passlog: &Path,
) -> Vec<String> {
    let rate = rate_kbps.max(80);
    let maxrate = format!("{rate}k");
    let bufsize = format!("{}k", rate.saturating_mul(2));
    let mut args: Vec<String> = Vec::new();
    match encoder {
        "libx264" => {
            args.extend(["-c:v".into(), "libx264".into(), "-preset".into(), "medium".into()]);
            if capped || pass > 0 {
                args.extend([
                    "-b:v".into(),
                    maxrate.clone(),
                    "-maxrate".into(),
                    maxrate.clone(),
                    "-bufsize".into(),
                    bufsize,
                ]);
            } else {
                args.extend([
                    "-crf".into(),
                    "20".into(),
                    "-maxrate".into(),
                    maxrate,
                    "-bufsize".into(),
                    bufsize,
                ]);
            }
            args.extend(["-threads".into(), "2".into()]);
            if pass > 0 {
                args.extend([
                    "-pass".into(),
                    pass.to_string(),
                    "-passlogfile".into(),
                    passlog.to_string_lossy().into_owned(),
                ]);
            }
        }
        "libx265" => {
            args.extend([
                "-c:v".into(),
                "libx265".into(),
                "-preset".into(),
                "fast".into(),
                "-tag:v".into(),
                "hvc1".into(),
                "-x265-params".into(),
                "pools=2:frame-threads=1".into(),
                "-threads".into(),
                "2".into(),
            ]);
            if capped {
                args.extend([
                    "-b:v".into(),
                    maxrate.clone(),
                    "-maxrate".into(),
                    maxrate.clone(),
                    "-bufsize".into(),
                    bufsize.clone(),
                ]);
            } else {
                args.extend([
                    "-crf".into(),
                    "24".into(),
                    "-maxrate".into(),
                    maxrate,
                    "-bufsize".into(),
                    bufsize,
                ]);
            }
        }
        "libaom-av1" => {
            args.extend([
                "-c:v".into(),
                "libaom-av1".into(),
                "-cpu-used".into(),
                "7".into(),
                "-row-mt".into(),
                "1".into(),
                "-threads".into(),
                "2".into(),
            ]);
            if capped {
                args.extend([
                    "-b:v".into(),
                    maxrate.clone(),
                    "-maxrate".into(),
                    maxrate.clone(),
                    "-bufsize".into(),
                    bufsize.clone(),
                ]);
            } else {
                // libaom rejects -maxrate with -b:v 0. Constrained-quality mode
                // keeps CRF for normal footage while enforcing the preset rate.
                args.extend([
                    "-crf".into(),
                    "30".into(),
                    "-b:v".into(),
                    maxrate.clone(),
                    "-maxrate".into(),
                    maxrate,
                    "-bufsize".into(),
                    bufsize,
                ]);
            }
        }
        other => {
            let gpu = other.ends_with("_nvenc")
                || other.ends_with("_qsv")
                || other.ends_with("_amf")
                || other.ends_with("_vaapi")
                || other.ends_with("_videotoolbox");
            if !gpu {
                args.extend(["-c:v".into(), codec.software_encoder().into()]);
            } else {
                args.extend(["-c:v".into(), other.into()]);
            }
            args.extend([
                "-b:v".into(),
                maxrate.clone(),
                "-maxrate".into(),
                maxrate,
                "-bufsize".into(),
                bufsize,
            ]);
            if other.ends_with("_nvenc") {
                args.extend(["-preset".into(), "p4".into(), "-tune".into(), "hq".into(), "-rc".into(), "vbr".into()]);
            } else if other.ends_with("_qsv") {
                args.extend(["-preset".into(), "medium".into()]);
            } else if other.ends_with("_amf") {
                args.extend(["-quality".into(), "speed".into(), "-rc".into(), "vbr_peak".into()]);
            } else if other.ends_with("_vaapi") {
                args.extend(["-rc_mode".into(), "VBR".into()]);
            } else if other.ends_with("_videotoolbox") {
                args.extend(["-allow_sw".into(), "1".into()]);
            }
            if codec == StudioCodec::Hevc {
                args.extend(["-tag:v".into(), "hvc1".into()]);
            } else if codec == StudioCodec::Av1 {
                args.extend(["-tag:v".into(), "av01".into()]);
            }
            args.extend(["-threads".into(), "2".into()]);
        }
    }
    args
}

struct JobContext<'a> {
    ffmpeg: &'a Path,
    job_dir: &'a Path,
    inputs: &'a [RenderInput],
    script: &'a Path,
    width: u32,
    height: u32,
    fps: u32,
    total: f64,
}

fn ffmpeg_pass_args(
    ctx: &JobContext<'_>,
    filter_script: &Path,
    video_label: &str,
    encoder: &str,
    codec: StudioCodec,
    rate_kbps: u32,
    capped: bool,
    pass: u8,
    passlog: &Path,
    output: Option<&Path>,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-y".into(),
        "-threads".into(),
        "2".into(),
        "-filter_threads".into(),
        "1".into(),
    ];
    if encoder.ends_with("_vaapi") {
        if let Some(device) = vaapi_device() {
            args.extend([OsString::from("-vaapi_device"), OsString::from(device)]);
        }
    }
    args.extend(input_args(ctx.inputs, ctx.fps));
    args.extend([
        "-filter_complex_script".into(),
        filter_script.as_os_str().to_os_string(),
        "-map".into(),
        video_label.into(),
        "-map".into(),
        "[aout]".into(),
    ]);
    args.extend(
        codec_args(encoder, codec, rate_kbps, capped, pass, passlog)
            .into_iter()
            .map(OsString::from),
    );
    if pass == 1 || output.is_none() {
        args.extend(["-an".into(), "-f".into(), "null".into(), "-".into()]);
        return args;
    }
    args.extend([
        "-c:a".into(),
        "aac".into(),
        // Native AAC PNS/TNS can create decoded peaks well above the pre-AAC
        // ceiling on dense noise and high-frequency tones. Keep those coding
        // tools off for the delivery master so the shared limiter's headroom
        // actually carries through to the decoded stream.
        "-aac_pns".into(),
        "0".into(),
        "-aac_tns".into(),
        "0".into(),
        "-b:a".into(),
        delivery_audio_bitrate(capped).into(),
        "-ar".into(),
        "48000".into(),
        "-ac".into(),
        "2".into(),
        "-t".into(),
        format!("{:.4}", ctx.total).into(),
        "-movflags".into(),
        "+faststart".into(),
    ]);
    if !encoder.ends_with("_vaapi") {
        args.extend(["-pix_fmt".into(), "yuv420p".into()]);
    }
    args.extend([
        "-max_muxing_queue_size".into(),
        "2048".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        "-f".into(),
        "mp4".into(),
    ]);
    if let Some(output) = output {
        args.push(output.as_os_str().to_os_string());
    }
    args
}

fn parse_progress_seconds(line: &str) -> Option<f64> {
    if let Some(raw) = line.strip_prefix("out_time_us=") {
        return raw.trim().parse::<f64>().ok().map(|us| us / 1_000_000.0);
    }
    if let Some(raw) = line.strip_prefix("out_time_ms=") {
        // FFmpeg's progress key is historically microseconds despite the name.
        return raw.trim().parse::<f64>().ok().map(|us| us / 1_000_000.0);
    }
    if let Some(raw) = line.strip_prefix("out_time=") {
        let parts: Vec<&str> = raw.trim().split(':').collect();
        if parts.len() == 3 {
            let h = parts[0].parse::<f64>().ok()?;
            let m = parts[1].parse::<f64>().ok()?;
            let s = parts[2].parse::<f64>().ok()?;
            return Some(h * 3600.0 + m * 60.0 + s);
        }
    }
    None
}

fn progress_emit(
    progress: &Arc<dyn Fn(u8) + Send + Sync>,
    last: &Arc<AtomicU8>,
    pct: u8,
) {
    let pct = pct.min(100);
    let previous = last.fetch_max(pct, Ordering::Relaxed);
    if pct > previous {
        progress(pct);
    }
}

async fn run_ffmpeg_pass(
    ctx: &JobContext<'_>,
    args: Vec<OsString>,
    pass: u8,
    total_passes: u8,
    progress: Arc<dyn Fn(u8) + Send + Sync>,
    last_pct: Arc<AtomicU8>,
    cancel: Option<RenderCancel>,
) -> Result<()> {
    check_cancelled(&cancel)?;
    let mut command = crate::performance::background(ctx.ffmpeg);
    command
        .args(args)
        .current_dir(ctx.job_dir)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| Error::Invalid(format!("could not start ffmpeg: {e}")))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let base_pct: u8 = if total_passes == 2 && pass == 1 { 0 } else { 45 };
    let span: f64 = if total_passes == 2 { 45.0 } else { 96.0 };
    let end_pct: u8 = if total_passes == 2 && pass == 1 { 45 } else { 98 };
    let total = ctx.total.max(0.1);
    let task_progress = Arc::clone(&progress);
    let task_last_pct = Arc::clone(&last_pct);
    let progress_task = tokio::spawn(async move {
        let Some(stdout) = stdout else {
            return;
        };
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(seconds) = parse_progress_seconds(&line) {
                let fraction = (seconds / total).clamp(0.0, 1.0);
                let pct = base_pct + (fraction * span).round() as u8;
                progress_emit(&task_progress, &task_last_pct, pct.min(end_pct));
            }
        }
    });
    let stderr_task = tokio::spawn(async move {
        let mut collected = Vec::new();
        let Some(mut stderr) = stderr else {
            return collected;
        };
        let mut buf = [0u8; 4096];
        loop {
            match stderr.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if collected.len() < 64 * 1024 {
                        let take = n.min(64 * 1024 - collected.len());
                        collected.extend_from_slice(&buf[..take]);
                    }
                }
            }
        }
        collected
    });
    let timeout = tokio::time::sleep(Duration::from_secs(45 * 60));
    tokio::pin!(timeout);
    let mut timed_out = false;
    let mut cancelled = false;
    let mut wait_error = None;
    let status = tokio::select! {
        result = child.wait() => match result {
            Ok(status) => Some(status),
            Err(error) => {
                wait_error = Some(Error::Invalid(format!("could not wait for ffmpeg: {error}")));
                None
            }
        },
        _ = &mut timeout => {
            timed_out = true;
            None
        }
        _ = wait_for_cancel(cancel.clone()) => {
            cancelled = true;
            None
        }
    };
    if timed_out || cancelled || wait_error.is_some() {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    let _ = progress_task.await;
    let stderr = stderr_task.await.unwrap_or_default();
    if let Some(error) = wait_error {
        return Err(error);
    }
    if cancelled {
        return Err(Error::Cancelled);
    }
    if timed_out {
        return Err(Error::Invalid("ffmpeg render timed out after 45 minutes".into()));
    }
    match status {
        Some(status) if status.success() => {
            progress_emit(&progress, &last_pct, end_pct);
            Ok(())
        }
        Some(status) => Err(Error::Invalid(format!(
            "ffmpeg exited with {:?}: {}",
            status.code(),
            stderr_tail(&stderr)
        ))),
        None => Err(Error::Invalid("ffmpeg render failed before exiting".into())),
    }
}

async fn validate_destination(
    raw: &str,
    resolved: &HashMap<String, ResolvedMedia>,
    root: &Path,
) -> Result<PathBuf> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 4096 {
        return Err(Error::Invalid("export destination is empty".into()));
    }
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(Error::Invalid(
            "export destination must be an absolute path".into(),
        ));
    }
    if !path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("mp4"))
        .unwrap_or(false)
    {
        return Err(Error::Invalid("Studio exports MP4 files".into()));
    }
    let parent = path
        .parent()
        .ok_or_else(|| Error::Invalid("export destination has no parent folder".into()))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| Error::Invalid("export destination has no file name".into()))?;
    let parent = tokio::fs::canonicalize(parent)
        .await
        .map_err(|_| Error::Invalid("export folder does not exist".into()))?;
    if !tokio::fs::metadata(&parent)
        .await
        .map(|m| m.is_dir())
        .unwrap_or(false)
    {
        return Err(Error::Invalid("export destination is not a folder".into()));
    }
    let destination = parent.join(file_name);
    if tokio::fs::metadata(&destination)
        .await
        .map(|m| m.is_dir())
        .unwrap_or(false)
    {
        return Err(Error::Invalid("export destination is a folder".into()));
    }
    let destination_canonical = if destination.exists() {
        tokio::fs::canonicalize(&destination).await.ok()
    } else {
        Some(destination.clone())
    };
    if let Some(dest) = destination_canonical {
        for asset in resolved.values() {
            if let Ok(source) = tokio::fs::canonicalize(&asset.path).await {
                if source == dest {
                    return Err(Error::Invalid(
                        "an export cannot overwrite an imported source file".into(),
                    ));
                }
            }
        }
    }
    // Also refuse a destination inside the Studio render scratch tree.
    if parent.starts_with(renders_dir(root)) {
        return Err(Error::Invalid(
            "choose a destination outside the internal render cache".into(),
        ));
    }
    Ok(destination)
}

/// Resolve every asset referenced by a project into the shared render-ready
/// media map. Export and the preview AAC trim probe both use this so they
/// consume identical has_audio flags and normalize peaks.
async fn resolve_project_media(
    root: &Path,
    project: &StudioProject,
    settings: &crate::model::ClipSettings,
) -> Result<HashMap<String, ResolvedMedia>> {
    let mut needed = HashSet::new();
    for track in &project.tracks {
        for clip in &track.clips {
            if let Some(asset_id) = clip.asset_id.as_deref() {
                needed.insert(asset_id.to_string());
            }
        }
    }
    let mut resolved: HashMap<String, ResolvedMedia> = HashMap::new();
    for asset_id in needed {
        let Some(asset) = project.assets.iter().find(|a| a.id == asset_id) else {
            return Err(Error::Invalid(format!(
                "project references missing media asset {asset_id}"
            )));
        };
        let path = resolve_asset_in(root, asset).await.map_err(|_| {
            Error::Invalid(format!(
                "media file for '{}' is missing or was not imported through Studio",
                asset.name
            ))
        })?;
        let probe = probe_media(settings, &path, asset.kind).await?;
        let normalize_needed = project.tracks.iter().any(|track| {
            track
                .clips
                .iter()
                .any(|clip| clip.normalize && clip.asset_id.as_deref() == Some(asset_id.as_str()))
        });
        let peak = if probe.has_audio && normalize_needed {
            let peaks = peaks_for(root, asset).await?;
            peaks
                .peak
                .filter(|value| value.is_finite())
                .unwrap_or_else(|| peak_from_buckets(&peaks.buckets))
        } else {
            0.0
        };
        resolved.insert(
            asset_id,
            ResolvedMedia {
                path,
                kind: probe.kind,
                duration_sec: probe.duration_sec,
                video_duration_sec: probe.video_duration_sec,
                fps: probe.fps,
                has_audio: probe.has_audio,
                peak,
            },
        );
    }
    Ok(resolved)
}

/// Measure the same audio-only AAC true-peak trim the exporter will put after
/// the limiter, so the preview can apply the matching post-limiter gain.
async fn preview_trim_core(
    project: &StudioProject,
    capped: bool,
    root: &Path,
) -> Result<StudioPreviewTrimResult> {
    let make = |audio_trim: f64, has_audio: bool, probed: bool| StudioPreviewTrimResult {
        audio_trim,
        capped,
        has_audio,
        probed,
    };
    let mut project = project.clone();
    normalize_project(&mut project);
    let duration = project_duration(&project);
    if duration < 0.1 || project.tracks.iter().all(|t| t.clips.is_empty()) {
        return Ok(make(1.0, false, false));
    }
    let solo_any = project.tracks.iter().any(|track| track.solo);
    let declared_audio = project.tracks.iter().any(|track| {
        !track.muted
            && (!solo_any || track.solo)
            && track.clips.iter().any(|clip| {
                if clip.volume <= 0.0001
                    || matches!(clip.kind, StudioClipKind::Text | StudioClipKind::Sticker)
                {
                    return false;
                }
                clip.asset_id
                    .as_deref()
                    .and_then(|id| project.assets.iter().find(|a| a.id == id))
                    .map(|asset| asset.has_audio)
                    .unwrap_or(false)
            })
    });
    if !declared_audio {
        return Ok(make(1.0, false, false));
    }
    if duration > AUDIO_PREVIEW_TRIM_MAX_DURATION {
        return Ok(make(1.0, true, false));
    }
    let settings = clips::load_settings().await;
    let resolved = resolve_project_media(root, &project, &settings).await?;
    let has_audio = project.tracks.iter().any(|track| {
        !track.muted
            && (!solo_any || track.solo)
            && track.clips.iter().any(|clip| {
                if clip.volume <= 0.0001
                    || matches!(clip.kind, StudioClipKind::Text | StudioClipKind::Sticker)
                {
                    return false;
                }
                clip.asset_id
                    .as_deref()
                    .and_then(|id| resolved.get(id))
                    .map(|asset| asset.has_audio)
                    .unwrap_or(false)
            })
    });
    if !has_audio {
        return Ok(make(1.0, false, false));
    }
    let ffmpeg = clips::tool_for(&settings, "ffmpeg");
    let job_dir = renders_dir(root).join(format!(
        "preview-trim-{}-{}",
        sanitize_key(&project.id, "project"),
        uuid::Uuid::new_v4()
            .simple()
            .to_string()
            .chars()
            .take(8)
            .collect::<String>()
    ));
    paths::ensure_dir(&job_dir).await?;
    let deadline = std::time::Instant::now()
        + AUDIO_PREVIEW_TRIM_TIMEOUT;
    let probe = tokio::time::timeout(
        AUDIO_PREVIEW_TRIM_TIMEOUT + Duration::from_secs(2),
        compute_aac_audio_trim(
            &ffmpeg,
            &project,
            &resolved,
            &job_dir,
            project.width,
            project.height,
            project.fps,
            duration,
            capped,
            Some(deadline),
            None,
        ),
    )
    .await;
    let _ = tokio::fs::remove_dir_all(&job_dir).await;
    match probe {
        Ok(Ok((trim, measured))) if measured => {
            Ok(make(trim.clamp(AUDIO_AAC_TRIM_MIN, 1.0), true, true))
        }
        // Preview must never fail to play because the optional delivery probe
        // was too slow or ffmpeg hiccuped: keep unity until the next edit.
        Ok(_) | Err(_) => Ok(make(1.0, true, false)),
    }
}

/// Removes the private partial MP4 and the per-job filter/text scratch files
/// unless the render fully finalizes. Successful jobs are kept because the
/// render result exposes `filter_graph_path` for diagnostics.
struct RenderScratchGuard {
    job_dir: PathBuf,
    temp_output: Option<PathBuf>,
    keep: bool,
}

impl RenderScratchGuard {
    fn new(job_dir: PathBuf) -> Self {
        Self {
            job_dir,
            temp_output: None,
            keep: false,
        }
    }

    fn track_output(&mut self, path: &Path) {
        self.temp_output = Some(path.to_path_buf());
    }

    fn disarm(&mut self) {
        self.keep = true;
    }
}

impl Drop for RenderScratchGuard {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        if let Some(path) = self.temp_output.take() {
            let _ = std::fs::remove_file(path);
        }
        let _ = std::fs::remove_dir_all(&self.job_dir);
    }
}

/// Shared with the Studio and replaymod integration tests; production IPC
/// reaches the same code through `render_core_with_cancel`.
pub(crate) async fn render_core<P>(
    req: &StudioRenderRequest,
    root: &Path,
    progress: P,
) -> Result<StudioRenderResult>
where
    P: Fn(u8) + Send + Sync + 'static,
{
    render_core_with_cancel(req, root, progress, None).await
}

async fn render_core_with_cancel<P>(
    req: &StudioRenderRequest,
    root: &Path,
    progress: P,
    cancel: Option<RenderCancel>,
) -> Result<StudioRenderResult>
where
    P: Fn(u8) + Send + Sync + 'static,
{
    let progress: Arc<dyn Fn(u8) + Send + Sync> = Arc::new(progress);
    let last_pct = Arc::new(AtomicU8::new(0));
    progress_emit(&progress, &last_pct, 0);
    check_cancelled(&cancel)?;

    if req.width < 320 || req.height < 320 || req.width > 7680 || req.height > 7680 {
        return Err(Error::Invalid("render dimensions are out of range".into()));
    }
    if req.width % 2 != 0 || req.height % 2 != 0 {
        return Err(Error::Invalid("render dimensions must be even".into()));
    }
    if !(15..=60).contains(&req.fps) {
        return Err(Error::Invalid("render frame rate must be 15–60 fps".into()));
    }
    if let Some(cap) = req.cap_mb {
        if !(1..=5000).contains(&cap) {
            return Err(Error::Invalid("size cap is out of range".into()));
        }
    }
    let mut project = req.project.clone();
    normalize_project(&mut project);
    let duration = project_duration(&project);
    if duration < 0.1 {
        return Err(Error::Invalid(
            "add at least one clip before rendering".into(),
        ));
    }
    if duration > 6.0 * 3600.0 {
        return Err(Error::Invalid("render timeline is longer than six hours".into()));
    }
    let clip_count: usize = project.tracks.iter().map(|t| t.clips.len()).sum();
    if clip_count > 2000 {
        return Err(Error::Invalid(
            "a single render can contain at most 2000 clips".into(),
        ));
    }
    if let Some(cap) = req.cap_mb {
        if cap_video_budget_kbps(u64::from(cap) * 1_000_000, duration).is_none() {
            return Err(Error::Invalid(format!(
                "a {} MB cap cannot fit a {:.0}s timeline (it would need less than the 80 kbps minimum video bitrate); shorten the timeline or raise the cap",
                cap, duration
            )));
        }
    }

    let settings = clips::load_settings().await;
    let ffmpeg = clips::tool_for(&settings, "ffmpeg");
    let resolved = resolve_project_media(root, &project, &settings).await?;

    let destination = match req.destination.as_deref() {
        Some(raw) if !raw.trim().is_empty() => Some(validate_destination(raw, &resolved, root).await?),
        _ => None,
    };
    if destination.is_none() && project.tracks.iter().all(|t| t.clips.is_empty()) {
        return Err(Error::Invalid("nothing to render".into()));
    }

    let job_id = format!(
        "{}-{}",
        sanitize_key(&project.id, "project"),
        uuid::Uuid::new_v4()
            .simple()
            .to_string()
            .chars()
            .take(8)
            .collect::<String>()
    );
    let job_dir = renders_dir(root).join(&job_id);
    paths::ensure_dir(&job_dir).await?;
    let mut scratch = RenderScratchGuard::new(job_dir.clone());
    let script_path = job_dir.join("filter_complex_script.txt");
    check_cancelled(&cancel)?;
    let cap_bytes = req.cap_mb.map(|mb| u64::from(mb) * 1_000_000);
    let capped = cap_bytes.is_some();
    let (audio_trim, _) = compute_aac_audio_trim(
        &ffmpeg,
        &project,
        &resolved,
        &job_dir,
        req.width,
        req.height,
        req.fps,
        duration,
        capped,
        None,
        cancel.clone(),
    )
    .await?;
    check_cancelled(&cancel)?;
    let plan = build_render_plan_with_audio(
        &project,
        &resolved,
        &job_dir,
        req.width,
        req.height,
        req.fps,
        duration,
        false,
        audio_trim,
    )?;
    tokio::fs::write(&script_path, plan.script.as_bytes()).await?;

    let mut rate = if let Some(limit) = cap_bytes {
        let budget = cap_video_budget_kbps(limit, duration).unwrap_or(80.0);
        budget
            .min(req.bitrate_kbps.max(80) as f64)
            .clamp(80.0, 80_000.0)
            .round() as u32
    } else {
        req.bitrate_kbps.clamp(80, 80_000)
    };

    let (_, library_id) = (
        destination.clone(),
        format!("studio-{}", uuid::Uuid::new_v4().simple()),
    );
    let temp_output = if let Some(dest) = &destination {
        dest.parent()
            .unwrap_or_else(|| Path::new("."))
            .join(format!(
                ".fullmoon-render-{}.mp4",
                uuid::Uuid::new_v4().simple()
            ))
    } else {
        paths::ensure_dir(&paths::clips_dir()).await?;
        paths::clips_dir().join(format!(".fullmoon-render-{}.mp4", uuid::Uuid::new_v4().simple()))
    };
    scratch.track_output(&temp_output);
    check_cancelled(&cancel)?;
    let ctx = JobContext {
        ffmpeg: &ffmpeg,
        job_dir: &job_dir,
        inputs: &plan.inputs,
        script: &script_path,
        width: req.width,
        height: req.height,
        fps: req.fps,
        total: duration,
    };

    crate::performance::idle().await;
    let mut chosen_encoder = String::new();
    let mut chosen_gpu = false;
    let mut chosen_passes = 1u8;
    let mut success = false;

    check_cancelled(&cancel)?;
    // GPU-first for every export, including size-capped presets. Every candidate
    // is actually probed before it is selected. A capped hardware encode is
    // single-pass VBR: if it overshoots the byte cap we retry once with the
    // rate shrunk by the measured overshoot, then fall back to the software
    // loop below (capped H.264 still has its 2-pass size-cap guarantee there).
    for encoder in gpu_encoder_candidates(req.codec) {
        if !probe_gpu_encoder(&ffmpeg, encoder, cancel.clone()).await? {
            continue;
        }
        let passlog = job_dir.join("gpu-pass");
        let (filter_script, video_label) = if encoder.ends_with("_vaapi") {
            match write_vaapi_filter_script(ctx.script, ctx.job_dir) {
                Ok(script) => (script, "[vout_vaapi]"),
                Err(_) => continue,
            }
        } else {
            (ctx.script.to_path_buf(), "[vout]")
        };
        let mut gpu_rate = rate;
        for gpu_attempt in 0..2 {
            let args = ffmpeg_pass_args(
                &ctx,
                &filter_script,
                video_label,
                encoder,
                req.codec,
                gpu_rate,
                capped,
                0,
                &passlog,
                Some(&temp_output),
            );
            match run_ffmpeg_pass(
                &ctx,
                args,
                0,
                1,
                progress.clone(),
                last_pct.clone(),
                cancel.clone(),
            )
            .await
            {
                Ok(()) => {
                    let bytes = tokio::fs::metadata(&temp_output)
                        .await
                        .map(|m| m.len())
                        .unwrap_or(0);
                    if bytes > 0 && cap_bytes.map_or(true, |limit| bytes <= limit) {
                        chosen_encoder = encoder.to_string();
                        chosen_gpu = true;
                        chosen_passes = 1;
                        success = true;
                        break;
                    }
                    let _ = tokio::fs::remove_file(&temp_output).await;
                    match cap_bytes {
                        Some(limit) if bytes > limit => {
                            let next = shrink_rate_for_cap(gpu_rate, limit, bytes);
                            if gpu_attempt == 0 && next.max(80) < gpu_rate.max(80) {
                                gpu_rate = next;
                                continue;
                            }
                            break;
                        }
                        _ => break,
                    }
                }
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(_) => {
                    let _ = tokio::fs::remove_file(&temp_output).await;
                    let _ = tokio::fs::remove_file(&passlog).await;
                    // Try the next hardware candidate, then software.
                    break;
                }
            }
        }
        if success {
            break;
        }
    }

    if !success {
        let software = req.codec.software_encoder().to_string();
        let two_pass = capped && req.codec == StudioCodec::H264;
        let mut last_error: Option<Error> = None;
        for attempt in 0..4 {
            check_cancelled(&cancel)?;
            let passlog = job_dir.join(format!("pass-{attempt}"));
            let passes = if two_pass { 2u8 } else { 1u8 };
            let mut attempt_ok = true;
            if two_pass {
                let first = ffmpeg_pass_args(
                    &ctx,
                    ctx.script,
                    "[vout]",
                    &software,
                    req.codec,
                    rate,
                    true,
                    1,
                    &passlog,
                    None,
                );
                if let Err(err) = run_ffmpeg_pass(
                    &ctx,
                    first,
                    1,
                    2,
                    progress.clone(),
                    last_pct.clone(),
                    cancel.clone(),
                )
                .await
                {
                    if matches!(err, Error::Cancelled) {
                        return Err(Error::Cancelled);
                    }
                    last_error = Some(err);
                    attempt_ok = false;
                }
            }
            if attempt_ok {
                let second = ffmpeg_pass_args(
                    &ctx,
                    ctx.script,
                    "[vout]",
                    &software,
                    req.codec,
                    rate,
                    capped,
                    if two_pass { 2 } else { 0 },
                    &passlog,
                    Some(&temp_output),
                );
                if let Err(err) = run_ffmpeg_pass(
                    &ctx,
                    second,
                    if two_pass { 2 } else { 0 },
                    passes,
                    progress.clone(),
                    last_pct.clone(),
                    cancel.clone(),
                )
                .await
                {
                    if matches!(err, Error::Cancelled) {
                        return Err(Error::Cancelled);
                    }
                    last_error = Some(err);
                    attempt_ok = false;
                }
            }
            if !attempt_ok {
                let _ = tokio::fs::remove_file(&temp_output).await;
                break;
            }
            let bytes = tokio::fs::metadata(&temp_output)
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            if bytes == 0 {
                last_error = Some(Error::Invalid("ffmpeg produced an empty file".into()));
                let _ = tokio::fs::remove_file(&temp_output).await;
                break;
            }
            if let Some(limit) = cap_bytes {
                if bytes > limit && attempt < 3 {
                    rate = shrink_rate_for_cap(rate, limit, bytes);
                    let _ = tokio::fs::remove_file(&temp_output).await;
                    continue;
                }
                if bytes > limit {
                    last_error = Some(Error::Invalid(format!(
                        "could not fit the export under {} MB (last attempt {} MB)",
                        limit / 1_000_000,
                        (bytes as f64 / 1_000_000.0).round()
                    )));
                    let _ = tokio::fs::remove_file(&temp_output).await;
                    break;
                }
            }
            chosen_encoder = software.clone();
            chosen_gpu = false;
            chosen_passes = passes;
            success = true;
            break;
        }
        if !success {
            return Err(last_error.unwrap_or_else(|| {
                Error::Invalid("ffmpeg render failed before producing a file".into())
            }));
        }
    }

    check_cancelled(&cancel)?;
    // Finalize atomically into either the chosen destination or the clip library.
    let (clip_result, final_path) = if let Some(destination) = destination {
        replace_file(&temp_output, &destination).await?;
        (None, destination)
    } else {
        let final_path = paths::clips_dir().join(format!("{library_id}.mp4"));
        replace_file(&temp_output, &final_path).await?;
        let events: Vec<Marker> = project
            .markers
            .iter()
            .map(|marker| Marker {
                kind: marker.kind.clone(),
                offset_s: marker.time,
            })
            .collect();
        /* A Studio render is an edit of library media, not a live capture: name
        the game outright so register() never reads the running recorder or a
        PUBG replay for it. */
        let source = clips::ClipSource {
            game: "minecraft".into(),
            ended_utc: None,
            clip_start_utc: None,
            replay: None,
        };
        let clip =
            clips::register(&settings, library_id, final_path.clone(), None, events, Some(source))
                .await?;
        (Some(clip), final_path)
    };
    let size_bytes = tokio::fs::metadata(&final_path).await?.len();
    let actual_duration = match &clip_result {
        Some(clip) => clip.duration_sec.unwrap_or(duration),
        None => probe_media(&settings, &final_path, StudioAssetKind::Video)
            .await
            .map(|probe| probe.duration_sec)
            .unwrap_or(duration),
    };
    progress_emit(&progress, &last_pct, 100);
    scratch.disarm();
    Ok(StudioRenderResult {
        project_id: project.id,
        clip: clip_result,
        output_path: Some(final_path.to_string_lossy().into_owned()),
        size_bytes,
        duration_sec: actual_duration,
        width: req.width,
        height: req.height,
        fps: req.fps,
        codec: req.codec,
        encoder: chosen_encoder,
        gpu: chosen_gpu,
        passes: chosen_passes,
        filter_graph_path: script_path.to_string_lossy().into_owned(),
        audio_trim,
    })
}

#[tauri::command]
pub async fn studio_render(
    req: StudioRenderRequest,
    progress: tauri::ipc::Channel<u8>,
    render_id: Option<String>,
) -> Result<StudioRenderResult> {
    let cancel_id = render_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    if cancel_id.as_ref().is_some_and(|id| id.len() > 128) {
        return Err(Error::Invalid("render id is invalid".into()));
    }
    let cancel = cancel_id.as_deref().map(register_render_cancel);
    let result = render_core_with_cancel(
        &req,
        &paths::root(),
        move |pct| {
            let _ = progress.send(pct);
        },
        cancel,
    )
    .await;
    if let Some(id) = cancel_id.as_deref() {
        finish_render_cancel(id);
    }
    result
}

#[tauri::command]
pub async fn studio_render_cancel(render_id: String) -> Result<()> {
    let id = render_id.trim();
    if id.is_empty() || id.len() > 128 {
        return Err(Error::Invalid("render id is invalid".into()));
    }
    request_render_cancel(id);
    Ok(())
}

#[tauri::command]
pub async fn studio_preview_trim(req: StudioPreviewTrimRequest) -> Result<StudioPreviewTrimResult> {
    preview_trim_core(&req.project, req.capped, &paths::root()).await
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::Instant;

    fn scratch_dir(name: &str) -> PathBuf {
        // Prefer an explicit scratch location so evidence/test runs never need
        // to write outside the lane build directory.
        let base = std::env::var_os("FULLMOON_STUDIO_SCRATCH")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("CARGO_TARGET_DIR")
                    .map(|target| PathBuf::from(target).join("studio-test-tmp"))
            })
            .unwrap_or_else(std::env::temp_dir);
        let dir = base.join(format!(
            "fullmoon-studio-{}-{}",
            name,
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn evidence_dir() -> PathBuf {
        let dir = std::env::var_os("FULLMOON_STUDIO_EVIDENCE")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("CARGO_TARGET_DIR")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"))
                    .join("studio-evidence")
            });
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn video_clip(id: &str, asset_id: Option<&str>, start: f64, duration: f64) -> StudioClip {
        StudioClip {
            id: id.into(),
            kind: StudioClipKind::Media,
            asset_id: asset_id.map(str::to_string),
            name: id.into(),
            start,
            duration,
            source_start: 0.0,
            source_span: duration,
            ..StudioClip::default()
        }
    }

    fn audio_clip(id: &str, asset_id: &str, start: f64, duration: f64) -> StudioClip {
        StudioClip {
            id: id.into(),
            kind: StudioClipKind::Audio,
            asset_id: Some(asset_id.into()),
            name: id.into(),
            start,
            duration,
            source_start: 0.0,
            source_span: duration,
            volume: 0.8,
            ..StudioClip::default()
        }
    }

    fn image_clip(id: &str, asset_id: &str, start: f64, duration: f64) -> StudioClip {
        StudioClip {
            id: id.into(),
            kind: StudioClipKind::Image,
            asset_id: Some(asset_id.into()),
            name: id.into(),
            start,
            duration,
            source_span: 0.0,
            volume: 0.0,
            ..StudioClip::default()
        }
    }

    fn text_clip(id: &str, start: f64, duration: f64) -> StudioClip {
        StudioClip {
            id: id.into(),
            kind: StudioClipKind::Text,
            name: "Caption".into(),
            start,
            duration,
            volume: 0.0,
            text: Some(StudioText {
                content: "Fullmoon Studio 자막\nSecond line".into(),
                font_size: 48.0,
                color: "#FFFFFF".into(),
                background: "#0B101FE0".into(),
                bold: true,
                align: "center".into(),
            }),
            ..StudioClip::default()
        }
    }

    fn sticker_clip(id: &str, start: f64, duration: f64) -> StudioClip {
        StudioClip {
            id: id.into(),
            kind: StudioClipKind::Sticker,
            name: "Sticker".into(),
            start,
            duration,
            volume: 0.0,
            sticker: Some(StudioSticker {
                glyph: "★".into(),
                size: 120.0,
                color: "#F5D06E".into(),
                background: "#0B101F99".into(),
            }),
            ..StudioClip::default()
        }
    }

    fn keyframe(
        id: &str,
        at: f64,
        pos_x: f64,
        pos_y: f64,
        scale: f64,
        rotation: f64,
        opacity: f64,
        easing: StudioEasing,
    ) -> StudioKeyframe {
        StudioKeyframe {
            id: id.into(),
            at,
            pos_x,
            pos_y,
            scale,
            rotation,
            opacity,
            easing,
        }
    }

    fn base_project(id: &str, width: u32, height: u32, fps: u32) -> StudioProject {
        StudioProject {
            id: id.into(),
            name: "Studio test project".into(),
            width,
            height,
            fps,
            aspect: if height > width { "9:16".into() } else { "16:9".into() },
            ..StudioProject::default()
        }
    }

    #[tokio::test]
    async fn project_recovery_list_delete_roundtrip() {
        let root = scratch_dir("projects");
        let mut project = base_project("proj_roundtrip", 1920, 1080, 60);
        project.name = "  My project  ".into();
        let mut track = StudioTrack {
            id: "track1".into(),
            kind: StudioTrackKind::Video,
            name: "Video 1".into(),
            ..StudioTrack::default()
        };
        let mut clip = video_clip("clip1", Some("asset-a"), 0.0, 4.0);
        clip.scale = 99.0;
        clip.opacity = -2.0;
        track.clips.push(clip);
        project.tracks.push(track);
        project.markers.push(StudioMarker {
            id: "m1".into(),
            time: 2.0,
            label: "Beat".into(),
            kind: "beat".into(),
        });

        let summary = save_project_in(&root, project).await.unwrap();
        assert_eq!(summary.id, "proj_roundtrip");
        let listed = list_projects_in(&root).await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].track_count, 1);
        assert_eq!(listed[0].clip_count, 1);

        let loaded = load_project_in(&root, "proj_roundtrip").await.unwrap();
        assert_eq!(loaded.name, "My project");
        assert_eq!(loaded.tracks[0].clips[0].scale, 8.0);
        assert_eq!(loaded.tracks[0].clips[0].opacity, 0.0);
        assert!(loaded.created_at.ends_with('Z'));

        save_recovery_in(&root, loaded.clone()).await.unwrap();
        let recovered = load_recovery_in(&root).await.unwrap();
        assert_eq!(recovered.id, "proj_roundtrip");
        assert_eq!(recovered.tracks[0].clips.len(), 1);
        tokio::fs::remove_file(recovery_file(&root)).await.unwrap();
        assert!(load_recovery_in(&root).await.is_none());

        delete_project_in(&root, "proj_roundtrip").await.unwrap();
        assert!(load_project_in(&root, "proj_roundtrip").await.is_err());
        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    #[test]
    fn future_version_projects_are_rejected_before_save() {
        let mut project = base_project("future_save", 1920, 1080, 60);
        project.version = PROJECT_FILE_VERSION + 1;
        assert!(ensure_supported_project_version(&project).is_err());
        project.version = 0;
        assert!(ensure_supported_project_version(&project).is_ok());
        project.version = PROJECT_FILE_VERSION;
        assert!(ensure_supported_project_version(&project).is_ok());
    }

    #[test]
    fn project_list_orders_by_parsed_timestamp_not_raw_text() {
        // Rfc3339 formatting drops trailing fractional zeroes: a raw string
        // compare ranks "...00.5Z" above "...00.55Z" because 'Z' > '5'.
        assert!(
            timestamp_millis("2026-12-29T09:00:00.55Z") > timestamp_millis("2026-12-29T09:00:00.5Z")
        );
        assert!(
            timestamp_millis("2026-12-29T09:00:01Z") > timestamp_millis("2026-12-29T09:00:00.999Z")
        );
        assert_eq!(timestamp_millis("not-a-timestamp"), 0);
    }

    #[test]
    fn fmproj_codec_rejects_corrupt_partial_future_and_tampered_files() {
        let mut project = base_project("codec_roundtrip", 1920, 1080, 60);
        normalize_project(&mut project);

        let encoded = encode_project_file(&project).unwrap();
        let envelope: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(envelope["format"], PROJECT_FILE_FORMAT);
        assert_eq!(envelope["version"], PROJECT_FILE_VERSION);
        assert!(is_valid_project_checksum(
            envelope["checksum"].as_str().unwrap_or_default()
        ));

        let decoded = decode_project_file(&encoded).unwrap();
        assert_eq!(decoded.id, "codec_roundtrip");
        assert_eq!(decoded.version, PROJECT_FILE_VERSION);
        let reencoded = encode_project_file(&decoded).unwrap();
        assert_eq!(decode_project_file(&reencoded).unwrap().id, "codec_roundtrip");

        assert!(matches!(decode_project_file(b""), Err(ProjectFileError::Empty)));
        assert!(matches!(
            decode_project_file(b"{\"format\":\"fullmoon-studio-project\",\"version\":1"),
            Err(ProjectFileError::MalformedJson)
        ));

        let partial = serde_json::json!({
            "format": PROJECT_FILE_FORMAT,
            "version": PROJECT_FILE_VERSION,
            "project": { "id": "p1" },
        });
        assert!(matches!(
            decode_project_file(&serde_json::to_vec(&partial).unwrap()),
            Err(ProjectFileError::Partial(_))
        ));

        let future = serde_json::json!({
            "format": PROJECT_FILE_FORMAT,
            "version": PROJECT_FILE_VERSION + 1,
            "project": { "id": "p1", "tracks": [] },
        });
        assert!(matches!(
            decode_project_file(&serde_json::to_vec(&future).unwrap()),
            Err(ProjectFileError::FutureVersion(_))
        ));

        let mut tampered = envelope.clone();
        tampered["project"]["name"] = serde_json::json!("Tampered");
        assert!(matches!(
            decode_project_file(&serde_json::to_vec(&tampered).unwrap()),
            Err(ProjectFileError::ChecksumMismatch)
        ));

        let mut legacy = serde_json::to_value(&project).unwrap();
        legacy["version"] = serde_json::json!(0);
        let migrated = decode_project_file(&serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert_eq!(migrated.version, PROJECT_FILE_VERSION);
    }

    #[tokio::test]
    async fn legacy_json_projects_and_recovery_still_load() {
        let root = scratch_dir("legacy_projects");
        let mut project = base_project("legacy_proj", 1920, 1080, 60);
        normalize_project(&mut project);
        let bytes = serde_json::to_vec_pretty(&project).unwrap();
        atomic_write(&legacy_project_file_path(&root, "legacy_proj"), &bytes)
            .await
            .unwrap();

        let listed = list_projects_in(&root).await;
        assert_eq!(listed.len(), 1);
        let loaded = load_project_in(&root, "legacy_proj").await.unwrap();
        assert_eq!(loaded.id, "legacy_proj");
        assert_eq!(loaded.version, PROJECT_FILE_VERSION);
        assert!(!project_file_path(&root, "legacy_proj").exists());

        // A corrupt `.fmproj` must fail loudly and never let the stale legacy
        // `.json` twin resurface through list or load.
        atomic_write(&project_file_path(&root, "legacy_proj"), b"{broken")
            .await
            .unwrap();
        assert!(load_project_in(&root, "legacy_proj").await.is_err());
        assert!(list_projects_in(&root).await.is_empty());

        atomic_write(&legacy_recovery_file(&root), &bytes)
            .await
            .unwrap();
        assert_eq!(load_recovery_in(&root).await.unwrap().id, "legacy_proj");
        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    #[test]
    fn audio_only_video_container_classifies_as_audio() {
        assert_eq!(
            effective_asset_kind(StudioAssetKind::Video, false, true),
            StudioAssetKind::Audio
        );
        assert_eq!(
            effective_asset_kind(StudioAssetKind::Video, true, true),
            StudioAssetKind::Video
        );
        assert_eq!(
            effective_asset_kind(StudioAssetKind::Video, true, false),
            StudioAssetKind::Video
        );
        assert_eq!(
            effective_asset_kind(StudioAssetKind::Video, false, false),
            StudioAssetKind::Video
        );
        assert_eq!(
            effective_asset_kind(StudioAssetKind::Audio, false, true),
            StudioAssetKind::Audio
        );
        // Symmetric reclassification: a video-only recording stored with an
        // audio extension/kind is a silent video, never an audio asset.
        assert_eq!(
            effective_asset_kind(StudioAssetKind::Audio, true, false),
            StudioAssetKind::Video
        );
        assert_eq!(
            effective_asset_kind(StudioAssetKind::Audio, true, true),
            StudioAssetKind::Audio
        );
        assert_eq!(
            effective_asset_kind(StudioAssetKind::Image, false, false),
            StudioAssetKind::Image
        );
    }

    #[test]
    fn extension_allowlist_and_project_normalization() {
        assert_eq!(extension_kind(Path::new("A.MP4")).unwrap().1, StudioAssetKind::Video);
        assert_eq!(extension_kind(Path::new("still.WEBP")).unwrap().1, StudioAssetKind::Image);
        assert_eq!(extension_kind(Path::new("song.ogg")).unwrap().1, StudioAssetKind::Audio);
        assert!(extension_kind(Path::new("payload.exe")).is_none());
        assert!(extension_kind(Path::new("no-extension")).is_none());

        let mut project = base_project("normalize_me", 1919, 1081, 120);
        project.name = "   ".into();
        let mut track = StudioTrack {
            id: "t1".into(),
            kind: StudioTrackKind::Video,
            name: "  ".into(),
            ..StudioTrack::default()
        };
        let mut later = video_clip("later", Some("a"), 3.0, 2.0);
        later.crossfade = 99.0;
        let mut earlier = video_clip("earlier", Some("a"), 0.0, 4.0);
        earlier.keyframes = vec![
            keyframe("k2", 1.0, 2.0, 2.0, 0.01, 400.0, 2.0, StudioEasing::Linear),
            keyframe("k1", 0.0, 0.0, 0.0, 1.0, 0.0, 0.5, StudioEasing::EaseInOut),
        ];
        track.clips = vec![later, earlier];
        project.tracks.push(track);
        normalize_project(&mut project);
        assert_eq!(project.width, 1920);
        assert_eq!(project.height, 1082);
        assert_eq!(project.fps, 60);
        assert_eq!(project.tracks[0].name, "Video");
        assert_eq!(project.tracks[0].clips[0].id, "earlier");
        assert_eq!(project.tracks[0].clips[0].crossfade, 1.0);
        assert_eq!(project.tracks[0].clips[0].keyframes[0].id, "k1");
        assert_eq!(project.tracks[0].clips[0].keyframes[1].scale, 0.02);
        assert_eq!(project.tracks[0].clips[0].keyframes[1].rotation, 360.0);
        assert_eq!(project.tracks[0].clips[0].keyframes[1].opacity, 1.0);
    }

    #[test]
    fn keyframe_interpolation_matches_linear_and_eased_curves() {
        let linear = vec![
            keyframe("a", 0.0, 0.0, 0.0, 1.0, 0.0, 0.2, StudioEasing::Linear),
            keyframe("b", 2.0, 1.0, -1.0, 2.0, 90.0, 1.0, StudioEasing::Linear),
        ];
        let eased = vec![
            keyframe("a", 0.0, 0.0, 0.0, 1.0, 0.0, 0.2, StudioEasing::EaseInOut),
            keyframe("b", 2.0, 1.0, -1.0, 2.0, 90.0, 1.0, StudioEasing::Linear),
        ];
        let field = |k: &StudioKeyframe| k.scale;
        assert!((keyframe_value_at(&linear, field, 1.0, 1.0) - 1.5).abs() < 1e-6);
        assert!((keyframe_value_at(&eased, field, 1.0, 1.0) - 1.5).abs() < 1e-6);
        assert!((keyframe_value_at(&linear, field, 1.0, 0.5) - 1.25).abs() < 1e-6);
        assert!((keyframe_value_at(&eased, field, 1.0, 0.5) - 1.15625).abs() < 1e-6);
        assert!((keyframe_value_at(&eased, |k| k.opacity, 1.0, 0.5) - 0.325).abs() < 1e-6);
        assert_eq!(keyframe_value_at(&eased, |k| k.rotation, 0.0, 2.0), 90.0);

        let expr = keyframe_value_expr_with_var(&eased, field, 1.0, 0.0, "in_time");
        assert!(expr.contains("in_time"));
        assert!(expr.contains("3-2*"));
        let global = keyframe_value_expr(&eased, field, 1.0, 5.0);
        assert!(global.contains("t-5.0000"));
        assert!(clip_scale_varies(&StudioClip {
            keyframes: linear.clone(),
            ..StudioClip::default()
        }));
        assert!(!clip_scale_varies(&StudioClip::default()));
        let (radians, rotating) = keyframe_rotation_radians(&eased, 0.0, 0.0);
        assert!(rotating);
        assert!(radians.contains("in_time") == false && radians.contains("lt(t,"));
    }

    #[test]
    fn editor_limit_keyframes_emit_one_search_branch_per_keyframe() {
        let keyframes: Vec<StudioKeyframe> = (0..256)
            .map(|index| {
                keyframe(
                    &format!("limit-{index:03}"),
                    index as f64 / 30.0,
                    if index % 2 == 0 { -1.0 } else { 1.0 },
                    0.0,
                    1.0,
                    0.0,
                    if index % 3 == 0 { 0.5 } else { 1.0 },
                    if index % 2 == 0 {
                        StudioEasing::Linear
                    } else {
                        StudioEasing::EaseInOut
                    },
                )
            })
            .collect();
        let expr = keyframe_value_expr_with_var(
            &keyframes,
            |keyframe| keyframe.pos_x,
            0.0,
            0.0,
            "t",
        );
        // 254 interval splits plus the two clamp guards cover all 256 samples.
        // The old 48-sample thinning produced only 50 branches here.
        assert_eq!(expr.matches("if(lt(").count(), keyframes.len());
        assert!(expr.len() < 40_000, "dense expression grew to {} bytes", expr.len());
        assert!(expr.contains("((t-0.0000)/0.0333)"), "first dense interval missing");
        assert!(expr.contains("((t-8.4667)/0.0333)"), "final dense interval missing");
    }

    #[test]
    fn opacity_keyframes_apply_to_their_sampled_frame_not_the_next_one() {
        let job = scratch_dir("opacity-frame-sync");
        let mut project = base_project("opacity_frame_sync", 640, 360, 30);
        let keyframes = vec![
            keyframe("k0", 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, StudioEasing::Linear),
            keyframe("k1", 0.5, 0.0, 0.0, 1.0, 0.0, 1.0, StudioEasing::Linear),
        ];
        let mut clip = video_clip("fade", Some("vid"), 0.0, 0.5);
        clip.keyframes = keyframes.clone();
        project.tracks.push(StudioTrack {
            id: "video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        });
        let mut resolved = HashMap::new();
        resolved.insert(
            "vid".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/opacity-frame-sync.mp4"),
                kind: StudioAssetKind::Video,
                fps: 30.0,
                duration_sec: 0.5,
                video_duration_sec: 0.5,
                has_audio: false,
                peak: 0.0,
            },
        );
        let plan = build_render_plan(&project, &resolved, &job, 640, 360, 30, 0.5).unwrap();
        assert!(
            plan.script.contains("sendcmd=f=opacity-1.cmd"),
            "opacity sendcmd missing: {}",
            plan.script
        );
        assert!(
            plan.script
                .contains("colorchannelmixer@opacity1=aa=0.0000"),
            "frame-0 opacity must stay at the first keyframe until frame 1: {}",
            plan.script
        );

        let commands = std::fs::read_to_string(job.join("opacity-1.cmd")).unwrap();
        let lines: Vec<&str> = commands
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        assert_eq!(
            lines.len(),
            15,
            "one command per post-initial frame expected: {commands}"
        );
        for (index, line) in lines.iter().enumerate() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(parts.len(), 4, "unexpected sendcmd line: {line}");
            assert_eq!(parts[1], "colorchannelmixer@opacity1");
            assert_eq!(parts[2], "aa");
            let time = parts[0].parse::<f64>().unwrap();
            let value = parts[3].trim_end_matches(';').parse::<f64>().unwrap();
            let frame = index + 1;
            // FFmpeg applies every sendcmd entry whose timestamp is <= the
            // current frame PTS. Schedule the target frame's value halfway
            // before it so it lands on frame N rather than frame N-1.
            let expected_time = (frame as f64 - 0.5) / 30.0;
            assert!(
                (time - expected_time).abs() < 1e-5,
                "frame {frame} command scheduled at {time:.6}s, expected {expected_time:.6}s"
            );
            let expected_value = keyframe_value_at(
                &keyframes,
                |keyframe| keyframe.opacity,
                1.0,
                frame as f64 / 30.0,
            )
            .clamp(0.0, 1.0);
            assert!(
                (value - expected_value).abs() < 1e-6,
                "frame {frame} opacity {value:.6}, expected {expected_value:.6}"
            );
        }
        let _ = std::fs::remove_dir_all(&job);
    }

    #[test]
    fn duplicate_keyframe_times_do_not_collapse_following_render_segments() {
        let duplicate = vec![
            keyframe("k0", 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, StudioEasing::Linear),
            keyframe("k1", 1.0, 0.0, 0.0, 2.0, 0.0, 1.0, StudioEasing::Linear),
            keyframe("k2", 1.0, 0.0, 0.0, 2.0, 0.0, 1.0, StudioEasing::Linear),
            keyframe("k3", 2.0, 0.0, 0.0, 4.0, 0.0, 1.0, StudioEasing::Linear),
        ];
        let canonical = vec![duplicate[0].clone(), duplicate[2].clone(), duplicate[3].clone()];
        let field = |k: &StudioKeyframe| k.scale;
        let duplicate_expr = keyframe_value_expr_with_var(&duplicate, field, 1.0, 0.0, "t");
        let canonical_expr = keyframe_value_expr_with_var(&canonical, field, 1.0, 0.0, "t");
        assert_eq!(
            duplicate_expr, canonical_expr,
            "duplicate timestamps must not erase the segment to the next keyframe"
        );
        assert!(duplicate_expr.contains("4.000000"));

        let mut project = base_project("dup_keyframes", 1280, 720, 30);
        let mut clip = video_clip("dup", Some("asset"), 0.0, 2.0);
        clip.keyframes = duplicate;
        let mut track = StudioTrack {
            id: "track".into(),
            kind: StudioTrackKind::Video,
            ..StudioTrack::default()
        };
        track.clips = vec![clip];
        project.tracks.push(track);
        normalize_project(&mut project);
        let normalized = &project.tracks[0].clips[0].keyframes;
        assert_eq!(normalized.len(), 3, "normalization must remove duplicate timestamps");
        assert_eq!(
            normalized.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(),
            vec!["k0", "k2", "k3"],
            "the later keyframe at a duplicated timestamp wins"
        );
    }

    #[test]
    fn normalize_project_applies_keyframe_cap_after_sort_clamp_and_dedupe() {
        // 258 raw keyframes: an out-of-range tail is placed first to prove the
        // old pre-sort truncate kept it; 255 in-range keyframes and a pair of
        // duplicates at the midpoint of a gap survive clamp/sort/dedupe, then
        // the cap must keep the 256 earliest canonical keyframes (the later
        // duplicate wins its timestamp).
        let duplicate_at = (100.5 * 0.6) / 254.0;
        let mut frames = vec![keyframe(
            "over-range-tail",
            99.0,
            0.0,
            0.0,
            1.0,
            0.0,
            0.0,
            StudioEasing::Linear,
        )];
        frames.extend((0..255).map(|index| {
            keyframe(
                &format!("in-{index:03}"),
                (index as f64 * 0.6) / 254.0,
                0.0,
                0.0,
                1.0,
                0.0,
                1.0,
                StudioEasing::Linear,
            )
        }));
        frames.push(keyframe(
            "duplicate-early",
            duplicate_at,
            0.0,
            0.0,
            1.0,
            0.0,
            0.5,
            StudioEasing::Linear,
        ));
        frames.push(keyframe(
            "duplicate-late",
            duplicate_at,
            0.0,
            0.0,
            1.0,
            0.0,
            0.25,
            StudioEasing::Linear,
        ));

        let mut project = base_project("kf_cap", 640, 360, 30);
        let mut clip = image_clip("cap-clip", "asset", 0.0, 1.0);
        clip.keyframes = frames;
        project.tracks.push(StudioTrack {
            id: "track".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        });
        normalize_project(&mut project);
        let normalized = &project.tracks[0].clips[0].keyframes;
        assert_eq!(normalized.len(), MAX_KEYFRAMES_PER_CLIP);
        assert!(!normalized.iter().any(|k| k.id == "over-range-tail"));
        let duplicate = normalized
            .iter()
            .find(|k| (k.at - duplicate_at).abs() < 1e-9)
            .expect("tie timestamp survives dedupe");
        assert_eq!(duplicate.id, "duplicate-late");
        assert_eq!(duplicate.opacity, 0.25);
        assert!(normalized.windows(2).all(|pair| pair[0].at <= pair[1].at));
        assert!(normalized.last().unwrap().at <= 0.6 + 1e-9);
    }

    /// The editor accepts up to 256 keyframes per clip and previews every
    /// segment through `transformAt()`. Export used to thin curves down to 48
    /// samples, which erased dense position spikes on odd keyframes. Exercise
    /// the production FFmpeg path with 96 per-frame position keyframes and
    /// compare the rendered green box centre against the preview value.
    #[tokio::test]
    async fn dense_position_keyframes_keep_every_segment_in_ffmpeg_export() {
        const WIDTH: u32 = 320;
        const HEIGHT: u32 = 320;
        const FPS: u32 = 30;
        const KEYFRAMES: usize = 96;
        const SCALE: f64 = 0.25;

        let root = scratch_dir("dense-keyframe-root");
        let fixtures = scratch_dir("dense-keyframe-fixtures");
        let outputs = scratch_dir("dense-keyframe-outputs");
        std::fs::create_dir_all(&fixtures).unwrap();
        std::fs::create_dir_all(&outputs).unwrap();
        let image = fixtures.join("dense-keyframe-dot.png");
        ensure_solid_png(&image, "0x00FF00", 32, 32);
        let assets = imported_assets(&root, &fixtures, &["dense-keyframe-dot.png"]).await;
        let asset = asset_by_name(&assets, "dense-keyframe-dot.png");

        let mut clip = image_clip("dense-keyframes", &asset.id, 0.0, 3.2);
        clip.scale = SCALE;
        clip.fit = StudioFit::Contain;
        clip.pos_x = 0.0;
        clip.pos_y = 0.0;
        clip.keyframes = (0..KEYFRAMES)
            .map(|index| {
                // Place every keyframe on an exact 30 fps frame boundary. Odd
                // frames jump to +0.85, so a 2:1 thinning pass erases them.
                let pos_x = if index % 2 == 0 { -0.85 } else { 0.85 };
                keyframe(
                    &format!("dense-k{index:02}"),
                    index as f64 / f64::from(FPS),
                    pos_x,
                    0.0,
                    SCALE,
                    0.0,
                    1.0,
                    StudioEasing::Linear,
                )
            })
            .collect();

        let mut project = base_project("dense-keyframes", WIDTH, HEIGHT, FPS);
        project.assets = assets.to_vec();
        project.tracks.push(StudioTrack {
            id: "dense-track".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![clip.clone()],
            ..StudioTrack::default()
        });
        normalize_project(&mut project);

        let destination = outputs.join("dense-position-keyframes.mp4");
        let req = StudioRenderRequest {
            project,
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: WIDTH,
            height: HEIGHT,
            fps: FPS,
            cap_mb: None,
            bitrate_kbps: 3_500,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let result = render_core(&req, &root, |_| {}).await.unwrap();
        let graph = std::fs::read_to_string(&result.filter_graph_path).unwrap();
        let probe = ffprobe_info(&destination);
        let layer_w = round_even(f64::from(WIDTH) * SCALE) as f64;
        let mut checks = Vec::new();
        let mut max_center_delta = 0.0_f64;
        let mut all_boxes_found = true;
        for frame in [31u32, 63u32] {
            let time = f64::from(frame) / f64::from(FPS);
            let preview_pos_x = keyframe_value_at(
                &clip.keyframes,
                |keyframe| keyframe.pos_x,
                clip.pos_x,
                time,
            );
            let expected_center_x = (f64::from(WIDTH) - layer_w) / 2.0
                + preview_pos_x * f64::from(WIDTH) * 0.43
                + layer_w / 2.0;
            let frame_rgb = rgb_frame_from_mp4(&destination, frame, WIDTH, HEIGHT);
            let mut min_x = WIDTH;
            let mut min_y = HEIGHT;
            let mut max_x = 0u32;
            let mut max_y = 0u32;
            let mut green_pixels = 0usize;
            for y in 0..HEIGHT {
                for x in 0..WIDTH {
                    let offset = ((y * WIDTH + x) * 3) as usize;
                    let (r, g, b) = (
                        frame_rgb[offset],
                        frame_rgb[offset + 1],
                        frame_rgb[offset + 2],
                    );
                    if g > 140 && g > r.saturating_add(60) && g > b.saturating_add(60) {
                        green_pixels += 1;
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x);
                        max_y = max_y.max(y);
                    }
                }
            }
            let bbox = (green_pixels > 0).then_some([min_x, min_y, max_x, max_y]);
            let actual_center_x = bbox.map(|box_| (f64::from(box_[0]) + f64::from(box_[2])) / 2.0);
            let delta = actual_center_x
                .map(|actual| (actual - expected_center_x).abs())
                .unwrap_or(f64::INFINITY);
            if actual_center_x.is_none() {
                all_boxes_found = false;
            }
            max_center_delta = max_center_delta.max(delta);
            checks.push(serde_json::json!({
                "frame": frame,
                "time": time,
                "previewPosX": preview_pos_x,
                "expectedCenterX": expected_center_x,
                "actualCenterX": actual_center_x,
                "centerDeltaPx": delta.is_finite().then_some(delta),
                "greenPixels": green_pixels,
                "greenBBox": bbox,
            }));
        }
        let pass = all_boxes_found && max_center_delta <= 5.0;
        let summary = serde_json::json!({
            "purpose": "dense position keyframes stay identical in preview and FFmpeg export",
            "fixture": "320x320 solid green 32x32 image, scale 0.25, 96 keyframes on 30 fps boundaries",
            "keyframeCount": KEYFRAMES,
            "checkedFrames": checks,
            "maxCenterDeltaPx": max_center_delta.is_finite().then_some(max_center_delta),
            "maxCenterDeltaAllowedPx": 5.0,
            "filterGraphChars": graph.len(),
            "filterGraphSha256": sha256_file(Path::new(&result.filter_graph_path)),
            "outputSha256": sha256_file(&destination),
            "sizeBytes": result.size_bytes,
            "pass": pass,
        });

        if let Ok(tag) = std::env::var("FULLMOON_STUDIO_EVIDENCE_TAG") {
            let evidence = evidence_dir().join("dense-keyframes").join(tag);
            std::fs::create_dir_all(&evidence).unwrap();
            std::fs::write(
                evidence.join("summary.json"),
                serde_json::to_vec_pretty(&summary).unwrap(),
            )
            .unwrap();
            let _ = std::fs::copy(&destination, evidence.join("output.mp4"));
            let _ = std::fs::copy(&result.filter_graph_path, evidence.join("filter.txt"));
            let _ = std::fs::copy(&image, evidence.join("fixture.png"));
            let _ = std::fs::write(
                evidence.join("output.ffprobe.json"),
                serde_json::to_vec_pretty(&probe).unwrap(),
            );
            let _ = std::fs::write(
                evidence.join("render-result.json"),
                serde_json::to_vec_pretty(&result).unwrap(),
            );
        }
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&fixtures);
        let _ = std::fs::remove_dir_all(&outputs);
        assert!(
            pass,
            "dense keyframe export drifted from preview:\n{}",
            serde_json::to_string_pretty(&summary).unwrap()
        );
    }

    #[test]
    fn peaks_math_and_cache_names_are_bounded() {
        let mut pcm = Vec::new();
        for sample in [0i16, 16384, -32768, 8192, 0, 8192, 0, 0] {
            pcm.extend_from_slice(&sample.to_le_bytes());
        }
        let peaks = compute_peaks(&pcm, 4);
        assert_eq!(peaks, vec![0.5, 1.0, 0.25, 0.0]);
        let path = peaks_cache_path(Path::new("/tmp/root"), "../../escape/asset id");
        assert!(path.starts_with(peaks_dir(Path::new("/tmp/root"))));
        assert_eq!(path.extension().unwrap(), "peaks");
        assert!(path.to_string_lossy().ends_with(".v2.peaks"));
        assert!(!path.to_string_lossy().contains(".."));
        let frame = frame_cache_path(Path::new("/tmp/root"), "../../x", 320, 1.234);
        assert!(frame.starts_with(frames_dir(Path::new("/tmp/root"))));
        assert_eq!(frame.extension().unwrap(), "jpg");
    }

    #[test]
    fn ffmpeg_args_probe_helpers_and_two_pass_codec_flags() {
        let log = Path::new("/tmp/passlog");
        let first = codec_args("libx264", StudioCodec::H264, 2500, true, 1, log);
        let joined = first.join(" ");
        assert!(joined.contains("-b:v 2500k"));
        assert!(joined.contains("-pass 1"));
        assert!(!joined.contains("-crf"));
        let second = codec_args("libx264", StudioCodec::H264, 2500, true, 2, log);
        assert!(second.join(" ").contains("-pass 2"));
        let uncapped = codec_args("libx264", StudioCodec::H264, 12_000, false, 0, log).join(" ");
        assert!(uncapped.contains("-crf 20"));
        let hevc = codec_args("libx265", StudioCodec::Hevc, 3000, false, 0, log).join(" ");
        assert!(hevc.contains("-c:v libx265") && hevc.contains("-tag:v hvc1"));
        assert!(
            hevc.contains("-maxrate 3000k") && hevc.contains("-bufsize 6000k"),
            "uncapped HEVC must keep the preset bitrate ceiling: {hevc}"
        );
        let av1 = codec_args("libaom-av1", StudioCodec::Av1, 3000, false, 0, log).join(" ");
        assert!(av1.contains("-c:v libaom-av1") && av1.contains("-cpu-used 7"));
        assert!(
            av1.contains("-b:v 3000k")
                && av1.contains("-maxrate 3000k")
                && av1.contains("-bufsize 6000k"),
            "uncapped AV1 must use constrained quality at the preset bitrate ceiling: {av1}"
        );
        assert_eq!(gpu_encoder_candidates(StudioCodec::H264)[0], "h264_nvenc");
        assert!(gpu_encoder_candidates(StudioCodec::H264).contains(&"h264_vaapi"));
        assert!(gpu_encoder_candidates(StudioCodec::Hevc).contains(&"hevc_vaapi"));
        assert!(gpu_encoder_candidates(StudioCodec::Av1).contains(&"av1_vaapi"));
        assert_eq!(gpu_encoder_candidates(StudioCodec::Av1).len(), 4);
        let vaapi = codec_args("h264_vaapi", StudioCodec::H264, 6000, false, 0, log).join(" ");
        assert!(vaapi.contains("-c:v h264_vaapi"));
        assert!(vaapi.contains("-rc_mode VBR") && vaapi.contains("-b:v 6000k"));
        // Capped GPU exports use the same single-pass VBR rate control (never -crf).
        let capped_vaapi = codec_args("h264_vaapi", StudioCodec::H264, 4885, true, 0, log).join(" ");
        assert!(capped_vaapi.contains("-b:v 4885k") && capped_vaapi.contains("-maxrate 4885k"));
        assert!(capped_vaapi.contains("-bufsize 9770k") && !capped_vaapi.contains("-crf"));
        // Cap feasibility: an 8MB cap supports ~289s of timeline at the 80 kbps floor.
        assert!(cap_video_budget_kbps(8_000_000, 12.0).unwrap() > 4800.0);
        assert!(cap_video_budget_kbps(8_000_000, 280.0).is_some());
        assert!(cap_video_budget_kbps(8_000_000, 300.0).is_none());
        assert!(cap_video_budget_kbps(8_000_000, 0.0).is_none());
        // Overshoot feedback: 8.4MB against an 8MB cap shrinks 4885kbps to ~4094kbps.
        assert_eq!(shrink_rate_for_cap(4885, 8_000_000, 8_400_000), 4094);
        assert_eq!(shrink_rate_for_cap(80, 1_000_000, 2_000_000), 64);
        assert_eq!(shrink_rate_for_cap(100_000, 1_000_000, 1_000_001), 80_000);

        assert_eq!(parse_progress_seconds("out_time_us=1500000"), Some(1.5));
        assert_eq!(parse_progress_seconds("out_time=00:01:02.500000"), Some(62.5));
        assert_eq!(parse_progress_seconds("frame=42"), None);
        assert_eq!(atempo_chain(1.0), "");
        assert_eq!(atempo_chain(0.25), ",atempo=0.5000,atempo=0.5000");
        assert_eq!(atempo_chain(4.0), ",atempo=2.0000,atempo=2.0000");
        assert_eq!(atempo_chain(1.25), ",atempo=1.2500");
        assert!((atempo_prime_sec(1.0) - 0.0).abs() < 1e-12);
        assert!((atempo_prime_sec(0.8) - ATEMPO_HALF_WINDOW_SEC).abs() < 1e-12);
        assert!((atempo_prime_sec(0.25) - ATEMPO_HALF_WINDOW_SEC * 1.5).abs() < 1e-12);
        assert!((atempo_prime_sec(4.0) - ATEMPO_HALF_WINDOW_SEC * 3.0).abs() < 1e-12);
        // 0.37s is frame 12 at 30 fps (0.4s), minus the 0.1 ms PTS guard.
        assert!((align_source_start_to_frame(0.37, 30.0) - 0.3999).abs() < 1e-9);
        assert!((align_source_start_to_frame(1.5, 30.0) - 1.4999).abs() < 1e-9);
        assert_eq!(align_source_start_to_frame(0.0, 30.0), 0.0);

        let inputs = vec![
            RenderInput {
                path: PathBuf::from("/tmp/a.mp4"),
                image: false,
                start_sec: Some(1.5),
                image_duration: 2.0,
            },
            RenderInput {
                path: PathBuf::from("/tmp/a.png"),
                image: true,
                start_sec: None,
                image_duration: 2.0,
            },
        ];
        let args = input_args(&inputs, 60)
            .into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(args[0], "-ss");
        assert_eq!(args[1], "1.500000");
        assert!(args.contains(&"-loop".to_string()));
        assert_eq!(args[args.len() - 1], "/tmp/a.png");
        let demuxer_index = args
            .iter()
            .position(|arg| arg == "-f")
            .expect("image input must pin a literal demuxer");
        assert_eq!(args[demuxer_index + 1], "png_pipe");
        assert!(!args.iter().any(|arg| arg == "-pattern_type"));

        for (name, expected) in [
            ("a.png", "png_pipe"),
            ("a.JPG", "jpeg_pipe"),
            ("a.jpeg", "jpeg_pipe"),
            ("a.webp", "webp_pipe"),
            ("a.bmp", "bmp_pipe"),
            ("a.gif", "gif"),
        ] {
            assert_eq!(image_demuxer(Path::new(name)), Some(expected), "{name}");
        }
        assert_eq!(image_demuxer(Path::new("a.mp4")), None);
        let gif = input_args(
            &[RenderInput {
                path: PathBuf::from("/tmp/한글 '자막' [1].gif"),
                image: true,
                start_sec: None,
                image_duration: 2.0,
            }],
            30,
        )
        .into_iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
        assert!(gif.windows(2).any(|pair| pair[0] == "-f" && pair[1] == "gif"));
        assert!(gif
            .windows(2)
            .any(|pair| pair[0] == "-stream_loop" && pair[1] == "-1"));
        assert!(!gif.iter().any(|arg| arg == "-pattern_type"));
    }

    #[test]
    fn audio_delay_uses_exact_48k_sample_counts() {
        assert_eq!(audio_delay_samples_arg(0.0), None);
        assert_eq!(audio_delay_samples_arg(-0.5), None);
        assert_eq!(audio_delay_samples_arg(0.5005).as_deref(), Some("24024S:all=1"));
        assert_eq!(audio_delay_samples_arg(1.0010).as_deref(), Some("48048S:all=1"));
        assert_eq!(audio_delay_samples_arg(1.5015).as_deref(), Some("72072S:all=1"));
        assert_eq!(audio_delay_samples_arg(2.0).as_deref(), Some("96000S:all=1"));
    }

    #[test]
    fn speed_clip_graph_aligns_video_in_point_and_primes_audio() {
        let job = scratch_dir("speed-align-graph");
        let mut clip = video_clip("speed", Some("vid"), 0.0, 2.0);
        clip.source_start = 4.13;
        clip.source_span = 3.0;
        clip.speed = 1.5;
        let mut project = base_project("speed-align", 640, 360, 30);
        project.tracks.push(StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        });
        normalize_project(&mut project);
        let mut resolved = HashMap::new();
        resolved.insert(
            "vid".to_string(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/speed-align.mp4"),
                kind: StudioAssetKind::Video,
                fps: 30.0,
                duration_sec: 12.0,
                video_duration_sec: 12.0,
                has_audio: true,
                peak: 0.0,
            },
        );
        let plan = build_render_plan(&project, &resolved, &job, 640, 360, 30, 2.0).unwrap();
        let start = plan.inputs[0].start_sec.unwrap();
        // Aligned frame 4.133333 - 0.0001 PTS guard; the atempo lead-in is
        // synthesized silence so no video pre-roll is needed.
        assert!((start - (4.1333333333 - 0.0001)).abs() < 1e-5);
        assert!(
            plan.script
                .contains("trim=start=0:duration=3.0000"),
            "video trim unexpectedly shifted out of the aligned in-point:\n{}",
            plan.script
        );
        assert!(
            plan.script.contains(&format!(
                "atrim=start=0:duration=3.0000,asetpts=PTS-STARTPTS,aresample=48000,adelay={:.4}:all=1,atempo=1.5000",
                ATEMPO_HALF_WINDOW_SEC * 1000.0
            )),
            "audio graph did not prime atempo with silence:\n{}",
            plan.script
        );

        // A clip at source 0 must be primed the same way instead of leaning
        // on source pre-roll that does not exist.
        let mut at_zero = video_clip("zero", Some("vid"), 0.0, 2.5);
        at_zero.source_start = 0.0;
        at_zero.source_span = 2.0;
        at_zero.speed = 0.8;
        let mut zero_project = base_project("speed-align-zero", 640, 360, 30);
        zero_project.tracks.push(StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![at_zero],
            ..StudioTrack::default()
        });
        normalize_project(&mut zero_project);
        let zero_plan =
            build_render_plan(&zero_project, &resolved, &job, 640, 360, 30, 2.5).unwrap();
        assert_eq!(zero_plan.inputs[0].start_sec, Some(0.0));
        assert!(
            zero_plan.script.contains(&format!(
                "atrim=start=0:duration=2.0000,asetpts=PTS-STARTPTS,aresample=48000,adelay={:.4}:all=1,atempo=0.8000",
                ATEMPO_HALF_WINDOW_SEC * 1000.0
            )),
            "zero-start speed clip did not prime atempo latency:\n{}",
            zero_plan.script
        );
    }

    #[test]
    fn vaapi_upload_runs_after_the_software_timeline_graph() {
        let dir = scratch_dir("vaapi-script");
        let base = dir.join("base.txt");
        std::fs::write(&base, "[0:v]scale=1280:720[vout]\n;[0:a]anull[aout]\n").unwrap();
        let uploaded = write_vaapi_filter_script(&base, &dir).unwrap();
        let body = std::fs::read_to_string(&uploaded).unwrap();
        assert!(body.starts_with("[0:v]scale=1280:720[vout]\n;[0:a]anull[aout]\n"));
        assert!(body.ends_with(";[vout]format=nv12,hwupload[vout_vaapi]\n"));
        assert_eq!(uploaded.file_name().unwrap(), "filter-vaapi.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cap_that_cannot_fit_the_timeline_fails_fast() {
        let root = scratch_dir("cap-infeasible");
        let mut project = base_project("cap-infeasible", 1280, 720, 30);
        let mut track = StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            ..StudioTrack::default()
        };
        for index in 0..60 {
            let mut clip = video_clip(&format!("seg-{index}"), None, index as f64 * 5.0, 5.0);
            clip.source_span = 5.0;
            track.clips.push(clip);
        }
        project.tracks.push(track);
        normalize_project(&mut project);
        let req = StudioRenderRequest {
            project,
            preset: "discord-8mb".into(),
            codec: StudioCodec::H264,
            width: 1280,
            height: 720,
            fps: 30,
            cap_mb: Some(8),
            bitrate_kbps: 4_000,
            destination: None,
        };
        let started = Instant::now();
        let error = render_core(&req, &root, |_| {})
            .await
            .expect_err("a 300s timeline cannot fit an 8MB cap");
        let message = error.to_string();
        assert!(message.contains("8 MB") && message.contains("300s"), "unexpected error: {message}");
        assert!(
            started.elapsed().as_secs_f64() < 2.0,
            "infeasible cap must fail before any encode starts"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn destination_validation_rejects_unsafe_exports() {
        let root = scratch_dir("destination");
        let output = scratch_dir("destination-out");
        let source = output.join("source.mp4");
        tokio::fs::write(&source, b"source").await.unwrap();
        let mut resolved = HashMap::new();
        resolved.insert(
            "asset".to_string(),
            ResolvedMedia {
                path: source.clone(),
                kind: StudioAssetKind::Video,
                fps: 30.0,
                duration_sec: 4.0,
                video_duration_sec: 4.0,
                has_audio: true,
                peak: 0.0,
            },
        );
        let valid = output.join("render.mp4");
        assert!(validate_destination("relative.mp4", &resolved, &root).await.is_err());
        assert!(validate_destination(&output.join("render.mov").to_string_lossy(), &resolved, &root).await.is_err());
        assert!(validate_destination(&output.join("missing-dir/render.mp4").to_string_lossy(), &resolved, &root).await.is_err());
        assert!(validate_destination(&source.to_string_lossy(), &resolved, &root).await.is_err());
        let internal = renders_dir(&root).join("nested/render.mp4");
        std::fs::create_dir_all(internal.parent().unwrap()).unwrap();
        assert!(validate_destination(&internal.to_string_lossy(), &resolved, &root).await.is_err());
        assert_eq!(
            validate_destination(&valid.to_string_lossy(), &resolved, &root)
                .await
                .unwrap(),
            valid
        );
        let _ = tokio::fs::remove_dir_all(&root).await;
        let _ = tokio::fs::remove_dir_all(&output).await;
    }

    #[tokio::test]
    async fn unregistered_media_paths_are_not_resolved() {
        let root = scratch_dir("registry");
        let outside = scratch_dir("outside");
        let media = outside.join("private.mp4");
        tokio::fs::write(&media, b"not really video").await.unwrap();
        let forged = StudioAsset {
            id: "asset-forged".into(),
            name: "private.mp4".into(),
            kind: StudioAssetKind::Video,
            path: media.to_string_lossy().into_owned(),
            ..StudioAsset::default()
        };
        assert!(resolve_asset_in(&root, &forged).await.is_err());
        let registered = StudioAsset {
            id: "asset-registered".into(),
            ..forged.clone()
        };
        save_registry(
            &root,
            &[StudioAsset {
                id: "asset-other-id".into(),
                path: media.to_string_lossy().into_owned(),
                ..StudioAsset::default()
            }],
        )
        .await
        .unwrap();
        // A copied project may keep its old id only when the canonical path is
        // byte-for-byte one of the explicitly imported registry files.
        let resolved = resolve_asset_in(&root, &registered).await.unwrap();
        assert_eq!(resolved, tokio::fs::canonicalize(&media).await.unwrap());
        let _ = tokio::fs::remove_dir_all(&root).await;
        let _ = tokio::fs::remove_dir_all(&outside).await;
    }

    /// Regression: one unusable file in a multi-file drop must not discard the
    /// valid media in the same batch.
    #[tokio::test]
    async fn media_import_batch_skips_unusable_files_and_keeps_valid_ones() {
        let root = scratch_dir("import-batch");
        let src = scratch_dir("import-batch-src");
        let cases: Vec<(&str, Vec<&str>)> = vec![
            (
                "valid.png",
                vec!["-f", "lavfi", "-i", "color=c=0x336699:s=64x64", "-frames:v", "1"],
            ),
            (
                "valid.mp4",
                vec![
                    "-f", "lavfi", "-i", "testsrc2=s=64x64:r=30:d=0.4",
                    "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=0.4",
                    "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                    "-c:a", "aac", "-b:a", "64k", "-shortest",
                ],
            ),
            (
                "valid.wav",
                vec![
                    "-f", "lavfi", "-i", "sine=frequency=330:sample_rate=48000:duration=0.4",
                    "-c:a", "pcm_s16le",
                ],
            ),
        ];
        for (name, args) in cases {
            let target = src.join(name);
            let status = std::process::Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-y"])
                .args(args)
                .arg(&target)
                .status()
                .expect("ffmpeg fixture generation failed to start");
            assert!(status.success(), "fixture generation failed for {name}");
        }
        // Supported extensions with empty or corrupt content, plus an
        // unsupported extension, must each be rejected without poisoning the
        // valid files around them.
        std::fs::write(src.join("empty.mp4"), b"").unwrap();
        std::fs::write(src.join("corrupt.mp4"), b"definitely not an mp4").unwrap();
        std::fs::write(src.join("notes.txt"), b"plain text").unwrap();
        let ordered = ["valid.png", "empty.mp4", "valid.mp4", "corrupt.mp4", "notes.txt", "valid.wav"];
        let paths: Vec<String> = ordered
            .iter()
            .map(|name| src.join(name).to_string_lossy().into_owned())
            .collect();

        let result = import_media_in(&root, &paths)
            .await
            .expect("one unusable file must not abort the whole batch");
        let names: Vec<&str> = result.assets.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["valid.png", "valid.mp4", "valid.wav"]);
        assert_eq!(result.assets[0].kind, StudioAssetKind::Image);
        assert_eq!(result.assets[0].width, 64);
        assert_eq!(result.assets[0].height, 64);
        assert_eq!(result.assets[1].kind, StudioAssetKind::Video);
        assert_eq!(result.assets[2].kind, StudioAssetKind::Audio);
        let rejected: Vec<(&str, StudioMediaRejectReason)> = result
            .rejected
            .iter()
            .map(|item| (item.name.as_str(), item.reason))
            .collect();
        assert_eq!(
            rejected,
            vec![
                ("empty.mp4", StudioMediaRejectReason::Empty),
                ("corrupt.mp4", StudioMediaRejectReason::Unreadable),
                ("notes.txt", StudioMediaRejectReason::Unsupported),
            ]
        );
        let registry = load_registry(&root).await;
        let mut registered: Vec<&str> = registry.iter().map(|a| a.name.as_str()).collect();
        registered.sort();
        assert_eq!(registered, vec!["valid.mp4", "valid.png", "valid.wav"]);

        // A batch made only of unusable files reports every rejection and
        // leaves the registry untouched instead of failing with one opaque error.
        let bad_paths = vec![
            src.join("empty.mp4").to_string_lossy().into_owned(),
            src.join("corrupt.mp4").to_string_lossy().into_owned(),
            src.join("notes.txt").to_string_lossy().into_owned(),
            src.join("does-not-exist.mp4").to_string_lossy().into_owned(),
        ];
        let only_bad = import_media_in(&root, &bad_paths).await.unwrap();
        assert!(only_bad.assets.is_empty());
        assert_eq!(
            only_bad.rejected.iter().map(|item| item.reason).collect::<Vec<_>>(),
            vec![
                StudioMediaRejectReason::Empty,
                StudioMediaRejectReason::Unreadable,
                StudioMediaRejectReason::Unsupported,
                StudioMediaRejectReason::Missing,
            ]
        );
        let registry = load_registry(&root).await;
        assert_eq!(registry.len(), 3, "a fully rejected batch must not touch the registry");
        let _ = tokio::fs::remove_dir_all(&root).await;
        let _ = tokio::fs::remove_dir_all(&src).await;
    }

    #[test]
    fn multichannel_peak_filter_matches_preview_contract() {
        // Quad/5.1/7.1 are downmixed to stereo before the shared limiter, so
        // the normalize peak is measured after FFmpeg's stereo downmix.
        for channels in [4u32, 6, 8] {
            assert!(has_ffmpeg_stereo_downmix(channels));
            assert_eq!(
                audio_peak_filter(channels),
                "aformat=sample_fmts=fltp:channel_layouts=stereo,astats=metadata=0:reset=0"
            );
        }
        for channels in [0u32, 1, 2, 3, 5, 7, 9, 16] {
            assert!(!has_ffmpeg_stereo_downmix(channels));
            assert_eq!(
                audio_peak_filter(channels),
                "astats=metadata=0:reset=0",
                "layout {channels} must keep the raw per-channel peak"
            );
        }
    }

    #[test]
    fn normalize_gain_and_limiter_contract_match_preview() {
        assert_eq!(normalize_gain_for_peak(0.0), 1.0);
        assert_eq!(normalize_gain_for_peak(0.0001), 1.0);
        assert!((normalize_gain_for_peak(0.25) - 3.52).abs() < 1e-12);
        assert!((normalize_gain_for_peak(0.88) - 1.0).abs() < 1e-12);
        assert!((normalize_gain_for_peak(0.9) - (0.88 / 0.9)).abs() < 1e-12);
        assert!((normalize_gain_for_peak(1.0) - 0.88).abs() < 1e-12);
        assert_eq!(normalize_gain_for_peak(0.01), 4.0);
        assert_eq!(normalize_gain_for_peak(10.0), 0.25);
        assert_eq!(normalize_gain_for_peak(f64::NAN), 1.0);
        assert!((peak_from_buckets(&[0.2, 0.75, 0.4]) - 0.75).abs() < 1e-12);
        assert_eq!(peak_from_buckets(&[2.0, f64::NAN]), 1.0);

        let exprs = audio_limiter_exprs();
        assert!(exprs.contains("val(0)"));
        assert!(exprs.contains("|if("));
        assert!(exprs.contains("min(1,abs(val(1)))"));
        assert!(exprs.contains("sgn(val(0))"));
        assert!(exprs.contains("0.88"));
        assert!(exprs.contains("0.01"));
        assert_eq!(AUDIO_MIX_CEILING, 0.89);
        assert_eq!(AUDIO_NORMALIZE_TARGET_PEAK, 0.88);
        assert_eq!(AUDIO_LIMITER_OVERSAMPLE_RATE, 192_000);
        assert_eq!(AUDIO_AAC_TRUE_PEAK_TARGET_DB, -0.25);
        assert_eq!(AUDIO_AAC_TRIM_SAFETY, 0.96);
        assert_eq!(AUDIO_AAC_TRIM_MIN, 0.25);
        assert_eq!(AUDIO_AAC_TRIM_ATTEMPTS, 4);
        assert_eq!(AUDIO_AAC_TRIM_MAX_PROBES, 6);
        assert_eq!(delivery_audio_bitrate(false), "160k");
        assert_eq!(delivery_audio_bitrate(true), "128k");
        let parsed = parse_ebur128_true_peak_db(b"True peak:\n  Peak:       +1.1 dBFS\n");
        assert!((parsed - 1.1).abs() < 1e-9);
        assert!(parse_ebur128_true_peak_db(b"no peak summary").is_nan());
    }

    #[test]
    fn aac_trim_search_is_bounded_and_steps_down() {
        assert!(next_aac_trim(0, 1.0, AUDIO_AAC_TRUE_PEAK_TARGET_DB).is_none());
        assert!(next_aac_trim(0, 1.0, -1.0).is_none());
        // Targeted steps shrink the trim toward the target and never below the
        // floor; the search is capped by AUDIO_AAC_TRIM_MAX_PROBES.
        let mut trim = 1.0_f64;
        for attempt in 0..AUDIO_AAC_TRIM_ATTEMPTS - 1 {
            let scale = 10_f64.powf((AUDIO_AAC_TRUE_PEAK_TARGET_DB - 0.6) / 20.0)
                * AUDIO_AAC_TRIM_SAFETY;
            let expected = (trim * scale)
                .clamp(AUDIO_AAC_TRIM_MIN, (trim - 0.005).max(AUDIO_AAC_TRIM_MIN));
            let next = next_aac_trim(attempt, trim, 0.6).expect("targeted step");
            assert!((next - expected).abs() < 1e-12);
            assert!(next < trim && next >= AUDIO_AAC_TRIM_MIN);
            trim = next;
        }
        // A still-hot probe after the targeted attempts halves the trim
        // instead of stopping with a master that exceeds the true-peak target.
        let fallback =
            next_aac_trim(AUDIO_AAC_TRIM_ATTEMPTS - 1, trim, 0.6).expect("fallback step");
        assert!((fallback - (trim * 0.5).max(AUDIO_AAC_TRIM_MIN)).abs() < 1e-12);
        let fallback2 =
            next_aac_trim(AUDIO_AAC_TRIM_ATTEMPTS, fallback, 0.6).expect("second fallback");
        assert!(fallback2 <= fallback && fallback2 >= AUDIO_AAC_TRIM_MIN);
        assert!(
            next_aac_trim(AUDIO_AAC_TRIM_MAX_PROBES - 1, fallback2, 0.6).is_none(),
            "probe budget must be hard-capped"
        );
        assert!(next_aac_trim(0, AUDIO_AAC_TRIM_MIN, 3.0).is_none());
    }

    #[tokio::test]
    async fn preview_trim_contract_reuses_export_probe_and_bounds_work() {
        let root = scratch_dir("preview-trim-contract");
        let empty = base_project("preview-empty", 640, 360, 30);
        let res = preview_trim_core(&empty, false, &root).await.unwrap();
        assert_eq!(res.audio_trim, 1.0);
        assert!(!res.has_audio && !res.probed && !res.capped);

        // A silent visual-only project must not invoke the AAC probe.
        let mut silent = base_project("preview-silent", 640, 360, 30);
        let mut visual = StudioAsset::default();
        visual.id = "vis".into();
        visual.name = "vis.mp4".into();
        visual.path = "/nonexistent.mp4".into();
        visual.has_audio = false;
        silent.assets.push(visual);
        silent.tracks.push(StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![video_clip("v", Some("vis"), 0.0, 4.0)],
            ..StudioTrack::default()
        });
        let res = preview_trim_core(&silent, true, &root).await.unwrap();
        assert_eq!(res.audio_trim, 1.0);
        assert!(res.capped);
        assert!(!res.has_audio && !res.probed);

        // Over the preview ceiling: keep unity without resolving/encoding.
        let mut long = base_project("preview-long", 640, 360, 30);
        let mut audio = StudioAsset::default();
        audio.id = "aud".into();
        audio.name = "aud.wav".into();
        audio.kind = StudioAssetKind::Audio;
        audio.has_audio = true;
        long.assets.push(audio);
        long.tracks.push(StudioTrack {
            id: "t-audio".into(),
            kind: StudioTrackKind::Audio,
            name: "Audio".into(),
            clips: vec![audio_clip("a", "aud", 0.0, AUDIO_PREVIEW_TRIM_MAX_DURATION + 1.0)],
            ..StudioTrack::default()
        });
        let res = preview_trim_core(&long, false, &root).await.unwrap();
        assert_eq!(res.audio_trim, 1.0);
        assert!(res.has_audio);
        assert!(!res.probed);
        assert_eq!(AUDIO_PREVIEW_TRIM_MAX_DURATION, 360.0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bounded_preview_trim_keeps_measured_or_targeted_trim() {
        // A passing probe keeps its measured trim; no pending estimate exists.
        assert_eq!(bounded_preview_trim(0.84, -0.4, None), 0.84);
        // Budget expired after an overshoot: use the targeted next step, not unity.
        let targeted = bounded_preview_trim(1.0, 0.8, Some(0.85));
        assert!((targeted - 0.85).abs() < 1e-9, "targeted trim {targeted}");
        // A later measured trim below the pending estimate wins.
        let measured = bounded_preview_trim(0.8, 0.2, Some(0.85));
        assert!((measured - 0.8).abs() < 1e-9, "measured trim {measured}");
        // The contract floor still applies.
        assert_eq!(bounded_preview_trim(1.0, 5.0, Some(0.01)), AUDIO_AAC_TRIM_MIN);
        // An exhausted sweep with no pending step returns the measured best.
        assert_eq!(bounded_preview_trim(0.72, 1.5, None), 0.72);
    }

    #[test]
    fn audio_duck_windows_use_exact_48khz_sample_indices() {
        // Exact grid: inclusive at the first sample of `start`, exclusive at
        // the first sample of `end` — matching preview `time >= start &&
        // time < end` without FFmpeg's frame-granular `volume` enable gate.
        assert_eq!(audio_duck_sample(0.0), 0);
        assert_eq!(audio_duck_sample(0.25), 12_000);
        assert_eq!(audio_duck_sample(1.0), 48_000);
        assert_eq!(audio_duck_sample(1.0000208333333334), 48_001);
        // A timestamp just below a 48 kHz sample still maps to the first
        // sample at or after it, so sub-sample offsets round up instead of
        // shifting the whole duck window by one sample.
        assert_eq!(audio_duck_sample(0.999999), 48_000);
        assert_eq!(audio_duck_sample(1.999999), 96_000);
        let exprs = audio_duck_exprs(&[(1.0, 2.0), (3.5, 4.25)]);
        assert_eq!(
            exprs,
            "val(0)*if(gte(n,48000)*lt(n,96000)+gte(n,168000)*lt(n,204000),0.2800,1)|val(1)*if(gte(n,48000)*lt(n,96000)+gte(n,168000)*lt(n,204000),0.2800,1)"
        );
    }

    #[test]
    fn audio_mix_contract_matches_preview_gain_model() {
        let job = scratch_dir("audio-contract-job");
        let mut bed = audio_clip("bed", "aud", 0.0, 8.0);
        bed.volume = 0.5;
        bed.ducking = true;
        let mut normal = audio_clip("normal", "aud", 0.5, 1.0);
        normal.volume = 1.0;
        normal.normalize = true;
        let mut voice_a = audio_clip("voice-a", "aud", 2.0, 2.0);
        voice_a.volume = 1.0;
        let mut voice_b = audio_clip("voice-b", "aud", 3.0, 2.0);
        voice_b.volume = 1.0;
        let mut muted = audio_clip("muted", "aud", 6.0, 1.5);
        muted.volume = 0.0001; // preview and Rust both drop clips at/below -80 dB
        let mut music = audio_clip("music", "aud", 0.0, 8.0);
        music.volume = 1.0;
        music.normalize = true;
        music.ducking = true;

        let mut project = base_project("audio-contract", 640, 360, 30);
        project.tracks = vec![StudioTrack {
            id: "t-audio".into(),
            kind: StudioTrackKind::Audio,
            name: "Audio".into(),
            clips: vec![bed, normal, voice_a, voice_b, muted, music],
            ..StudioTrack::default()
        }];
        let mut resolved = HashMap::new();
        resolved.insert(
            "aud".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/aud.wav"),
                kind: StudioAssetKind::Audio,
                fps: 0.0,
                duration_sec: 8.0,
                video_duration_sec: 8.0,
                has_audio: true,
                peak: 0.25,
            },
        );
        let plan = build_render_plan(&project, &resolved, &job, 640, 360, 30, 8.0).unwrap();
        let script = &plan.script;
        // Non-ducking audible clips: normal 0.5..1.5, voice-a 2..4, voice-b 3..5.
        // voice-a/voice-b merge to 2..5, the 0.0001 clip at 6..7.5 is ignored,
        // so both ducking clips (bed, music) share the same sample-window
        // `aeval` expression. 0.5/1.5/2.0/5.0s land exactly on 48 kHz samples.
        let duck = "aeval=exprs='val(0)*if(gte(n,24000)*lt(n,72000)+gte(n,96000)*lt(n,240000),0.2800,1)|val(1)*if(gte(n,24000)*lt(n,72000)+gte(n,96000)*lt(n,240000),0.2800,1)':c=stereo,aformat=sample_fmts=fltp:channel_layouts=stereo";
        assert_eq!(
            script.matches(duck).count(),
            2,
            "ducking clips should share the merged voice windows:\n{script}"
        );
        assert!(
            !script.contains("gte(n,288000)"),
            "a clip at volume 0.0001 must not duck anything:\n{script}"
        );
        assert!(script.contains("volume=0.5000"), "bed base gain stays 0.5:\n{script}");
        assert!(
            script.contains("volume=3.5200"),
            "normalize peaks at 0.25 should apply +10.93 dB (3.52x):\n{script}"
        );
        assert!(
            script.contains("aresample=192000,aeval=exprs='"),
            "4x shared soft-knee limiter missing:\n{script}"
        );
        assert!(
            script.contains(":c=stereo,aresample=48000"),
            "4x limiter must return to 48 kHz before AAC:\n{script}"
        );
        assert!(
            !script.contains("sidechaincompress=")
                && !script.contains("dynaudnorm=")
                && !script.contains("alimiter="),
            "render must use the deterministic preview contract:\n{script}"
        );
        let trimmed = build_render_plan_with_audio(
            &project, &resolved, &job, 640, 360, 30, 8.0, false, 0.84,
        )
        .unwrap();
        assert!(
            trimmed.script.contains("aresample=48000,volume=0.840000,apad="),
            "final graph must apply the AAC true-peak trim after the limiter:\n{}",
            trimmed.script
        );
        let audio_only = build_render_plan_with_audio(
            &project, &resolved, &job, 640, 360, 30, 8.0, true, 0.84,
        )
        .unwrap();
        assert!(audio_only.flags.audio);
        assert!(!audio_only.script.contains("[vout]"));
        assert!(!audio_only.script.contains("color=c=0x070B1A"));
        assert!(audio_only.script.contains("[aout]"));
        assert!(audio_only.script.contains("volume=0.840000"));
        let _ = std::fs::remove_dir_all(&job);
    }

    #[test]
    fn positive_audio_fades_have_no_two_millisecond_dead_zone() {
        let job = scratch_dir("short-audio-fade-unit");
        let resolved = HashMap::from([(
            "aud".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/aud.wav"),
                kind: StudioAssetKind::Audio,
                fps: 0.0,
                duration_sec: 8.0,
                video_duration_sec: 0.0,
                has_audio: true,
                peak: 0.2,
            },
        )]);
        let mut project = base_project("short-audio-fade", 640, 360, 30);
        project.auto_crossfade = false;
        for fade in [
            0.0,
            1.0 / 96_000.0,
            1.0 / 48_000.0,
            0.001,
            0.002,
            0.05,
            0.75,
        ] {
            let mut clip = audio_clip("a", "aud", 0.25, 1.0);
            clip.fade_in = fade;
            clip.fade_out = fade;
            project.tracks = vec![StudioTrack {
                id: "audio".into(),
                kind: StudioTrackKind::Audio,
                name: "Audio".into(),
                clips: vec![clip],
                ..StudioTrack::default()
            }];
            normalize_project(&mut project);
            let plan = build_render_plan_with_audio(
                &project, &resolved, &job, 640, 360, 30, 1.25, true, 1.0,
            )
            .unwrap();
            if fade == 0.0 {
                assert!(
                    !plan.script.contains("afade="),
                    "zero fade must remain a hard edge"
                );
            } else {
                let count = (fade * 48_000.0_f64).round().max(1.0) as u64;
                let out_start = ((1.0 - fade) * 48_000.0_f64).round() as u64;
                assert_eq!(
                    plan.script.matches("afade=").count(),
                    2,
                    "fade={fade}: {}",
                    plan.script
                );
                assert!(plan.script.contains(&format!("afade=t=in:ss=0:ns={count}")));
                assert!(plan
                    .script
                    .contains(&format!("afade=t=out:ss={out_start}:ns={count}")));
                assert!(
                    plan.script.find("aresample=48000").unwrap()
                        < plan.script.find("afade=").unwrap()
                );
            }
        }
        project.auto_crossfade = true;
        project.tracks[0].clips = vec![
            audio_clip("a", "aud", 0.25, 1.0),
            audio_clip("b", "aud", 1.249, 1.0),
        ];
        normalize_project(&mut project);
        let plan =
            build_render_plan_with_audio(&project, &resolved, &job, 640, 360, 30, 2.249, true, 1.0)
                .unwrap();
        assert_eq!(plan.script.matches("afade=").count(), 2);
        assert!(plan.script.contains("afade=t=out:ss=47952:ns=48"));
        assert!(plan.script.contains("afade=t=in:ss=0:ns=48"));
        std::fs::remove_dir_all(job).unwrap();
    }

    #[test]
    fn overlapping_audio_clips_use_preview_auto_crossfade() {
        let job = scratch_dir("audio-crossfade-unit");
        let mut audio_a = audio_clip("audio-a", "aud", 0.0, 4.0);
        audio_a.volume = 1.0;
        let mut audio_b = audio_clip("audio-b", "aud", 2.0, 4.0);
        audio_b.volume = 1.0;
        let mut project = base_project("audio-crossfade", 640, 360, 30);
        project.auto_crossfade = true;
        project.tracks = vec![StudioTrack {
            id: "audio".into(),
            kind: StudioTrackKind::Audio,
            name: "Audio".into(),
            clips: vec![audio_a, audio_b],
            ..StudioTrack::default()
        }];
        normalize_project(&mut project);
        assert_eq!(project.tracks[0].clips[0].crossfade, 2.0);
        assert_eq!(project.tracks[0].clips[1].crossfade, 0.0);

        let mut resolved = HashMap::new();
        resolved.insert(
            "aud".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/aud.wav"),
                kind: StudioAssetKind::Audio,
                fps: 0.0,
                duration_sec: 8.0,
                video_duration_sec: 8.0,
                has_audio: true,
                peak: 0.5,
            },
        );
        let plan = build_render_plan(&project, &resolved, &job, 640, 360, 30, 6.0).unwrap();
        let script = &plan.script;
        assert_eq!(
            script.matches("afade=").count(),
            2,
            "both sides of the 2s audio auto-crossfade need fades:\n{script}"
        );
        assert!(
            script.contains("afade=t=out:ss=96000:ns=96000"),
            "the outgoing audio clip must fade over its 2s overlap:\n{script}"
        );
        assert!(
            script.contains("afade=t=in:ss=0:ns=96000"),
            "the incoming audio clip must fade in over the same 2s overlap:\n{script}"
        );
        let _ = std::fs::remove_dir_all(&job);
    }

    #[test]
    fn fully_frozen_head_trim_exports_held_frame_and_silence() {
        // Trimming the head of a 10s base + 2s freeze clip into the held tail
        // leaves an editor-normalized clip with sourceSpan = 0, freeze = 2 and
        // duration = 2. Preview baseDuration() is then 0, so the video holds
        // the frame at sourceStart and the audio stays paused for the clip.
        let mut clip = video_clip("freeze-only", Some("vid"), 0.0, 2.0);
        clip.source_start = 10.0;
        clip.source_span = 0.0;
        clip.freeze = 2.0;
        let mut project = base_project("freeze-only", 320, 180, 30);
        project.tracks.push(StudioTrack {
            id: "video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        });
        normalize_project(&mut project);
        let job = scratch_dir("freeze-only-plan");
        let mut resolved = HashMap::new();
        resolved.insert(
            "vid".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/freeze-only.mp4"),
                kind: StudioAssetKind::Video,
                fps: 30.0,
                duration_sec: 30.0,
                video_duration_sec: 30.0,
                has_audio: true,
                peak: 0.25,
            },
        );
        let plan = build_render_plan(&project, &resolved, &job, 320, 180, 30, 2.0).unwrap();
        let script = &plan.script;
        assert!(
            script.contains("trim=end_frame=1,tpad=stop_mode=clone:stop_duration=2.0000"),
            "a fully held freeze clip must clone its first frame across the clip duration (setpts before tpad would leave a zero-duration frame):\n{script}"
        );
        assert!(
            !script.contains("trim=start=0:duration=20.0000"),
            "source_span=0 must not fall back to the un-trimmed remainder of the asset:\n{script}"
        );
        assert!(
            script.contains("anullsrc=r=48000:cl=stereo,atrim=duration=2.0000"),
            "the preview pauses audio for a fully held freeze, so export must emit silence:\n{script}"
        );
        let _ = std::fs::remove_dir_all(&job);
    }

    #[test]
    fn freeze_only_clip_seeks_to_last_frame_at_source_end() {
        let resolved = ResolvedMedia {
            path: PathBuf::from("/tmp/freeze-eof.mp4"),
            kind: StudioAssetKind::Video,
            duration_sec: 2.0,
            video_duration_sec: 2.0,
            fps: 15.0,
            has_audio: false,
            peak: 0.0,
        };
        let mut clip = video_clip("hold", Some("vid"), 0.0, 1.5);
        clip.source_start = 2.0;
        clip.source_span = 0.0;
        clip.freeze = 1.5;
        let timing = render_clip_timing(&clip, &resolved);
        let last_frame = 29.0 / 15.0;
        assert!(
            timing.input_start() <= last_frame + 1e-9,
            "15 fps freeze-only input must not seek past the last frame: {} > {last_frame}",
            timing.input_start()
        );
        assert!(
            timing.input_start() >= last_frame - 0.01,
            "15 fps freeze-only input should land on the last frame, got {}",
            timing.input_start()
        );

        // Freeze-only holds that still sit inside the source keep their
        // requested in-point (frame-aligned), unchanged by the EOF guard.
        clip.source_start = 1.0;
        let mid = render_clip_timing(&clip, &resolved);
        assert!(
            (mid.input_start() - 1.0).abs() < 0.01,
            "mid-source freeze-only clip must keep its in-point, got {}",
            mid.input_start()
        );

        // 30 fps clips keep the exact same last-frame seek as before.
        let mut fast = resolved.clone();
        fast.fps = 30.0;
        clip.source_start = 2.0;
        let timing = render_clip_timing(&clip, &fast);
        assert!(
            (timing.input_start() - (59.0 / 30.0 - 0.0001)).abs() < 1e-9,
            "30 fps last frame changed: {}",
            timing.input_start()
        );

        // A container whose audio stream outlives the video stream reports
        // the longer container duration. The held frame must follow the video
        // stream duration (last video frame), not the container tail.
        let mut overhang = resolved;
        overhang.duration_sec = 30.0;
        overhang.video_duration_sec = 2.0;
        overhang.fps = 60.0;
        clip.source_start = 2.0;
        let timing = render_clip_timing(&clip, &overhang);
        assert!(
            timing.input_start() <= 119.0 / 60.0 + 1e-9,
            "audio overhang pushed the held frame past video EOF: {}",
            timing.input_start()
        );
        assert!(
            (timing.input_start() - (119.0 / 60.0 - 0.0001)).abs() < 1e-6,
            "60 fps video-stream last frame changed: {}",
            timing.input_start()
        );
    }

    #[test]
    fn video_tail_hold_tracks_audio_overhang_and_speed() {
        let job = scratch_dir("video-tail-hold");
        for (source_start, source_span, video_duration) in [
            (0.0, 2.1, 2.0),
            (0.5, 1.6, 2.0),
            (0.0, 2.0, 2.0),
            (0.0, 2.1, 0.0),
        ] {
            for speed in [0.25, 1.0, 2.0, 4.0] {
                let mut clip = video_clip("tail", Some("vid"), 0.0, source_span / speed);
                clip.source_start = source_start;
                clip.source_span = source_span;
                clip.speed = speed;
                let mut project = base_project("tail", 640, 360, 30);
                project.tracks.push(StudioTrack {
                    id: "video".into(),
                    kind: StudioTrackKind::Video,
                    clips: vec![clip.clone()],
                    ..StudioTrack::default()
                });
                let resolved = HashMap::from([(
                    "vid".into(),
                    ResolvedMedia {
                        path: PathBuf::from("/tmp/audio-overhang.mp4"),
                        kind: StudioAssetKind::Video,
                        duration_sec: 2.1,
                        video_duration_sec: video_duration,
                        fps: 30.0,
                        has_audio: true,
                        peak: 0.0,
                    },
                )]);
                let plan =
                    build_render_plan(&project, &resolved, &job, 640, 360, 30, clip.duration)
                        .unwrap();
                assert!(plan.script.contains(&format!(
                    "tpad=stop_mode=clone:stop_duration={:.4},setpts=(PTS-STARTPTS)/{speed:.4},fps=30,trim=duration={:.4}",
                    clip.duration * speed, clip.duration)), "{}", plan.script);
            }
        }
        std::fs::remove_dir_all(job).unwrap();
    }

    #[test]
    fn tiny_positive_source_span_and_legacy_zero_are_distinguished() {
        let job = scratch_dir("freeze-span-contract");
        let mut resolved = HashMap::new();
        resolved.insert(
            "vid".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/freeze-span.mp4"),
                kind: StudioAssetKind::Video,
                fps: 30.0,
                duration_sec: 30.0,
                video_duration_sec: 30.0,
                has_audio: true,
                peak: 0.25,
            },
        );

        // Editor-normalized clip: 5ms of source followed by a 2s freeze hold.
        // Even a sub-frame span is explicit, not the legacy "unset" sentinel.
        let mut tiny = video_clip("tiny", Some("vid"), 0.0, 2.005);
        tiny.source_start = 4.0;
        tiny.source_span = 0.005;
        tiny.freeze = 2.0;
        let mut project = base_project("tiny-span", 320, 180, 30);
        project.tracks.push(StudioTrack {
            id: "video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![tiny],
            ..StudioTrack::default()
        });
        let plan = build_render_plan(&project, &resolved, &job, 320, 180, 30, 2.005).unwrap();
        assert!(
            plan.script.contains("trim=start=0:duration=0.0050"),
            "a tiny explicit source span must not be replaced by the legacy fallback:\n{}",
            plan.script
        );

        // Legacy projects with no recorded source span (0) and no freeze keep
        // the historical remaining.min(30s) fallback.
        let mut legacy = video_clip("legacy", Some("vid"), 0.0, 5.0);
        legacy.source_span = 0.0;
        legacy.freeze = 0.0;
        let mut project = base_project("legacy-span", 320, 180, 30);
        project.tracks.push(StudioTrack {
            id: "video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![legacy],
            ..StudioTrack::default()
        });
        let plan = build_render_plan(&project, &resolved, &job, 320, 180, 30, 5.0).unwrap();
        assert!(
            plan.script.contains("trim=start=0:duration=30.0000"),
            "legacy unset source spans must keep the remaining-source fallback:\n{}",
            plan.script
        );
        let _ = std::fs::remove_dir_all(&job);
    }

    #[test]
    fn filter_graph_plan_exercises_every_effect_path() {
        let job = scratch_dir("plan-job");
        let mut project = base_project("plan", 1280, 720, 30);
        project.auto_crossfade = true;

        let mut main = video_clip("main", Some("vid"), 0.0, 4.0);
        main.background_blur = true;
        main.chroma_key = StudioChromaKey {
            enabled: true,
            color: "#00FF00".into(),
            similarity: 0.3,
            blend: 0.1,
        };
        main.color_preset = StudioColorPreset::Warm;
        main.blend = StudioBlend::Screen;
        main.transition = StudioTransition::Fade;
        main.normalize = true;
        main.ducking = true;
        main.fade_in = 0.2;
        main.fade_out = 0.4;
        main.keyframes = vec![
            keyframe("m1", 0.0, -0.2, 0.0, 1.0, 0.0, 1.0, StudioEasing::EaseInOut),
            keyframe("m2", 3.0, 0.2, 0.1, 1.2, 15.0, 0.5, StudioEasing::Linear),
        ];

        let mut overlay = image_clip("overlay", "img", 0.5, 2.5);
        overlay.blend = StudioBlend::Multiply;
        overlay.scale = 0.4;
        overlay.pos_x = 0.4;
        overlay.pos_y = -0.4;
        overlay.keyframes = vec![
            keyframe("i1", 0.0, 0.4, -0.4, 0.35, -10.0, 1.0, StudioEasing::Linear),
            keyframe("i2", 2.0, 0.2, -0.2, 0.5, 10.0, 0.7, StudioEasing::EaseInOut),
        ];

        let mut caption = text_clip("caption", 0.2, 3.4);
        caption.keyframes = vec![
            keyframe("t1", 0.0, -0.2, 0.6, 0.8, -2.0, 0.2, StudioEasing::EaseInOut),
            keyframe("t2", 2.0, 0.0, 0.72, 1.1, 2.0, 1.0, StudioEasing::Linear),
        ];
        let mut sticker = sticker_clip("sticker", 1.0, 2.0);
        sticker.keyframes = vec![
            keyframe("s1", 0.0, 0.56, -0.5, 0.8, 0.0, 0.4, StudioEasing::Linear),
            keyframe("s2", 1.5, 0.56, -0.5, 1.2, 0.0, 1.0, StudioEasing::EaseInOut),
        ];

        let mut music = audio_clip("music", "aud", 0.0, 4.0);
        music.ducking = true;
        music.fade_in = 0.3;
        music.fade_out = 0.5;
        let mut voice = audio_clip("voice", "aud", 0.5, 3.0);
        voice.ducking = false;
        voice.normalize = true;
        voice.speed = 1.25;

        project.tracks = vec![
            StudioTrack {
                id: "text".into(),
                kind: StudioTrackKind::Text,
                name: "Captions".into(),
                clips: vec![caption],
                ..StudioTrack::default()
            },
            StudioTrack {
                id: "sticker".into(),
                kind: StudioTrackKind::Sticker,
                name: "Stickers".into(),
                clips: vec![sticker],
                ..StudioTrack::default()
            },
            StudioTrack {
                id: "overlay".into(),
                kind: StudioTrackKind::Overlay,
                name: "Overlay".into(),
                clips: vec![overlay],
                ..StudioTrack::default()
            },
            StudioTrack {
                id: "video".into(),
                kind: StudioTrackKind::Video,
                name: "Video".into(),
                clips: vec![main],
                ..StudioTrack::default()
            },
            StudioTrack {
                id: "audio".into(),
                kind: StudioTrackKind::Audio,
                name: "Audio".into(),
                clips: vec![music, voice],
                ..StudioTrack::default()
            },
        ];

        let mut resolved = HashMap::new();
        resolved.insert(
            "vid".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/vid.mp4"),
                kind: StudioAssetKind::Video,
                fps: 30.0,
                duration_sec: 6.0,
                video_duration_sec: 6.0,
                has_audio: true,
                peak: 0.5,
            },
        );
        resolved.insert(
            "img".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/img.png"),
                kind: StudioAssetKind::Image,
                fps: 0.0,
                duration_sec: 5.0,
                video_duration_sec: 5.0,
                has_audio: false,
                peak: 0.0,
            },
        );
        resolved.insert(
            "aud".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/aud.wav"),
                kind: StudioAssetKind::Audio,
                fps: 0.0,
                duration_sec: 8.0,
                video_duration_sec: 8.0,
                has_audio: true,
                peak: 0.5,
            },
        );

        let plan = build_render_plan(&project, &resolved, &job, 1280, 720, 30, 4.0).unwrap();
        let script = &plan.script;
        for needle in [
            "chromakey=",
            "scale=w=",
            "pad=1280:720",
            "zoompan=z=",
            "sendcmd=f=opacity-",
            "rotate=angle=",
            "colorbalance=",
            "fade=t=in",
            "c0_mode=screen",
            "c0_mode=multiply",
            "c3_mode=lighten",
            "alphaextract,format=gray,format=gbrap",
            "maskedmerge=planes=15",
            "scale=1485:835:force_original_aspect_ratio=increase,crop=1280:720",
            "boxblur=16:2",
            "eq=saturation=1.15",
            "drawtext=",
            "expansion=none",
            // Deterministic audio contract: voice (0.5..3.5) ducks every
            // ducking clip, normalize uses the shared 0.5-peak -> 1.76x gain,
            // and the master soft-knee aeval limiter replaces alimiter.
            "aeval=exprs='val(0)*if(gte(n,24000)*lt(n,168000),0.2800,1)|val(1)*if(gte(n,24000)*lt(n,168000),0.2800,1)':c=stereo",
            "volume=1.7600",
            "aeval=exprs='",
            "atempo=1.2500",
            "afade=t=out",
        ] {
            assert!(script.contains(needle), "filter graph missing `{needle}`:\n{script}");
        }
        for banned in ["sidechaincompress=", "dynaudnorm=", "alimiter="] {
            assert!(
                !script.contains(banned),
                "content-dependent {banned} must not drive preview/export parity:\n{script}"
            );
        }
        assert!(plan.flags.chroma && plan.flags.overlay && plan.flags.drawtext);
        assert!(plan.flags.blur && plan.flags.blend && plan.flags.audio);
        assert!(script.contains("[vout]") && script.contains("[aout]"));
        assert!(!script.contains("label used more than once"));
        let audio_only = build_render_plan_with_audio(
            &project, &resolved, &job, 1280, 720, 30, 4.0, true, 0.84,
        )
        .unwrap();
        assert!(audio_only.flags.audio);
        assert!(!audio_only.flags.chroma && !audio_only.flags.blend && !audio_only.flags.drawtext);
        assert!(!audio_only.script.contains("[vout]"));
        assert!(!audio_only.script.contains("chromakey="));
        assert!(!audio_only.script.contains("zoompan="));
        assert!(!audio_only.script.contains("drawtext="));
        assert!(!audio_only.script.contains("color=c=0x070B1A"));
        assert!(audio_only.script.contains("volume=0.840000"));
        let _ = std::fs::remove_dir_all(&job);
    }

    #[test]
    fn overlapping_captions_keep_preview_crossfade_cap() {
        let job = scratch_dir("crossfade-cap-job");
        let mut project = base_project("crossfade-cap", 640, 1000, 30);
        project.auto_crossfade = true;
        let caption_a = text_clip("caption-a", 0.0, 4.0);
        let caption_b = text_clip("caption-b", 1.0, 4.0);
        let reference = text_clip("reference", 0.0, 5.0);
        project.tracks = vec![
            StudioTrack {
                id: "captions".into(),
                kind: StudioTrackKind::Text,
                name: "Captions".into(),
                clips: vec![caption_a, caption_b],
                ..StudioTrack::default()
            },
            StudioTrack {
                id: "reference".into(),
                kind: StudioTrackKind::Text,
                name: "Reference".into(),
                clips: vec![reference],
                ..StudioTrack::default()
            },
        ];
        normalize_project(&mut project);
        assert!(
            (project.tracks[0].clips[0].crossfade - 2.0).abs() < 1e-9,
            "preview caps auto-crossfade at 2s, Rust normalized to {}",
            project.tracks[0].clips[0].crossfade
        );
        assert_eq!(project.tracks[0].clips[1].crossfade, 0.0);

        let resolved = HashMap::new();
        let plan = build_render_plan(&project, &resolved, &job, 640, 1000, 30, 5.0).unwrap();
        let script = &plan.script;
        let fades: Vec<&str> = script
            .split(';')
            .filter(|part| part.contains("sendcmd=f=fade"))
            .map(|part| {
                part.split("sendcmd=f=")
                    .nth(1)
                    .unwrap()
                    .split('[')
                    .next()
                    .unwrap()
            })
            .collect();
        assert_eq!(fades.len(), 2, "both caption edges need a fade curve");
        for time in [1.5, 3.5] {
            let mut values: Vec<f64> = fades
                .iter()
                .map(|tail| scheduled_visual_fade_at(&format!("sendcmd=f={tail}"), &job, time))
                .collect();
            values.sort_by(|a, b| a.partial_cmp(b).unwrap());
            assert_eq!(values, vec![0.25, 1.0], "2s envelope at {time}s");
        }
        assert!(
            !script.contains("d=3.0000"),
            "overlap length must not override the 2s crossfade cap:\n{script}"
        );
        let _ = std::fs::remove_dir_all(&job);
    }

    #[test]
    fn background_blur_normalizes_zoom_and_radius_to_canvas() {
        let job = scratch_dir("blur-normalize-job");
        let mut resolved = HashMap::new();
        resolved.insert(
            "vid".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/vid.mp4"),
                kind: StudioAssetKind::Video,
                fps: 30.0,
                duration_sec: 6.0,
                video_duration_sec: 6.0,
                has_audio: false,
                peak: 0.0,
            },
        );
        for (w, h, radius, zw, zh) in [
            (1080u32, 1920u32, 24u32, 1253u32, 2227u32),
            (720, 1280, 16, 835, 1485),
            (1280, 720, 16, 1485, 835),
        ] {
            let mut project = base_project("blur", w, h, 30);
            let mut main = video_clip("main", Some("vid"), 0.0, 4.0);
            main.background_blur = true;
            project.tracks = vec![StudioTrack {
                id: "video".into(),
                kind: StudioTrackKind::Video,
                name: "Video".into(),
                clips: vec![main],
                ..StudioTrack::default()
            }];
            let plan = build_render_plan(&project, &resolved, &job, w, h, 30, 4.0).unwrap();
            let needle = format!(
                "scale={zw}:{zh}:force_original_aspect_ratio=increase,crop={w}:{h},boxblur={radius}:2,eq=saturation=1.15"
            );
            assert!(
                plan.script.contains(&needle),
                "canvas {w}x{h} blur chain missing `{needle}`:\n{}",
                plan.script
            );
        }
        let _ = std::fs::remove_dir_all(&job);
    }

    #[test]
    fn graphic_color_presets_grade_captions_and_stickers_in_export() {
        let job = scratch_dir("graphic-grade-job");
        let resolved = HashMap::new();
        let script_for = |project: &StudioProject| -> String {
            build_render_plan(project, &resolved, &job, 1080, 1920, 30, 2.0)
                .unwrap()
                .script
        };
        let graphic_part = |script: &str| -> String {
            script
                .split(';')
                .find(|part| part.contains("[graphic") && part.contains("setsar=1"))
                .expect("graphic layer missing")
                .to_string()
        };
        let assert_rgb_only_grade = |part: &str| {
            assert!(
                !part.contains("hue=")
                    && !part.contains("eq=")
                    && !part.contains("colorbalance="),
                "graphic grade must not route RGBA through YUV filters: {part}"
            );
        };

        // 9:16 caption with keyframed scale/rotation/opacity, Screen blend and
        // Vivid. The preview applies the CSS filter to the flattened graphic
        // element; export grades straight RGB in GBRAP16 before resampling.
        let mut caption = text_clip("caption", 0.0, 2.0);
        caption.color_preset = StudioColorPreset::Vivid;
        caption.rotation = 12.0;
        caption.blend = StudioBlend::Screen;
        caption.keyframes = vec![
            keyframe("c1", 0.0, -0.1, 0.3, 0.9, -8.0, 1.0, StudioEasing::Linear),
            keyframe("c2", 2.0, 0.1, 0.3, 1.1, 8.0, 0.8, StudioEasing::EaseInOut),
        ];
        let mut project = base_project("graphic-grade", 1080, 1920, 30);
        project.aspect = "9:16".into();
        project.tracks.push(StudioTrack {
            id: "t-text".into(),
            kind: StudioTrackKind::Text,
            name: "Captions".into(),
            clips: vec![caption],
            ..StudioTrack::default()
        });
        let script = script_for(&project);
        let part = graphic_part(&script);

        // Transparent drawtext boxes would premultiply 0x0B101F@0.878 into
        // (9,14,27,a195). Export draws opaque white coverage masks instead and
        // applies the CSS background alpha explicitly.
        assert!(script.contains("box=1:boxcolor=white"), "box mask missing: {script}");
        assert!(script.contains("fontcolor=white:box=0"), "text mask missing: {script}");
        assert!(script.contains("alphaextract,format=gray"), "mask extraction missing: {script}");
        assert!(script.contains("alphamerge"), "straight RGB + mask merge missing: {script}");
        assert!(script.contains("colorchannelmixer=aa=0.878431"), "box alpha missing: {script}");
        assert!(script.contains("overlay=format=gbrp[graphicmerge"), "box/text merge missing: {script}");
        assert!(!script.contains("0x0B101F@0.878"), "drawtext premultiplied box colour returned: {script}");
        assert!(!script.contains("alpha='"), "drawtext alpha option returned: {script}");

        assert!(script.contains("sendcmd=f=opacity-"), "keyframed opacity missing: {script}");
        assert!(script.contains("c0_mode=screen"), "caption blend missing: {script}");
        assert!(script.contains("maskedmerge=planes=15"), "alpha mask missing: {script}");

        // Grade, then premultiply for geometric interpolation, then opacity,
        // zoom/rotate and unpremultiply back to straight alpha.
        assert!(part.contains("s=1080x1920"), "9:16 graphic canvas missing: {part}");
        assert_rgb_only_grade(&part);
        let grade16_at = part
            .find("format=gbrap16")
            .unwrap_or_else(|| panic!("16-bit RGB grade missing: {part}"));
        let vivid_at = part
            .find("colorchannelmixer=rr=1.35415000:rg=-0.32175000:rb=-0.03240000:gr=-0.09585000:gg=1.12825000:gb=-0.03240000:br=-0.09585000:bg=-0.32175000:bb=1.41760000")
            .unwrap_or_else(|| panic!("vivid CSS matrix missing: {part}"));
        let contrast_at = part
            .find("lutrgb=r='clip(val*1.12000000-3916.8000+0.5,0,65280)'")
            .unwrap_or_else(|| panic!("vivid CSS contrast missing: {part}"));
        let premultiply_at = part.find("premultiply=inplace=1").unwrap();
        let zoompan_at = part.find("zoompan=z='").unwrap();
        let rotate_at = part.find("rotate=angle='").unwrap();
        let unpremultiply_at = part.find("unpremultiply=inplace=1").unwrap();
        let setsar_at = part.find(",setsar=1").unwrap();
        assert!(grade16_at < vivid_at && vivid_at < contrast_at);
        assert!(contrast_at < premultiply_at && premultiply_at < zoompan_at);
        assert!(zoompan_at < rotate_at && rotate_at < unpremultiply_at);
        assert!(unpremultiply_at < setsar_at);

        // Sticker Mono uses the CSS grayscale matrix + contrast, not hue/eq.
        let mut sticker = sticker_clip("sticker", 0.0, 2.0);
        sticker.color_preset = StudioColorPreset::Mono;
        let mut project = base_project("graphic-mono", 1080, 1920, 30);
        project.tracks.push(StudioTrack {
            id: "t-sticker".into(),
            kind: StudioTrackKind::Sticker,
            name: "Stickers".into(),
            clips: vec![sticker],
            ..StudioTrack::default()
        });
        let part = graphic_part(&script_for(&project));
        assert_rgb_only_grade(&part);
        assert!(
            part.contains("colorchannelmixer=rr=0.21260000:rg=0.71520000:rb=0.07220000"),
            "mono CSS grayscale matrix missing: {part}"
        );
        assert!(part.contains("lutrgb=r='clip(val*1.12000000-3916.8000+0.5,0,65280)'"));

        // None must stay an ungraded straight-alpha layer (opacity only).
        let mut plain = text_clip("plain", 0.0, 2.0);
        plain.text.as_mut().unwrap().background = "#00000000".into();
        let mut project = base_project("graphic-none", 1080, 1920, 30);
        project.tracks.push(StudioTrack {
            id: "t-plain".into(),
            kind: StudioTrackKind::Text,
            name: "Captions".into(),
            clips: vec![plain],
            ..StudioTrack::default()
        });
        let script = script_for(&project);
        let part = graphic_part(&script);
        assert!(!part.contains("format=gbrap16") && !part.contains("lutrgb="));
        assert!(!part.contains("hue=") && !part.contains("eq=") && !part.contains("colorbalance="));
        assert!(!script.contains("box=1:boxcolor=white"), "transparent background must not draw a box");
        assert!(script.contains("fontcolor=white:box=0"));
        assert!(script.contains("alphamerge"), "text coverage mask missing: {script}");

        let _ = std::fs::remove_dir_all(&job);
    }

    #[test]
    fn graphic_color_presets_avoid_yuv_and_keep_css_order() {
        let job = scratch_dir("graphic-preset-order");
        let resolved = HashMap::new();
        for (preset, needles) in [
            (StudioColorPreset::Warm, vec!["colorchannelmixer=rr=0.89074000", "colorchannelmixer=rr=1.12592000", "val*1.04000000-1305.6000"]),
            (StudioColorPreset::Cool, vec!["colorchannelmixer=rr=0.90272", "val*1.06000000-1958.4000"]),
            (StudioColorPreset::Vivid, vec!["colorchannelmixer=rr=1.35415000", "val*1.12000000-3916.8000"]),
            (StudioColorPreset::Mono, vec!["colorchannelmixer=rr=0.21260000", "val*1.12000000-3916.8000"]),
            (StudioColorPreset::Cinematic, vec!["colorchannelmixer=rr=0.82428", "val*1.16000000-5222.4000"]),
        ] {
            let mut clip = text_clip("caption", 0.0, 1.0);
            clip.color_preset = preset;
            let text = clip.text.as_mut().unwrap();
            text.color = "#FF4D4D".into();
            text.background = "#0B101FE0".into();
            let mut project = base_project("graphic-order", 640, 360, 30);
            project.tracks.push(StudioTrack {
                id: "t-text".into(),
                kind: StudioTrackKind::Text,
                name: "Captions".into(),
                clips: vec![clip],
                ..StudioTrack::default()
            });
            let script = build_render_plan(&project, &resolved, &job, 640, 360, 30, 1.0)
                .unwrap()
                .script;
            let part = script
                .split(';')
                .find(|part| part.contains("[graphic") && part.contains("setsar=1"))
                .expect("graphic chain missing");
            assert!(
                !part.contains("hue=") && !part.contains("eq=") && !part.contains("colorbalance="),
                "{preset:?} routed graphic RGBA through YUV: {part}"
            );
            assert!(part.contains("format=gbrap16") && part.contains("format=gbrap"));
            for needle in needles {
                assert!(part.contains(needle), "{preset:?} missing `{needle}`: {part}");
            }
            if matches!(preset, StudioColorPreset::Cinematic) {
                assert!(
                    part.find("lutrgb=").unwrap() < part.find("colorchannelmixer=rr=").unwrap(),
                    "cinematic contrast must precede saturate/sepia: {part}"
                );
            }
            if matches!(preset, StudioColorPreset::Warm) {
                assert!(
                    part.find("rr=0.89074000").unwrap() < part.find("rr=1.12592000").unwrap(),
                    "warm sepia must precede saturate: {part}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&job);
    }

    #[test]
    fn long_captions_wrap_identically_to_preview_and_use_rgb_blends() {
        let korean = "가".repeat(80);
        let expected_korean = format!(
            "{}\n{}\n{}",
            "가".repeat(35),
            "가".repeat(35),
            "가".repeat(10)
        );
        assert_eq!(wrap_caption_text(&korean, 42.0), expected_korean);
        let mixed = "Fullmoon Clip Studio 긴 한글 자막 자동 줄바꿈과 overlay multiply 블렌드 정합";
        assert_eq!(
            wrap_caption_text(mixed, 48.0),
            "Fullmoon Clip Studio 긴 한글 자막 자동 줄바꿈과 overlay\nmultiply 블렌드 정합"
        );
        assert_eq!(wrap_caption_text("A\r\nB", 42.0), "A\nB");
        assert_eq!(wrap_caption_text("", 42.0), "");
        let wrapped = wrap_caption_text(&korean, 42.0);
        let max_width = caption_max_line_milli(42.0);
        assert!(wrapped.split('\n').all(|line| {
            line.chars().map(caption_char_width_milli).sum::<i32>() <= max_width
        }));

        // The render plan writes the same wrapped text to drawtext's textfile.
        let job = scratch_dir("caption-wrap-job");
        let mut caption = text_clip("caption", 0.0, 2.0);
        caption.text.as_mut().unwrap().content = korean.clone();
        caption.text.as_mut().unwrap().font_size = 42.0;
        let mut project = base_project("caption-wrap", 640, 360, 30);
        project.tracks = vec![StudioTrack {
            id: "t-text".into(),
            kind: StudioTrackKind::Text,
            name: "Captions".into(),
            clips: vec![caption],
            ..StudioTrack::default()
        }];
        let resolved = HashMap::new();
        let plan = build_render_plan(&project, &resolved, &job, 640, 360, 30, 2.0).unwrap();
        assert!(plan.script.contains("drawtext="));
        assert!(plan.script.contains("line_spacing="));
        assert!(plan.script.contains("y_align=font"));
        let text_file = job.join("text1.txt");
        assert_eq!(
            std::fs::read_to_string(&text_file).unwrap(),
            expected_korean,
            "FFmpeg textfile must receive the pre-wrapped caption"
        );
        let _ = std::fs::remove_dir_all(&job);

        // Multiply and Overlay must blend full-resolution RGB in GBRAP, with
        // the canvas (backdrop) as FFmpeg's first input, matching CSS
        // mix-blend-mode's Overlay formula (condition on the backdrop).
        let mut multiply = image_clip("multiply", "img", 0.0, 2.0);
        multiply.blend = StudioBlend::Multiply;
        let mut overlay = image_clip("overlay", "img", 0.0, 2.0);
        overlay.blend = StudioBlend::Overlay;
        let mut project = base_project("blend-wrap", 640, 360, 30);
        project.tracks = vec![
            StudioTrack {
                id: "t-overlay".into(),
                kind: StudioTrackKind::Overlay,
                name: "Overlay".into(),
                clips: vec![overlay],
                ..StudioTrack::default()
            },
            StudioTrack {
                id: "t-multiply".into(),
                kind: StudioTrackKind::Overlay,
                name: "Multiply".into(),
                clips: vec![multiply],
                ..StudioTrack::default()
            },
        ];
        let mut resolved = HashMap::new();
        resolved.insert(
            "img".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/img.png"),
                kind: StudioAssetKind::Image,
                fps: 0.0,
                duration_sec: 5.0,
                video_duration_sec: 5.0,
                has_audio: false,
                peak: 0.0,
            },
        );
        let job = scratch_dir("blend-rgb-job");
        let script = build_render_plan(&project, &resolved, &job, 640, 360, 30, 2.0)
            .unwrap()
            .script;
        assert!(script.contains("format=gbrap[canvas0]"));
        assert!(script.contains("overlay=format=gbrp:"));
        assert!(script.contains("split=2[blendfull"));
        assert!(script.contains("alphaextract,format=gray,format=gbrap"));
        for mode in ["multiply", "overlay"] {
            let line = script
                .lines()
                .find(|line| line.contains(&format!("blend=c0_mode={mode}")))
                .unwrap_or_else(|| panic!("missing {mode} blend line:\n{script}"));
            assert!(line.contains("c3_mode=lighten"), "alpha must stay opaque: {line}");
            let base_at = line.find("[blendbase").expect("missing blend base");
            let full_at = line.find("[blendfull").expect("missing blend source");
            assert!(base_at < full_at, "canvas must remain FFmpeg input #0: {line}");
        }
        assert!(script.contains("maskedmerge=planes=15"));
        let _ = std::fs::remove_dir_all(&job);
    }

    #[test]
    fn caption_width_model_keeps_measured_wide_glyphs_inside_the_line_budget() {
        // Measured advances (em) across the bundled Pretendard weights
        // (Regular/SemiBold/ExtraBold; CSS weight 700 resolves to ExtraBold)
        // and the Noto Sans CJK export fallback. A 42px caption has
        // 0.82*1920 - 0.48*42 = 1554.24px of text budget after box padding.
        let text_budget_px = 1554.24_f64;
        let measured = |ch: char| match ch {
            '1' => 0.521_f64,
            'J' => 0.558,
            '~' => 0.662,
            'W' => 1.027,
            '%' => 0.992,
            ' ' => 0.251,
            ch if ch.is_ascii() => 0.700,
            _ => 0.920,
        };
        let assert_fits = |label: &str, wrapped: &str| {
            let widest = wrapped
                .lines()
                .map(|line| {
                    line.chars().map(measured).sum::<f64>() * 42.0
                })
                .fold(0.0_f64, f64::max);
            assert!(
                widest <= text_budget_px,
                "{label} line is {widest:.1}px > {text_budget_px:.1}px budget: {wrapped:?}"
            );
        };

        let digits = wrap_caption_text(&"1".repeat(120), 42.0);
        assert_eq!(
            digits.lines().map(|line| line.chars().count()).collect::<Vec<_>>(),
            vec![51, 51, 18],
            "wide digits must wrap at the corrected budget"
        );
        assert_fits("digits", &digits);

        let jays = wrap_caption_text(&"J".repeat(80), 42.0);
        assert_eq!(jays.lines().count(), 2, "J must not be treated as a narrow glyph");
        assert_fits("J", &jays);

        let tildes = wrap_caption_text(&"~".repeat(100), 42.0);
        assert_eq!(tildes.lines().count(), 2);
        assert_fits("tilde", &tildes);

        let wide = wrap_caption_text(&"W".repeat(40), 42.0);
        assert_eq!(
            wide.lines().map(|line| line.chars().count()).collect::<Vec<_>>(),
            vec![34, 6],
            "bold W needs the ExtraBold advance"
        );
        assert_fits("W", &wide);

        let percent = wrap_caption_text(&"%".repeat(40), 42.0);
        assert_eq!(percent.lines().count(), 2);
        assert_fits("percent", &percent);

        let korean_digits = wrap_caption_text(&format!("주문번호 {}", "1".repeat(120)), 42.0);
        assert_fits("korean+digits", &korean_digits);
    }

    // ── real FFmpeg evidence harness ─────────────────────────

    fn ensure_fixtures(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        let ffmpeg = "ffmpeg";
        let cases: Vec<(&str, Vec<&str>)> = vec![
            (
                "clip_a.mp4",
                vec![
                    "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=5",
                    "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=5",
                    "-c:v", "libx264", "-preset", "veryfast", "-crf", "26", "-pix_fmt", "yuv420p",
                    "-c:a", "aac", "-b:a", "96k", "-shortest",
                ],
            ),
            (
                "clip_b.mp4",
                vec![
                    "-f", "lavfi", "-i", "smptebars=s=640x360:r=30:d=4",
                    "-f", "lavfi", "-i", "sine=frequency=660:sample_rate=48000:duration=4",
                    "-c:v", "libx264", "-preset", "veryfast", "-crf", "26", "-pix_fmt", "yuv420p",
                    "-c:a", "aac", "-b:a", "96k", "-shortest",
                ],
            ),
            (
                "green.mp4",
                vec![
                    "-f", "lavfi", "-i", "color=c=0x00FF00:s=640x360:r=30:d=4",
                    "-vf", "drawbox=x='mod(t*160,420)':y=100:w=180:h=160:color=red@1.0:t=fill",
                    "-c:v", "libx264", "-preset", "veryfast", "-crf", "24", "-pix_fmt", "yuv420p",
                ],
            ),
            (
                "overlay.png",
                vec![
                    "-f", "lavfi", "-i", "color=c=0x00000000:s=256x256,format=rgba",
                    "-vf", "drawbox=x=32:y=32:w=192:h=192:color=0xF5D06E@1.0:t=fill,drawbox=x=72:y=72:w=112:h=112:color=0x0B101F@1.0:t=fill",
                    "-frames:v", "1",
                ],
            ),
            (
                "music.wav",
                vec![
                    "-f", "lavfi", "-i", "sine=frequency=220:sample_rate=48000:duration=8",
                    "-f", "lavfi", "-i", "sine=frequency=330:sample_rate=48000:duration=8",
                    "-filter_complex", "[0:a][1:a]amix=inputs=2:normalize=0,volume=0.35,pan=stereo|c0=c0|c1=c0[a]",
                    "-map", "[a]", "-c:a", "pcm_s16le",
                ],
            ),
            (
                "voice.wav",
                vec![
                    "-f", "lavfi", "-i", "sine=frequency=880:sample_rate=48000:duration=4,volume='if(lt(mod(t,0.5),0.28),0.7,0.04)':eval=frame",
                    "-ac", "2", "-c:a", "pcm_s16le",
                ],
            ),
            (
                "sine025-4s.wav",
                vec![
                    "-f",
                    "lavfi",
                    "-i",
                    "aevalsrc=0.25*sin(2*PI*1000*t)|0.25*sin(2*PI*1000*t):s=48000:d=4",
                    "-c:a",
                    "pcm_s16le",
                ],
            ),
            (
                "stereo-antiphase-4s.wav",
                vec![
                    "-f",
                    "lavfi",
                    "-i",
                    "aevalsrc=0.35*sin(2*PI*1000*t)|-0.35*sin(2*PI*1000*t):s=48000:d=4",
                    "-c:a",
                    "pcm_s16le",
                ],
            ),
            (
                "tone16k-4s.wav",
                vec![
                    "-f",
                    "lavfi",
                    "-i",
                    "aevalsrc=0.25*sin(2*PI*16000*t)|0.25*sin(2*PI*16000*t):s=48000:d=4",
                    "-c:a",
                    "pcm_s16le",
                ],
            ),
            (
                "noise-4s.wav",
                vec![
                    "-f",
                    "lavfi",
                    "-i",
                    "anoisesrc=color=white:amplitude=0.25:seed=424242:sample_rate=48000:duration=4",
                    "-ac",
                    "2",
                    "-c:a",
                    "pcm_s16le",
                ],
            ),
            (
                "long-noise-190s.wav",
                vec![
                    "-f",
                    "lavfi",
                    "-i",
                    "anoisesrc=color=white:amplitude=0.25:seed=424242:sample_rate=48000:duration=190",
                    "-ac",
                    "2",
                    "-c:a",
                    "pcm_s16le",
                ],
            ),
            (
                "multich-quad-4s.wav",
                vec![
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=1000:duration=4:sample_rate=48000",
                    "-af",
                    "volume=4,pan=quad|FL=c0|FR=c0|BL=c0|BR=c0",
                    "-c:a",
                    "pcm_s24le",
                ],
            ),
            (
                "multich-51-4s.wav",
                vec![
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=1000:duration=4:sample_rate=48000",
                    "-af",
                    "volume=4,pan=5.1|FL=c0|FR=c0|FC=c0|LFE=c0|BL=c0|BR=c0",
                    "-c:a",
                    "pcm_s24le",
                ],
            ),
            (
                "multich-71-4s.wav",
                vec![
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=1000:duration=4:sample_rate=48000",
                    "-af",
                    "volume=4,pan=7.1|FL=c0|FR=c0|FC=c0|LFE=c0|BL=c0|BR=c0|SL=c0|SR=c0",
                    "-c:a",
                    "pcm_s24le",
                ],
            ),
        ];
        for (name, args) in cases {
            let target = dir.join(name);
            if target.is_file() && std::fs::metadata(&target).map(|m| m.len() > 0).unwrap_or(false) {
                continue;
            }
            let status = std::process::Command::new(ffmpeg)
                .args(["-hide_banner", "-loglevel", "error", "-y"])
                .args(args)
                .arg(&target)
                .status()
                .expect("ffmpeg fixture generation failed to start");
            assert!(status.success(), "fixture generation failed for {name}");
        }
    }

    fn ensure_noisy_preset_fixture(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("noise-720p30-2s.mp4");
        if path.is_file() && std::fs::metadata(&path).map(|m| m.len() > 0).unwrap_or(false) {
            return path;
        }
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=1280x720:r=30:d=2,noise=alls=30:allf=t+u",
                "-an",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "16",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&path)
            .status()
            .expect("ffmpeg noisy preset fixture failed to start");
        assert!(status.success(), "noisy preset fixture failed for {}", path.display());
        path
    }

    fn sha256_file(path: &Path) -> String {
        let mut hasher = Sha256::new();
        hasher.update(std::fs::read(path).unwrap());
        hex::encode(hasher.finalize())
    }

    fn ensure_solid_png(path: &Path, color: &str, width: u32, height: u32) {
        if path.is_file() && std::fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false) {
            return;
        }
        let status = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!("color=c={color}:s={width}x{height},format=rgb24"))
            .args(["-frames:v", "1"])
            .arg(path)
            .status()
            .expect("ffmpeg solid fixture generation failed to start");
        assert!(status.success(), "solid fixture failed for {}", path.display());
    }

    fn ensure_alpha_box_png(
        path: &Path,
        width: u32,
        height: u32,
        color: &str,
        x: u32,
        y: u32,
        box_width: u32,
        box_height: u32,
    ) {
        // Regenerate unconditionally: drawbox leaves alpha untouched on a
        // transparent canvas, while an opaque source padded with transparent
        // black gives the layer a real alpha border to blend against.
        let _ = std::fs::remove_file(path);
        let status = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!(
                "color=c={color}:s={box_width}x{box_height},format=rgba,pad={width}:{height}:{x}:{y}:color=0x00000000"
            ))
            .args(["-frames:v", "1"])
            .arg(path)
            .status()
            .expect("ffmpeg alpha fixture generation failed to start");
        assert!(status.success(), "alpha fixture failed for {}", path.display());
    }

    fn try_rgb_at_from_mp4(
        path: &Path,
        at: &str,
        x: u32,
        y: u32,
    ) -> std::result::Result<[u8; 3], String> {
        let crop = format!("format=rgb24,crop=1:1:{x}:{y}");
        let output = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-ss", at, "-i"])
            .arg(path)
            .args([
                "-frames:v", "1", "-vf", &crop, "-f", "rawvideo", "-pix_fmt", "rgb24", "-",
            ])
            .output()
            .map_err(|e| format!("ffmpeg pixel sample failed to start: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "ffmpeg pixel sample failed for {} at {at}s: {}",
                path.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        if output.stdout.len() != 3 {
            return Err(format!(
                "expected one packed RGB pixel at {at}s for {}, got {} bytes",
                path.display(),
                output.stdout.len()
            ));
        }
        Ok([output.stdout[0], output.stdout[1], output.stdout[2]])
    }

    fn rgb_at_from_mp4(path: &Path, at: &str, x: u32, y: u32) -> [u8; 3] {
        try_rgb_at_from_mp4(path, at, x, y)
            .unwrap_or_else(|error| panic!("ffmpeg pixel sample failed for {}: {error}", path.display()))
    }

    fn ffprobe_info(path: &Path) -> serde_json::Value {
        let output = std::process::Command::new("ffprobe")
            .args([
                "-v", "error", "-print_format", "json", "-show_format", "-show_streams",
            ])
            .arg(path)
            .output()
            .expect("ffprobe failed");
        assert!(output.status.success(), "ffprobe rejected {}", path.display());
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn ffprobe_video_stream(probe: &serde_json::Value) -> &serde_json::Value {
        probe["streams"]
            .as_array()
            .and_then(|streams| streams.iter().find(|stream| stream["codec_type"] == "video"))
            .expect("ffprobe output has no video stream")
    }

    fn ffprobe_stream_bit_rate(stream: &serde_json::Value) -> u64 {
        stream["bit_rate"]
            .as_str()
            .and_then(|raw| raw.parse::<u64>().ok())
            .unwrap_or(0)
    }

    fn ffmpeg_mean_max_db(path: &Path) -> (f64, f64) {
        let output = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-nostats", "-i"])
            .arg(path)
            .args(["-af", "volumedetect", "-f", "null", "-"])
            .output()
            .expect("ffmpeg volumedetect failed to start");
        let text = String::from_utf8_lossy(&output.stderr);
        let parse = |key: &str| -> f64 {
            text.lines()
                .find_map(|line| {
                    let idx = line.find(key)?;
                    line[idx + key.len()..]
                        .trim()
                        .trim_end_matches("dB")
                        .trim()
                        .parse::<f64>()
                        .ok()
                })
                .unwrap_or(f64::NAN)
        };
        (parse("mean_volume:"), parse("max_volume:"))
    }

    /// Exact decoded float sample peak. `volumedetect` clamps at 0 dBFS and
    /// hides lossy-codec overshoot, so decode to f32le and inspect every sample.
    fn ffmpeg_decoded_peak_db(path: &Path) -> f64 {
        let output = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(path)
            .args(["-vn", "-f", "f32le", "-acodec", "pcm_f32le", "-"])
            .output()
            .expect("ffmpeg float decode failed to start");
        assert!(
            output.status.success(),
            "ffmpeg float decode failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut peak = 0.0_f64;
        for chunk in output.stdout.chunks_exact(4) {
            let value = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as f64;
            let level = value.abs();
            if level.is_finite() && level > peak {
                peak = level;
            }
        }
        if peak > 0.0 {
            20.0 * peak.log10()
        } else {
            -120.0
        }
    }

    /// Decode a rendered MP4 to interleaved 48 kHz stereo f32 samples so the
    /// regression can compare sample placement rather than clamped loudness.
    fn ffmpeg_decode_stereo_f32(path: &Path) -> Vec<f32> {
        let output = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(path)
            .args([
                "-vn",
                "-ac",
                "2",
                "-ar",
                "48000",
                "-f",
                "f32le",
                "-acodec",
                "pcm_f32le",
                "-",
            ])
            .output()
            .expect("ffmpeg stereo float decode failed to start");
        assert!(
            output.status.success(),
            "ffmpeg stereo float decode failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
            .stdout
            .chunks_exact(4)
            .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect()
    }

    fn stereo_window_peak(samples: &[f32], center: f64, half_width: f64) -> f64 {
        let frames = samples.len() / 2;
        let start = ((center - half_width).max(0.0) * 48_000.0).floor() as usize;
        let end = (((center + half_width).max(0.0) * 48_000.0).ceil() as usize).min(frames);
        let mut peak = 0.0_f64;
        for frame in start..end {
            for channel in 0..2 {
                peak = peak.max((samples[frame * 2 + channel] as f64).abs());
            }
        }
        peak
    }

    fn stereo_window_rms_diff(
        reference: &[f32],
        candidate: &[f32],
        center: f64,
        half_width: f64,
    ) -> f64 {
        let frames = (reference.len() / 2).min(candidate.len() / 2);
        let start = ((center - half_width).max(0.0) * 48_000.0).floor() as usize;
        let end = (((center + half_width).max(0.0) * 48_000.0).ceil() as usize).min(frames);
        if end <= start {
            return 0.0;
        }
        let mut sum = 0.0_f64;
        for frame in start..end {
            for channel in 0..2 {
                let index = frame * 2 + channel;
                let delta = reference[index] as f64 - candidate[index] as f64;
                sum += delta * delta;
            }
        }
        (sum / ((end - start) * 2) as f64).sqrt()
    }

    fn linear_to_db(level: f64) -> f64 {
        if level > 0.0 && level.is_finite() {
            20.0 * level.log10()
        } else {
            -120.0
        }
    }

    /// EBU R128 4x-oversampled true peak from the decoded final AAC stream.
    fn ffmpeg_true_peak_db(path: &Path) -> f64 {
        let output = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-nostats", "-i"])
            .arg(path)
            .args(["-vn", "-af", "ebur128=peak=true", "-f", "null", "-"])
            .output()
            .expect("ffmpeg ebur128 true-peak probe failed to start");
        assert!(
            output.status.success(),
            "ffmpeg ebur128 true-peak probe failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = String::from_utf8_lossy(&output.stderr);
        let tail = text.rsplit("True peak:").next().unwrap_or("");
        tail.lines()
            .find_map(|line| {
                let idx = line.find("Peak:")?;
                line[idx + "Peak:".len()..]
                    .trim()
                    .trim_end_matches("dBFS")
                    .trim()
                    .parse::<f64>()
                    .ok()
            })
            .unwrap_or(f64::NAN)
    }

    fn ffmpeg_segment_mean_db(path: &Path, start: f64, duration: f64) -> f64 {
        let start_arg = format!("{start:.3}");
        let duration_arg = format!("{duration:.3}");
        let output = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-nostats", "-ss", start_arg.as_str(), "-t", duration_arg.as_str(), "-i"])
            .arg(path)
            .args(["-af", "volumedetect", "-f", "null", "-"])
            .output()
            .expect("ffmpeg segment volumedetect failed to start");
        let text = String::from_utf8_lossy(&output.stderr);
        text.lines()
            .find_map(|line| {
                let idx = line.find("mean_volume:")?;
                line[idx + "mean_volume:".len()..]
                    .trim()
                    .trim_end_matches("dB")
                    .trim()
                    .parse::<f64>()
                    .ok()
            })
            .unwrap_or(f64::NAN)
    }

    fn ffmpeg_segment_peak_db(path: &Path, start: f64, duration: f64) -> f64 {
        let start_arg = format!("{start:.3}");
        let duration_arg = format!("{duration:.3}");
        let output = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-nostats", "-ss", start_arg.as_str(), "-t", duration_arg.as_str(), "-i"])
            .arg(path)
            .args(["-vn", "-af", "volumedetect", "-f", "null", "-"])
            .output()
            .expect("ffmpeg segment peak detection failed to start");
        let text = String::from_utf8_lossy(&output.stderr);
        text.lines()
            .find_map(|line| {
                let idx = line.find("max_volume:")?;
                line[idx + "max_volume:".len()..]
                    .trim()
                    .trim_end_matches("dB")
                    .trim()
                    .parse::<f64>()
                    .ok()
            })
            .unwrap_or(f64::NAN)
    }

    /// Measure the post-filter, pre-AAC audio peak from a generated render
    /// graph. The final AAC encode adds codec ringing/startup overshoot, so
    /// this isolates the exact limiter ceiling both engines share.
    fn ffmpeg_filter_audio_peak(source: &Path, script: &Path) -> f64 {
        let output = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(source)
            .args(["-filter_complex_script"])
            .arg(script)
            .args(["-map", "[vout]", "-f", "null", "-", "-map", "[aout]", "-f", "f32le", "pipe:1"])
            .output()
            .expect("ffmpeg pre-AAC peak probe failed to start");
        assert!(
            output.status.success(),
            "pre-AAC peak probe failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut peak = 0.0_f64;
        for chunk in output.stdout.chunks_exact(4) {
            let value = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as f64;
            let level = value.abs();
            if level.is_finite() && level > peak {
                peak = level;
            }
        }
        peak
    }

    /// Measure the post-filter, pre-AAC 4x-oversampled true peak. This is the
    /// signal that reaches the AAC encoder, so it separates the shared limiter
    /// contract from encoder-specific reconstructed overshoot.
    fn ffmpeg_filter_audio_true_peak_db(source: &Path, script: &Path) -> f64 {
        let pre = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(source)
            .args(["-filter_complex_script"])
            .arg(script)
            .args(["-map", "[vout]", "-f", "null", "-", "-map", "[aout]", "-f", "f32le", "pipe:1"])
            .output()
            .expect("ffmpeg pre-AAC true-peak probe failed to start");
        assert!(
            pre.status.success(),
            "pre-AAC true-peak probe failed: {}",
            String::from_utf8_lossy(&pre.stderr)
        );
        let mut child = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-nostats",
                "-f",
                "f32le",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-i",
                "pipe:0",
                "-af",
                "ebur128=peak=true",
                "-f",
                "null",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("ffmpeg ebur128 true-peak probe failed to start");
        child
            .stdin
            .take()
            .expect("true-peak probe stdin missing")
            .write_all(&pre.stdout)
            .expect("writing pre-AAC samples to true-peak probe failed");
        let output = child.wait_with_output().expect("true-peak probe wait failed");
        assert!(
            output.status.success(),
            "pre-AAC ebur128 probe failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = String::from_utf8_lossy(&output.stderr);
        let tail = text.rsplit("True peak:").next().unwrap_or("");
        tail.lines()
            .find_map(|line| {
                let idx = line.find("Peak:")?;
                line[idx + "Peak:".len()..]
                    .trim()
                    .trim_end_matches("dBFS")
                    .trim()
                    .parse::<f64>()
                    .ok()
            })
            .unwrap_or(f64::NAN)
    }

    async fn imported_assets(root: &Path, fixtures: &Path, names: &[&str]) -> Vec<StudioAsset> {
        let paths = names
            .iter()
            .map(|name| fixtures.join(name).to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        import_media_in(root, &paths).await.unwrap().assets
    }

    fn asset_by_name<'a>(assets: &'a [StudioAsset], name: &str) -> &'a StudioAsset {
        assets.iter().find(|asset| asset.name == name).unwrap()
    }

    fn fancy_evidence_project(assets: &[StudioAsset], width: u32, height: u32, fps: u32) -> StudioProject {
        let clip_a = asset_by_name(assets, "clip_a.mp4");
        let clip_b = asset_by_name(assets, "clip_b.mp4");
        let green = asset_by_name(assets, "green.mp4");
        let logo = asset_by_name(assets, "overlay.png");
        let music = asset_by_name(assets, "music.wav");
        let voice = asset_by_name(assets, "voice.wav");

        let mut main = video_clip("main", Some(&clip_a.id), 0.0, 4.8);
        main.source_span = 4.8;
        main.fit = StudioFit::Cover;
        main.background_blur = true;
        main.color_preset = StudioColorPreset::Cinematic;
        main.volume = 0.75;
        main.normalize = true;
        main.ducking = true;
        main.fade_in = 0.2;
        main.fade_out = 0.35;
        main.keyframes = vec![
            keyframe("main-k1", 0.0, -0.04, 0.0, 1.0, 0.0, 1.0, StudioEasing::EaseInOut),
            keyframe("main-k2", 4.5, 0.04, 0.02, 1.08, 2.0, 0.86, StudioEasing::Linear),
        ];

        let mut green_clip = video_clip("green", Some(&green.id), 0.4, 3.4);
        green_clip.source_span = 3.4;
        green_clip.chroma_key = StudioChromaKey {
            enabled: true,
            color: "#00FF00".into(),
            similarity: 0.32,
            blend: 0.12,
        };
        green_clip.blend = StudioBlend::Screen;
        green_clip.scale = 0.55;
        green_clip.pos_x = 0.38;
        green_clip.pos_y = -0.24;
        green_clip.keyframes = vec![
            keyframe("green-k1", 0.0, 0.46, -0.28, 0.48, -6.0, 0.65, StudioEasing::EaseInOut),
            keyframe("green-k2", 2.5, 0.22, -0.16, 0.62, 8.0, 1.0, StudioEasing::Linear),
        ];

        let mut second = video_clip("second", Some(&clip_b.id), 2.6, 1.8);
        second.source_span = 1.8;
        second.blend = StudioBlend::Multiply;
        second.color_preset = StudioColorPreset::Warm;
        second.scale = 0.34;
        second.pos_x = -0.54;
        second.pos_y = 0.46;
        second.transition = StudioTransition::Fade;
        second.transition_duration = 0.35;
        second.opacity = 0.9;

        let mut image = image_clip("logo", &logo.id, 0.7, 3.0);
        image.scale = 0.22;
        image.pos_x = 0.62;
        image.pos_y = 0.46;
        // Exercise the asymmetric Overlay path in the real render alongside
        // Multiply on the warm insert (Screen and Lighten were covered before).
        image.blend = StudioBlend::Overlay;
        image.keyframes = vec![
            keyframe("img-k1", 0.0, 0.62, 0.46, 0.16, -10.0, 0.75, StudioEasing::EaseInOut),
            keyframe("img-k2", 2.4, 0.62, 0.46, 0.24, 10.0, 1.0, StudioEasing::Linear),
        ];

        let mut caption = text_clip("caption", 0.25, 3.7);
        caption.text.as_mut().unwrap().content =
            "Fullmoon Clip Studio 긴 한글 자막 자동 줄바꿈과 overlay multiply 블렌드 정합".into();
        // Red caption under Mono proves the text-layer grade reaches the real
        // FFmpeg render (previously the preset was preview-only).
        caption.text.as_mut().unwrap().color = "#FF4D4D".into();
        caption.color_preset = StudioColorPreset::Mono;
        caption.pos_y = 0.72;
        caption.keyframes = vec![
            keyframe("cap-k1", 0.0, -0.18, 0.68, 0.85, -2.0, 0.1, StudioEasing::EaseInOut),
            keyframe("cap-k2", 1.2, 0.0, 0.72, 1.08, 1.5, 1.0, StudioEasing::EaseInOut),
            keyframe("cap-k3", 3.2, 0.12, 0.72, 1.0, 0.0, 0.75, StudioEasing::Linear),
        ];

        let mut sticker = sticker_clip("sticker", 1.1, 2.0);
        sticker.pos_x = 0.58;
        sticker.pos_y = -0.52;
        sticker.blend = StudioBlend::Screen;
        sticker.keyframes = vec![
            keyframe("st-k1", 0.0, 0.58, -0.52, 0.75, -8.0, 0.5, StudioEasing::EaseInOut),
            keyframe("st-k2", 1.3, 0.58, -0.52, 1.2, 8.0, 1.0, StudioEasing::Linear),
        ];

        let mut music_clip = audio_clip("music", &music.id, 0.0, 4.8);
        music_clip.volume = 0.42;
        music_clip.ducking = true;
        music_clip.fade_in = 0.5;
        music_clip.fade_out = 0.7;
        let mut voice_clip = audio_clip("voice", &voice.id, 0.25, 3.6);
        voice_clip.source_span = 3.6;
        voice_clip.volume = 1.0;
        voice_clip.normalize = true;
        voice_clip.fade_in = 0.1;
        voice_clip.fade_out = 0.2;
        voice_clip.speed = 1.0;

        let mut project = base_project("evidence-multitrack", width, height, fps);
        project.name = "Fullmoon evidence multitrack".into();
        project.assets = assets.to_vec();
        project.tracks = vec![
            StudioTrack { id: "t-text".into(), kind: StudioTrackKind::Text, name: "Captions".into(), clips: vec![caption], ..StudioTrack::default() },
            StudioTrack { id: "t-sticker".into(), kind: StudioTrackKind::Sticker, name: "Stickers".into(), clips: vec![sticker], ..StudioTrack::default() },
            StudioTrack { id: "t-green".into(), kind: StudioTrackKind::Overlay, name: "Chroma overlay".into(), clips: vec![green_clip], ..StudioTrack::default() },
            StudioTrack { id: "t-logo".into(), kind: StudioTrackKind::Overlay, name: "Logo + blend".into(), clips: vec![image], ..StudioTrack::default() },
            StudioTrack { id: "t-second".into(), kind: StudioTrackKind::Video, name: "Warm insert".into(), clips: vec![second], ..StudioTrack::default() },
            StudioTrack { id: "t-main".into(), kind: StudioTrackKind::Video, name: "Main".into(), clips: vec![main], ..StudioTrack::default() },
            StudioTrack { id: "t-audio".into(), kind: StudioTrackKind::Audio, name: "Music + voice".into(), clips: vec![music_clip, voice_clip], ..StudioTrack::default() },
        ];
        project.markers = vec![
            StudioMarker { id: "mk1".into(), time: 0.75, label: "Intro".into(), kind: "intro".into() },
            StudioMarker { id: "mk2".into(), time: 2.4, label: "Beat".into(), kind: "beat".into() },
        ];
        normalize_project(&mut project);
        project
    }

    fn simple_project(assets: &[StudioAsset], width: u32, height: u32, fps: u32, duration: f64, repeats: usize) -> StudioProject {
        let clip_a = asset_by_name(assets, "clip_a.mp4");
        simple_project_with_asset(assets, clip_a, width, height, fps, duration, repeats)
    }

    fn simple_project_with_asset(
        assets: &[StudioAsset],
        clip_a: &StudioAsset,
        width: u32,
        height: u32,
        fps: u32,
        duration: f64,
        repeats: usize,
    ) -> StudioProject {
        let mut track = StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            ..StudioTrack::default()
        };
        let part = if repeats > 1 { duration / repeats as f64 } else { duration };
        for index in 0..repeats {
            let mut clip = video_clip(
                &format!("seg-{index}"),
                Some(&clip_a.id),
                index as f64 * part,
                part.min(5.0),
            );
            clip.source_span = part.min(5.0).min(clip_a.duration_sec);
            track.clips.push(clip);
        }
        let mut project = base_project("preset-evidence", width, height, fps);
        project.name = "Preset evidence".into();
        project.assets = assets.to_vec();
        project.tracks.push(track);
        normalize_project(&mut project);
        project
    }

    async fn run_evidence_render(
        root: &Path,
        out_dir: &Path,
        name: &str,
        req: &StudioRenderRequest,
        log: &mut Vec<serde_json::Value>,
    ) -> StudioRenderResult {
        let progress = Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
        let sink = Arc::clone(&progress);
        let started = Instant::now();
        let result = render_core(req, root, move |pct| {
            sink.lock().unwrap().push(pct);
        })
        .await
        .unwrap_or_else(|error| panic!("{name} render failed: {error}"));
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let mp4 = out_dir.join(format!("{name}.mp4"));
        assert!(mp4.is_file(), "{name} did not create {}", mp4.display());
        assert_eq!(result.output_path.as_deref(), Some(mp4.to_string_lossy().as_ref()));
        let graph = out_dir.join(format!("{name}.filter.txt"));
        if result.filter_graph_path != graph.to_string_lossy() {
            std::fs::copy(&result.filter_graph_path, &graph).unwrap();
        }
        let probe = ffprobe_info(&mp4);
        std::fs::write(
            out_dir.join(format!("{name}.ffprobe.json")),
            serde_json::to_vec_pretty(&probe).unwrap(),
        )
        .unwrap();
        if let Some(cap) = req.cap_mb {
            assert!(
                result.size_bytes <= u64::from(cap) * 1_000_000,
                "{name} exceeded {} MB cap with {} bytes",
                cap,
                result.size_bytes
            );
        }
        for at in ["0.5", "1.5", "3.0"] {
            let frame = out_dir.join(format!("{name}-{at}s.png"));
            let _ = std::process::Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-y", "-ss", at, "-i"])
                .arg(&mp4)
                .args(["-frames:v", "1"])
                .arg(&frame)
                .status();
        }
        let progress_values = progress.lock().unwrap().clone();
        log.push(serde_json::json!({
            "case": name,
            "elapsedMs": elapsed_ms,
            "width": result.width,
            "height": result.height,
            "fps": result.fps,
            "codec": format!("{:?}", result.codec).to_lowercase(),
            "encoder": result.encoder,
            "gpu": result.gpu,
            "passes": result.passes,
            "sizeBytes": result.size_bytes,
            "durationSec": result.duration_sec,
            "progressEvents": progress_values.len(),
            "progressLast": progress_values.last().copied(),
            "filterGraphPath": result.filter_graph_path,
        }));
        result
    }

    /// Frame boundary the renderer should use as a media clip's video
    /// in-point. Kept local to the test so the regression can prove the
    /// pre-fix renderer violates it before any production helper is added.
    fn expected_frame_source_start(start: f64, fps: f64) -> f64 {
        if !start.is_finite() || start <= 0.0 || !fps.is_finite() || fps <= 0.0 {
            return start.max(0.0);
        }
        ((start * fps - 1e-6).ceil() / fps).max(0.0)
    }

    fn nearest_marker(times: &[f64], target: f64) -> Option<f64> {
        times
            .iter()
            .copied()
            .min_by(|a, b| (a - target).abs().partial_cmp(&(b - target).abs()).unwrap())
            .filter(|time| (time - target).abs() < 0.25)
    }

    fn decode_av_markers(path: &Path, fps: u32) -> (Vec<f64>, Vec<f64>) {
        let video = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-threads", "1", "-i"])
            .arg(path)
            .args(["-vf", "scale=64:36,format=gray", "-f", "rawvideo", "-"])
            .output()
            .expect("ffmpeg marker video decode failed to start");
        assert!(
            video.status.success(),
            "marker video decode failed: {}",
            String::from_utf8_lossy(&video.stderr)
        );
        let frame_size = 64 * 36;
        let flashes = video
            .stdout
            .chunks_exact(frame_size)
            .enumerate()
            .filter_map(|(index, frame)| {
                let mean =
                    frame.iter().map(|value| f64::from(*value)).sum::<f64>() / frame_size as f64;
                (mean > 30.0).then_some(index as f64 / f64::from(fps))
            })
            .collect::<Vec<_>>();

        let audio = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-threads", "1", "-i"])
            .arg(path)
            .args(["-vn", "-ac", "1", "-ar", "48000", "-f", "f32le", "-"])
            .output()
            .expect("ffmpeg marker audio decode failed to start");
        assert!(
            audio.status.success(),
            "marker audio decode failed: {}",
            String::from_utf8_lossy(&audio.stderr)
        );
        let mut beeps = Vec::new();
        let mut active = false;
        let mut quiet_run = 0usize;
        for (index, chunk) in audio.stdout.chunks_exact(4).enumerate() {
            let sample = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let hit = sample.abs() > 0.03;
            if hit && !active && quiet_run > 2400 {
                beeps.push(index as f64 / 48000.0);
                active = true;
            }
            if !hit && active {
                quiet_run = 0;
                active = false;
            }
            if !hit {
                quiet_run += 1;
            }
        }
        (flashes, beeps)
    }

    /// Contiguous split clips used to round their timeline starts to whole
    /// milliseconds in `build_audio_node()`. At 48 kHz that moves a seam by up
    /// to 24 samples: adjacent segments overlap (doubling the tone peak) or
    /// leave silent holes. Render an unsplit reference and four contiguous
    /// split clips through the production export path, then compare decoded
    /// stereo PCM so the seam placement is measured sample-by-sample.
    #[tokio::test]
    async fn split_audio_segments_keep_sample_exact_seams() {
        let root = scratch_dir("split-audio-delay-root");
        let fixtures = scratch_dir("split-audio-delay-fixtures");
        let outputs = scratch_dir("split-audio-delay-outputs");
        let source = fixtures.join("tone-2k.wav");
        let fixture = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-f",
                "lavfi",
                "-i",
                "aevalsrc=exprs='0.3*sin(2*PI*2000*t)|0.3*sin(2*PI*2000*t)':s=48000:d=2.1",
                "-c:a",
                "pcm_s16le",
                "-ar",
                "48000",
                "-ac",
                "2",
            ])
            .arg(&source)
            .output()
            .expect("split-audio fixture ffmpeg failed to start");
        assert!(
            fixture.status.success(),
            "split-audio fixture generation failed: {}",
            String::from_utf8_lossy(&fixture.stderr)
        );

        let assets = imported_assets(&root, &fixtures, &["tone-2k.wav"]).await;
        let asset_id = assets[0].id.clone();
        let project_for = |id: &str, segments: &[(f64, f64)]| {
            let mut track = StudioTrack {
                id: "t-audio".into(),
                kind: StudioTrackKind::Audio,
                name: "Audio".into(),
                ..StudioTrack::default()
            };
            for (index, (start, duration)) in segments.iter().enumerate() {
                let mut clip = audio_clip(
                    &format!("seg{index}"),
                    &asset_id,
                    *start,
                    *duration,
                );
                clip.source_start = *start;
                clip.source_span = *duration;
                clip.volume = 1.0;
                clip.normalize = false;
                clip.ducking = false;
                clip.fade_in = 0.0;
                clip.fade_out = 0.0;
                clip.crossfade = 0.0;
                clip.transition = StudioTransition::None;
                track.clips.push(clip);
            }
            let mut project = base_project(id, 640, 360, 30);
            project.assets = assets.clone();
            project.tracks.push(track);
            normalize_project(&mut project);
            project
        };
        let reference = project_for("split-audio-reference", &[(0.0, 2.002)]);
        // 0.5 ms = 24 samples at 48 kHz. The integer-ms `adelay` path rounds
        // 0.5005s -> 500ms (-24 samples), 1.0010s -> 1001ms and 1.5015s ->
        // 1502ms (+24 samples), leaving one 24-sample overlap and two
        // 24-sample gaps at the seams.
        let segments = [
            (0.0, 0.5005),
            (0.5005, 0.5005),
            (1.0010, 0.5005),
            (1.5015, 0.5005),
        ];
        let split = project_for("split-audio-split", &segments);

        let make_request = |project: StudioProject, name: &str| {
            let destination = outputs.join(format!("{name}.mp4"));
            let request = StudioRenderRequest {
                project,
                preset: "local".into(),
                codec: StudioCodec::H264,
                width: 640,
                height: 360,
                fps: 30,
                cap_mb: None,
                bitrate_kbps: 2_000,
                destination: Some(destination.to_string_lossy().into_owned()),
            };
            (destination, request)
        };
        let (reference_destination, reference_request) = make_request(reference, "reference");
        let (split_destination, split_request) = make_request(split, "split");
        let reference_result = render_core(&reference_request, &root, |_| {})
            .await
            .expect("split-audio reference render failed");
        let split_result = render_core(&split_request, &root, |_| {})
            .await
            .expect("split-audio split render failed");
        let reference_filter =
            std::fs::read_to_string(&reference_result.filter_graph_path).unwrap();
        let split_filter = std::fs::read_to_string(&split_result.filter_graph_path).unwrap();

        let reference_samples = ffmpeg_decode_stereo_f32(&reference_destination);
        let split_samples = ffmpeg_decode_stereo_f32(&split_destination);
        let reference_frames = reference_samples.len() / 2;
        let split_frames = split_samples.len() / 2;
        let common = reference_samples.len().min(split_samples.len());
        let mut max_abs_diff = 0.0_f64;
        let mut sum_sq = 0.0_f64;
        for index in 0..common {
            let delta = reference_samples[index] as f64 - split_samples[index] as f64;
            max_abs_diff = max_abs_diff.max(delta.abs());
            sum_sq += delta * delta;
        }
        let rms_diff = if common > 0 {
            (sum_sq / common as f64).sqrt()
        } else {
            f64::NAN
        };
        let global_reference_peak = reference_samples
            .iter()
            .fold(0.0_f64, |peak, sample| peak.max((*sample as f64).abs()));
        let global_split_peak = split_samples
            .iter()
            .fold(0.0_f64, |peak, sample| peak.max((*sample as f64).abs()));

        let seam_half_width = 0.0015_f64;
        let mut seam_rows = Vec::new();
        let mut max_seam_peak_delta_db = 0.0_f64;
        let mut max_seam_rms_diff = 0.0_f64;
        for seam in [0.5005_f64, 1.0010, 1.5015] {
            let reference_peak = stereo_window_peak(&reference_samples, seam, seam_half_width);
            let split_peak = stereo_window_peak(&split_samples, seam, seam_half_width);
            let peak_delta_db =
                (linear_to_db(split_peak) - linear_to_db(reference_peak)).abs();
            let seam_rms =
                stereo_window_rms_diff(&reference_samples, &split_samples, seam, seam_half_width);
            max_seam_peak_delta_db = max_seam_peak_delta_db.max(peak_delta_db);
            max_seam_rms_diff = max_seam_rms_diff.max(seam_rms);
            seam_rows.push(serde_json::json!({
                "time": seam,
                "referencePeak": reference_peak,
                "splitPeak": split_peak,
                "referencePeakDb": linear_to_db(reference_peak),
                "splitPeakDb": linear_to_db(split_peak),
                "peakDeltaDb": peak_delta_db,
                "rmsDiff": seam_rms,
            }));
        }

        let reference_probe = ffprobe_info(&reference_destination);
        let split_probe = ffprobe_info(&split_destination);
        let stream_summary = |probe: &serde_json::Value| -> serde_json::Value {
            let streams = probe["streams"].as_array().cloned().unwrap_or_default();
            let video = streams.iter().find(|stream| stream["codec_type"] == "video");
            let audio = streams.iter().find(|stream| stream["codec_type"] == "audio");
            serde_json::json!({
                "videoCodec": video.map(|stream| stream["codec_name"].clone()),
                "audioCodec": audio.map(|stream| stream["codec_name"].clone()),
                "audioChannels": audio.map(|stream| stream["channels"].clone()),
                "audioSampleRate": audio.map(|stream| stream["sample_rate"].clone()),
                "formatDuration": probe["format"]["duration"].clone(),
            })
        };
        let reference_streams = stream_summary(&reference_probe);
        let split_streams = stream_summary(&split_probe);
        let parse_duration = |probe: &serde_json::Value| -> f64 {
            probe["format"]["duration"]
                .as_str()
                .and_then(|raw| raw.parse::<f64>().ok())
                .unwrap_or(f64::NAN)
        };
        let format_duration_delta =
            (parse_duration(&reference_probe) - parse_duration(&split_probe)).abs();
        let frame_delta = (reference_frames as i64 - split_frames as i64).abs();
        let streams_match = reference_streams["videoCodec"] == "h264"
            && split_streams["videoCodec"] == "h264"
            && reference_streams["audioCodec"] == "aac"
            && split_streams["audioCodec"] == "aac"
            && format_duration_delta <= 0.005;

        let max_abs_diff_allowed = 0.02_f64;
        let rms_diff_allowed = 0.005_f64;
        let max_seam_peak_delta_allowed = 1.0_f64;
        let max_seam_rms_diff_allowed = 0.01_f64;
        let max_frame_delta_allowed = 480_i64;
        let pass = streams_match
            && max_abs_diff <= max_abs_diff_allowed
            && rms_diff <= rms_diff_allowed
            && max_seam_peak_delta_db <= max_seam_peak_delta_allowed
            && max_seam_rms_diff <= max_seam_rms_diff_allowed
            && frame_delta <= max_frame_delta_allowed;

        let split_delay_lines = split_filter
            .lines()
            .filter(|line| line.contains("adelay="))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let summary = serde_json::json!({
            "at": now_iso(),
            "purpose": "sample-exact placement of contiguous split audio clips",
            "fixture": {
                "path": source.to_string_lossy(),
                "toneHz": 2000.0,
                "amplitude": 0.3,
                "sampleRate": 48000,
                "channels": 2,
            },
            "segments": segments.iter().enumerate().map(|(index, (start, duration))| {
                serde_json::json!({
                    "id": format!("seg{index}"),
                    "timelineStart": start,
                    "duration": duration,
                    "startSamples": (start * 48000.0).round() as u64,
                    "startMs": start * 1000.0,
                    "roundedDelayMs": (start * 1000.0).round() as u64,
                })
            }).collect::<Vec<_>>(),
            "graph": {
                "referenceDelays": reference_filter
                    .lines()
                    .filter(|line| line.contains("adelay="))
                    .collect::<Vec<_>>(),
                "splitDelays": split_delay_lines,
            },
            "streams": {
                "reference": reference_streams,
                "split": split_streams,
                "formatDurationDelta": format_duration_delta,
                "decodedFrames": {
                    "reference": reference_frames,
                    "split": split_frames,
                    "delta": frame_delta,
                },
                "match": streams_match,
            },
            "measurement": {
                "maxAbsDiff": max_abs_diff,
                "rmsDiff": rms_diff,
                "globalReferencePeak": global_reference_peak,
                "globalSplitPeak": global_split_peak,
                "globalReferencePeakDb": linear_to_db(global_reference_peak),
                "globalSplitPeakDb": linear_to_db(global_split_peak),
                "globalPeakDeltaDb": (linear_to_db(global_split_peak) - linear_to_db(global_reference_peak)).abs(),
                "seamWindowHalfWidth": seam_half_width,
                "seams": seam_rows,
                "maxSeamPeakDeltaDb": max_seam_peak_delta_db,
                "maxSeamRmsDiff": max_seam_rms_diff,
                "referenceAudioTrim": reference_result.audio_trim,
                "splitAudioTrim": split_result.audio_trim,
            },
            "tolerances": {
                "maxAbsDiff": max_abs_diff_allowed,
                "rmsDiff": rms_diff_allowed,
                "maxSeamPeakDeltaDb": max_seam_peak_delta_allowed,
                "maxSeamRmsDiff": max_seam_rms_diff_allowed,
                "maxFrameDelta": max_frame_delta_allowed,
                "maxFormatDurationDelta": 0.005,
            },
            "pass": pass,
        });

        if let Ok(tag) = std::env::var("FULLMOON_STUDIO_EVIDENCE_TAG") {
            let evidence = evidence_dir().join("split-audio-delay").join(tag);
            std::fs::create_dir_all(&evidence).unwrap();
            std::fs::copy(&reference_destination, evidence.join("reference.mp4")).unwrap();
            std::fs::copy(&split_destination, evidence.join("split.mp4")).unwrap();
            std::fs::copy(&source, evidence.join("tone-2k.wav")).unwrap();
            std::fs::write(evidence.join("reference.filter.txt"), &reference_filter).unwrap();
            std::fs::write(evidence.join("split.filter.txt"), &split_filter).unwrap();
            std::fs::write(
                evidence.join("reference.ffprobe.json"),
                serde_json::to_vec_pretty(&reference_probe).unwrap(),
            )
            .unwrap();
            std::fs::write(
                evidence.join("split.ffprobe.json"),
                serde_json::to_vec_pretty(&split_probe).unwrap(),
            )
            .unwrap();
            std::fs::write(
                evidence.join("reference.render-result.json"),
                serde_json::to_vec_pretty(&reference_result).unwrap(),
            )
            .unwrap();
            std::fs::write(
                evidence.join("split.render-result.json"),
                serde_json::to_vec_pretty(&split_result).unwrap(),
            )
            .unwrap();
            std::fs::write(
                evidence.join("summary.json"),
                serde_json::to_vec_pretty(&summary).unwrap(),
            )
            .unwrap();
        }
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&fixtures);
        let _ = std::fs::remove_dir_all(&outputs);

        eprintln!(
            "split audio delay regression: maxAbsDiff={:.4} rmsDiff={:.5} maxSeamPeakDeltaDb={:.2} maxSeamRmsDiff={:.5} frameDelta={} referencePeak={:.2}dB splitPeak={:.2}dB",
            max_abs_diff,
            rms_diff,
            max_seam_peak_delta_db,
            max_seam_rms_diff,
            frame_delta,
            linear_to_db(global_reference_peak),
            linear_to_db(global_split_peak)
        );
        assert!(
            pass,
            "split audio seams diverged from the unsplit reference:\n{}",
            serde_json::to_string_pretty(&summary).unwrap()
        );
        // Lock the fixed graph to sample-domain delays: 0.5005s = 24024
        // samples, 1.0010s = 48048 samples, 1.5015s = 72072 samples.
        assert!(
            split_filter.contains("adelay=24024S:all=1")
                && split_filter.contains("adelay=48048S:all=1")
                && split_filter.contains("adelay=72072S:all=1"),
            "split audio graph did not use sample-accurate delays:\n{split_filter}"
        );
    }


    /// A silent recording (a video clip with no audio stream) can enter a
    /// project labelled as an audio asset: the browser importer reclassifies
    /// 0×0 video metadata to audio, and restored/legacy `.fmproj` files can
    /// carry a stale `kind`. Export must derive audio presence from the actual
    /// FFmpeg probe instead of trusting that label. Mixing such a clip with a
    /// real audio clip used to emit `[i:a]` for the silent input, so both the
    /// AAC true-peak probe and the export filter graph failed with
    /// "Stream specifier ':a' ... matches no streams".
    #[tokio::test]
    async fn silent_video_mixed_with_audio_clip_exports_full_audio_stream() {
        let root = scratch_dir("mixed-silent-root");
        let fixtures = scratch_dir("mixed-silent-fixtures");
        let outputs = scratch_dir("mixed-silent-outputs");
        std::fs::create_dir_all(&fixtures).unwrap();
        std::fs::create_dir_all(&outputs).unwrap();
        let silent = fixtures.join("silent-recording.mp4");
        let tone = fixtures.join("tone-440.wav");
        let make_fixture = |path: &Path, args: &[&str]| {
            let output = std::process::Command::new("ffmpeg")
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-nostdin",
                    "-y",
                    "-threads",
                    "1",
                    "-filter_threads",
                    "1",
                ])
                .args(args)
                .arg(path)
                .output()
                .expect("fixture ffmpeg failed to start");
            assert!(
                output.status.success(),
                "fixture {} failed: {}",
                path.display(),
                String::from_utf8_lossy(&output.stderr)
            );
        };
        make_fixture(
            &silent,
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=320x320:r=30:d=2",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
            ],
        );
        make_fixture(
            &tone,
            &[
                "-f",
                "lavfi",
                "-i",
                "aevalsrc=exprs='0.3*sin(2*PI*440*t)|0.3*sin(2*PI*440*t)':s=48000:d=2",
                "-c:a",
                "pcm_s16le",
                "-ar",
                "48000",
                "-ac",
                "2",
            ],
        );

        let assets = imported_assets(&root, &fixtures, &["silent-recording.mp4", "tone-440.wav"]).await;
        let silent_asset = asset_by_name(&assets, "silent-recording.mp4").clone();
        let tone_asset = asset_by_name(&assets, "tone-440.wav").clone();
        assert!(!silent_asset.has_audio, "silent fixture must have no audio stream");

        // What the exporter learns when the file is probed through a stale
        // `kind: audio` label (pre-fix this reports has_audio = true).
        let settings = clips::load_settings().await;
        let forced_probe = probe_media(&settings, &silent, StudioAssetKind::Audio).await;
        let (forced_kind, forced_has_audio, forced_error) = match &forced_probe {
            Ok(probe) => (
                Some(format!("{:?}", probe.kind).to_lowercase()),
                Some(probe.has_audio),
                None,
            ),
            Err(error) => (None, None, Some(error.to_string())),
        };
        let probe_reports_silent_video = matches!(
            &forced_probe,
            Ok(probe) if probe.kind == StudioAssetKind::Video && !probe.has_audio
        );

        // Stale project metadata: the silent recording is labelled audio with
        // has_audio = true, exactly like a restored pre-fix project.
        let mut stale_assets = assets.clone();
        for asset in &mut stale_assets {
            if asset.id == silent_asset.id {
                asset.kind = StudioAssetKind::Audio;
                asset.has_audio = true;
            }
        }
        let clip = |id: &str, kind: StudioClipKind, asset: &str, start: f64, duration: f64| StudioClip {
            id: id.into(),
            kind,
            asset_id: Some(asset.into()),
            name: id.into(),
            start,
            duration,
            source_start: 0.0,
            source_span: duration,
            volume: 1.0,
            ..StudioClip::default()
        };
        let track = |id: &str, kind: StudioTrackKind, clips: Vec<StudioClip>| StudioTrack {
            id: id.into(),
            kind,
            name: id.into(),
            clips,
            ..StudioTrack::default()
        };

        // Case A: the silent recording sits on the video track while the music
        // clip sits on the audio track (2.0s silent picture, 2.0s tone).
        let mut project_a = base_project("mixed-silent-video-track", 320, 320, 30);
        project_a.assets = stale_assets.clone();
        project_a.tracks = vec![
            track(
                "video",
                StudioTrackKind::Video,
                vec![clip(
                    "silent",
                    StudioClipKind::Media,
                    &silent_asset.id,
                    0.0,
                    2.0,
                )],
            ),
            track(
                "audio",
                StudioTrackKind::Audio,
                vec![clip(
                    "tone",
                    StudioClipKind::Audio,
                    &tone_asset.id,
                    2.0,
                    2.0,
                )],
            ),
        ];
        normalize_project(&mut project_a);

        // Case B: the silent recording was dropped on the audio track next to
        // the music clip (legacy media-on-audio-track shape).
        let mut project_b = base_project("mixed-silent-audio-track", 320, 320, 30);
        project_b.assets = stale_assets;
        project_b.tracks = vec![track(
            "audio",
            StudioTrackKind::Audio,
            vec![
                clip(
                    "silent-on-audio",
                    StudioClipKind::Audio,
                    &silent_asset.id,
                    0.0,
                    2.0,
                ),
                clip("tone", StudioClipKind::Audio, &tone_asset.id, 2.0, 2.0),
            ],
        )];
        normalize_project(&mut project_b);

        let request = |project: StudioProject, name: &str| {
            let destination = outputs.join(format!("{name}.mp4"));
            let request = StudioRenderRequest {
                project,
                preset: "local".into(),
                codec: StudioCodec::H264,
                width: 320,
                height: 320,
                fps: 30,
                cap_mb: None,
                bitrate_kbps: 600,
                destination: Some(destination.to_string_lossy().into_owned()),
            };
            (destination, request)
        };
        let (dest_a, req_a) = request(project_a, "mixed-video-track");
        let (dest_b, req_b) = request(project_b, "mixed-audio-track");
        let resolved_a = resolve_project_media(&root, &req_a.project, &settings).await;
        let silent_resolved = resolved_a
            .as_ref()
            .ok()
            .and_then(|map| map.get(&silent_asset.id))
            .map(|asset| {
                serde_json::json!({
                    "kind": format!("{:?}", asset.kind).to_lowercase(),
                    "hasAudio": asset.has_audio,
                })
            });
        let result_a = render_core(&req_a, &root, |_| {}).await;
        let result_b = render_core(&req_b, &root, |_| {}).await;

        let expected_total = 4.0_f64;
        fn inspect_case(
            name: &str,
            result: &Result<StudioRenderResult>,
            destination: &Path,
            expected_total: f64,
            expected_audio_refs: &[&str],
            forbidden_audio_refs: &[&str],
        ) -> (serde_json::Value, bool) {
            let Ok(rendered) = result else {
                return (
                    serde_json::json!({
                        "case": name,
                        "pass": false,
                        "error": result.as_ref().err().map(|error| error.to_string()),
                    }),
                    false,
                );
            };
            let probe = ffprobe_info(destination);
            let streams = probe["streams"].as_array().cloned().unwrap_or_default();
            let video = streams.iter().find(|stream| stream["codec_type"] == "video");
            let audio = streams.iter().find(|stream| stream["codec_type"] == "audio");
            let parse_seconds = |value: &serde_json::Value| {
                value
                    .as_str()
                    .and_then(|raw| raw.parse::<f64>().ok())
                    .unwrap_or(f64::NAN)
            };
            let video_duration = video.map(|stream| parse_seconds(&stream["duration"]));
            let audio_duration = audio.map(|stream| parse_seconds(&stream["duration"]));
            let video_codec = video.and_then(|stream| stream["codec_name"].as_str()).unwrap_or("");
            let audio_codec = audio.and_then(|stream| stream["codec_name"].as_str()).unwrap_or("");
            let audio_channels = audio.and_then(|stream| stream["channels"].as_u64());
            let audio_sample_rate = audio
                .and_then(|stream| stream["sample_rate"].as_str())
                .unwrap_or("");
            let graph = std::fs::read_to_string(&rendered.filter_graph_path).unwrap_or_default();
            let graph_audio_refs = (0..4)
                .map(|index| format!("[{index}:a]"))
                .filter(|token| graph.contains(token.as_str()))
                .collect::<Vec<_>>();
            let samples = ffmpeg_decode_stereo_f32(destination);
            let decoded_frames = samples.len() / 2;
            let silent_window_peak = stereo_window_peak(&samples, 1.0, 0.45);
            let tone_window_peak = stereo_window_peak(&samples, 3.0, 0.45);
            let video_ok = video_duration.is_some_and(|d| (d - expected_total).abs() <= 0.12);
            let audio_ok = audio_duration.is_some_and(|d| (d - expected_total).abs() <= 0.12);
            let streams_ok = video_codec == "h264"
                && audio_codec == "aac"
                && audio_channels == Some(2)
                && audio_sample_rate == "48000";
            let graph_ok = expected_audio_refs
                .iter()
                .all(|token| graph.contains(token))
                && forbidden_audio_refs
                    .iter()
                    .all(|token| !graph.contains(token));
            let audio_windows_ok = silent_window_peak <= 0.005 && tone_window_peak >= 0.05;
            let pass = video_ok && audio_ok && streams_ok && graph_ok && audio_windows_ok;
            (
                serde_json::json!({
                    "case": name,
                    "pass": pass,
                    "videoCodec": video_codec,
                    "audioCodec": audio_codec,
                    "audioChannels": audio_channels,
                    "audioSampleRate": audio_sample_rate,
                    "videoDuration": video_duration,
                    "audioDuration": audio_duration,
                    "decodedAudioFrames": decoded_frames,
                    "silentWindowPeak": silent_window_peak,
                    "silentWindowPeakDb": linear_to_db(silent_window_peak),
                    "toneWindowPeak": tone_window_peak,
                    "toneWindowPeakDb": linear_to_db(tone_window_peak),
                    "graphAudioRefs": graph_audio_refs,
                    "expectedAudioRefs": expected_audio_refs,
                    "forbiddenAudioRefs": forbidden_audio_refs,
                    "audioTrim": rendered.audio_trim,
                    "checks": {
                        "videoDuration": video_ok,
                        "audioDuration": audio_ok,
                        "streams": streams_ok,
                        "graph": graph_ok,
                        "audioWindows": audio_windows_ok,
                    },
                    "error": serde_json::Value::Null,
                }),
                pass,
            )
        }

        // Case A keeps the silent input for its picture, so the tone is input
        // 1 and `[0:a]` must never be referenced. Case B skips the silent
        // audio-track clip entirely, so the tone becomes input 0 and `[1:a]`
        // must not exist.
        let (case_a, pass_a) = inspect_case(
            "video-track-silent",
            &result_a,
            &dest_a,
            expected_total,
            &["[1:a]"],
            &["[0:a]"],
        );
        let (case_b, pass_b) = inspect_case(
            "audio-track-silent",
            &result_b,
            &dest_b,
            expected_total,
            &["[0:a]"],
            &["[1:a]"],
        );
        let pass = probe_reports_silent_video && pass_a && pass_b;
        let summary = serde_json::json!({
            "at": now_iso(),
            "purpose": "silent recording (no audio stream) mixed with an audio-bearing clip must export a full-length audio stream",
            "fixture": {
                "silentRecording": "silent-recording.mp4",
                "tone": "tone-440.wav",
                "silentDurationSec": 2.0,
                "toneDurationSec": 2.0,
                "expectedTimelineSec": expected_total,
            },
            "staleAssetProbe": {
                "declaredKind": "audio",
                "kind": forced_kind,
                "hasAudio": forced_has_audio,
                "reportsSilentVideo": probe_reports_silent_video,
                "error": forced_error,
            },
            "resolvedSilentAsset": silent_resolved,
            "cases": [case_a, case_b],
            "pass": pass,
        });

        if let Ok(tag) = std::env::var("FULLMOON_STUDIO_EVIDENCE_TAG") {
            let evidence = evidence_dir().join("mixed-silent-audio").join(tag);
            std::fs::create_dir_all(&evidence).unwrap();
            std::fs::write(
                evidence.join("summary.json"),
                serde_json::to_vec_pretty(&summary).unwrap(),
            )
            .unwrap();
            for (name, destination, result, request) in [
                ("video-track-silent", &dest_a, &result_a, &req_a),
                ("audio-track-silent", &dest_b, &result_b, &req_b),
            ] {
                match result {
                    Ok(rendered) => {
                        if destination.is_file() {
                            std::fs::copy(destination, evidence.join(format!("{name}.mp4"))).unwrap();
                            std::fs::write(
                                evidence.join(format!("{name}.ffprobe.json")),
                                serde_json::to_vec_pretty(&ffprobe_info(destination)).unwrap(),
                            )
                            .unwrap();
                        }
                        std::fs::write(
                            evidence.join(format!("{name}.render-result.json")),
                            serde_json::to_vec_pretty(rendered).unwrap(),
                        )
                        .unwrap();
                        if let Ok(graph) = std::fs::read_to_string(&rendered.filter_graph_path) {
                            std::fs::write(evidence.join(format!("{name}.filter.txt")), graph).unwrap();
                        }
                    }
                    Err(error) => {
                        std::fs::write(evidence.join(format!("{name}.error.txt")), error.to_string())
                            .unwrap();
                        // Capture the audio-only probes graph that the failing
                        // AAC true-peak pass tried to bind.
                        if let Ok(resolved) =
                            resolve_project_media(&root, &request.project, &settings).await
                        {
                            if let Ok(plan) = build_render_plan_with_audio(
                                &request.project,
                                &resolved,
                                &outputs,
                                320,
                                320,
                                30,
                                expected_total,
                                true,
                                1.0,
                            ) {
                                std::fs::write(
                                    evidence.join(format!("{name}.probe-filter.txt")),
                                    plan.script,
                                )
                                .unwrap();
                            }
                        }
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&fixtures);
        let _ = std::fs::remove_dir_all(&outputs);

        eprintln!(
            "mixed silent recording export: probeSilent={probe_reports_silent_video} caseA={pass_a} caseB={pass_b} pass={pass}"
        );
        assert!(
            pass,
            "silent recording mixed with an audio clip failed to export:\n{}",
            serde_json::to_string_pretty(&summary).unwrap()
        );
    }

    /// Trimming the head of a clip into its tail freeze leaves a freeze-only
    /// clip (`sourceSpan = 0`, `sourceStart` at the source end). Export must
    /// keep holding the last decodable source frame regardless of frame rate.
    /// For <20 fps sources the 50 ms end guard was rounded up onto or past the
    /// last frame, so the input seek landed beyond EOF and FFmpeg rendered only
    /// the dark canvas instead of the frozen picture.
    #[tokio::test]
    async fn freeze_only_head_trim_keeps_held_frame_for_low_fps_sources() {
        let root = scratch_dir("freeze-eof-root");
        let fixtures = scratch_dir("freeze-eof-fixtures");
        let outputs = scratch_dir("freeze-eof-outputs");
        std::fs::create_dir_all(&fixtures).unwrap();
        std::fs::create_dir_all(&outputs).unwrap();
        let source = fixtures.join("freeze-eof-15fps.mp4");
        // 2 s at 15 fps: red for the first second, green for the last. The
        // final decodable frame (1.9333 s) is green; the timeline canvas is
        // dark navy, so a missing layer cannot pass as a held frame.
        let fixture = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-f",
                "lavfi",
                "-i",
                "color=c=red:s=640x360:r=15:d=2,hue=h='mod(floor(t),3)*120'",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=2",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-shortest",
            ])
            .arg(&source)
            .output()
            .expect("freeze fixture ffmpeg failed to start");
        assert!(
            fixture.status.success(),
            "could not create freeze fixture: {}",
            String::from_utf8_lossy(&fixture.stderr)
        );

        let assets = imported_assets(&root, &fixtures, &["freeze-eof-15fps.mp4"]).await;
        let asset = asset_by_name(&assets, "freeze-eof-15fps.mp4").clone();
        assert!(
            (asset.fps - 15.0).abs() < 0.5,
            "fixture must be 15 fps, got {}",
            asset.fps
        );
        let frame_count = ((asset.duration_sec * asset.fps) + 1e-3).floor().max(1.0);
        let last_frame_time = ((frame_count - 1.0) / asset.fps).max(0.0);
        let sample_at = (last_frame_time - 0.001).max(0.0);
        let expected_rgb = rgb_at_from_mp4(&source, &format!("{sample_at:.4}"), 320, 180);

        // Exact state produced by trimClip(project, id, "start", ...) 2 s into
        // a tail freeze: the head trim consumed the remaining source frames,
        // sourceStart stops at the real source end, and the remaining clip is
        // one continuous freeze hold.
        let clip = StudioClip {
            id: "hold".into(),
            kind: StudioClipKind::Media,
            asset_id: Some(asset.id.clone()),
            name: "hold".into(),
            start: 0.0,
            duration: 1.5,
            source_start: asset.duration_sec,
            source_span: 0.0,
            freeze: 1.5,
            volume: 1.0,
            ..StudioClip::default()
        };
        let mut project = base_project("freeze-eof", 640, 360, 30);
        project.assets = assets;
        project.tracks.push(StudioTrack {
            id: "video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        });
        normalize_project(&mut project);
        // Use the production resolver (ffprobe -> MediaProbe -> ResolvedMedia)
        // so the recorded seek matches the graph `render_core()` builds.
        let settings = clips::load_settings().await;
        let resolved_map = resolve_project_media(&root, &project, &settings)
            .await
            .expect("freeze fixture must resolve");
        let resolved_clip = &project
            .tracks
            .iter()
            .find(|track| track.id == "video")
            .unwrap()
            .clips[0];
        let planned_input_start =
            render_clip_timing(resolved_clip, resolved_map.get(&asset.id).unwrap()).input_start();
        let destination = outputs.join("freeze-eof.mp4");
        let request = StudioRenderRequest {
            project,
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 1500,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let render = render_core(&request, &root, |_| {}).await;

        let mut summary = serde_json::json!({
            "at": now_iso(),
            "purpose": "head-trimmed tail freeze must hold the last decodable source frame at low fps",
            "clip": {
                "sourceStart": asset.duration_sec,
                "sourceSpan": 0.0,
                "freeze": 1.5,
                "duration": 1.5,
            },
            "fixture": {
                "file": "freeze-eof-15fps.mp4",
                "fps": asset.fps,
                "durationSec": asset.duration_sec,
                "frameCount": frame_count,
                "lastFrameTime": last_frame_time,
                "expectedRgb": expected_rgb,
                "canvasRgb": [7, 11, 26],
                "sha256": sha256_file(&source),
            },
            "plannedInputStart": planned_input_start,
            "pass": false,
        });

        let mut pass = false;
        if let Ok(rendered) = &render {
            let graph = std::fs::read_to_string(&rendered.filter_graph_path).unwrap_or_default();
            let probe = ffprobe_info(&destination);
            let streams = probe["streams"].as_array().cloned().unwrap_or_default();
            let video = streams.iter().find(|stream| stream["codec_type"] == "video");
            let audio = streams.iter().find(|stream| stream["codec_type"] == "audio");
            let parse_seconds = |value: &serde_json::Value| {
                value
                    .as_str()
                    .and_then(|raw| raw.parse::<f64>().ok())
                    .unwrap_or(f64::NAN)
            };
            let video_duration = video.map(|stream| parse_seconds(&stream["duration"]));
            let audio_duration = audio.map(|stream| parse_seconds(&stream["duration"]));
            let video_codec = video.and_then(|stream| stream["codec_name"].as_str()).unwrap_or("");
            let audio_codec = audio.and_then(|stream| stream["codec_name"].as_str()).unwrap_or("");
            let audio_channels = audio.and_then(|stream| stream["channels"].as_u64());
            let audio_sample_rate = audio
                .and_then(|stream| stream["sample_rate"].as_str())
                .unwrap_or("");
            let rgb_at_025 = rgb_at_from_mp4(&destination, "0.25", 320, 180);
            let rgb_at_100 = rgb_at_from_mp4(&destination, "1.00", 320, 180);
            let audio_peak_db = ffmpeg_decoded_peak_db(&destination);
            let near_expected = |rgb: [u8; 3]| {
                rgb.iter()
                    .zip(expected_rgb.iter())
                    .all(|(a, b)| (*a as i32 - *b as i32).abs() <= 24)
            };
            let not_canvas = |rgb: [u8; 3]| {
                (rgb[0] as i32 - 6).abs() > 12
                    || (rgb[1] as i32 - 10).abs() > 12
                    || (rgb[2] as i32 - 25).abs() > 12
            };
            let graph_freezes = graph.contains("trim=end_frame=1")
                && graph.contains("tpad=stop_mode=clone");
            let graph_silence = graph.contains("anullsrc=");
            let streams_ok = video_codec == "h264"
                && audio_codec == "aac"
                && audio_channels == Some(2)
                && audio_sample_rate == "48000";
            let durations_ok = video_duration.is_some_and(|d| (d - 1.5).abs() <= 0.12)
                && audio_duration.is_some_and(|d| (d - 1.5).abs() <= 0.12);
            let frame_ok = near_expected(rgb_at_025)
                && near_expected(rgb_at_100)
                && not_canvas(rgb_at_025)
                && not_canvas(rgb_at_100);
            let audio_silent = audio_peak_db <= -60.0;
            pass = graph_freezes
                && graph_silence
                && streams_ok
                && durations_ok
                && frame_ok
                && audio_silent;
            summary["pass"] = serde_json::json!(pass);
            summary["render"] = serde_json::json!({
                "videoCodec": video_codec,
                "audioCodec": audio_codec,
                "audioChannels": audio_channels,
                "audioSampleRate": audio_sample_rate,
                "videoDuration": video_duration,
                "audioDuration": audio_duration,
                "rgbAt025": rgb_at_025,
                "rgbAt100": rgb_at_100,
                "audioPeakDb": audio_peak_db,
                "audioTrim": rendered.audio_trim,
                "graphFreezes": graph_freezes,
                "graphSilence": graph_silence,
                "outputSha256": sha256_file(&destination),
                "checks": {
                    "streams": streams_ok,
                    "durations": durations_ok,
                    "frames": frame_ok,
                    "audioSilent": audio_silent,
                },
            });
            summary["filterGraphSha256"] =
                serde_json::json!(sha256_file(Path::new(&rendered.filter_graph_path)));
        } else {
            summary["error"] = serde_json::json!(render.as_ref().err().map(|e| e.to_string()));
        }

        if let Ok(tag) = std::env::var("FULLMOON_STUDIO_EVIDENCE_TAG") {
            let evidence = evidence_dir().join("freeze-eof-tail-trim").join(tag);
            std::fs::create_dir_all(&evidence).unwrap();
            std::fs::write(
                evidence.join("summary.json"),
                serde_json::to_vec_pretty(&summary).unwrap(),
            )
            .unwrap();
            if let Ok(rendered) = &render {
                let _ = std::fs::copy(&rendered.filter_graph_path, evidence.join("filter.txt"));
                let _ = std::fs::write(
                    evidence.join("source.ffprobe.json"),
                    serde_json::to_vec_pretty(&ffprobe_info(&source)).unwrap(),
                );
                if destination.is_file() {
                    let _ = std::fs::copy(&destination, evidence.join("freeze-eof.mp4"));
                    let _ = std::fs::write(
                        evidence.join("output.ffprobe.json"),
                        serde_json::to_vec_pretty(&ffprobe_info(&destination)).unwrap(),
                    );
                }
                let _ = std::fs::write(
                    evidence.join("render-result.json"),
                    serde_json::to_vec_pretty(rendered).unwrap(),
                );
            }
        }
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&fixtures);
        let _ = std::fs::remove_dir_all(&outputs);
        eprintln!(
            "freeze-only low-fps export: plannedInputStart={planned_input_start:.4} lastFrame={last_frame_time:.4} pass={pass}"
        );
        assert!(
            pass,
            "freeze-only clip lost its held frame:\n{}",
            serde_json::to_string_pretty(&summary).unwrap()
        );
    }

    /// A container can report a longer duration than its video stream when
    /// the audio track runs past the final video frame (common with recorder
    /// tails). Media clips use the container duration, so export must clone
    /// the last video frame across that audio-only tail instead of ending the
    /// layer early and exposing the dark canvas.
    #[tokio::test]
    async fn audio_overhang_media_clip_holds_last_video_frame() {
        let root = scratch_dir("audio-overhang-root");
        let fixtures = scratch_dir("audio-overhang-fixtures");
        let outputs = scratch_dir("audio-overhang-outputs");
        std::fs::create_dir_all(&fixtures).unwrap();
        std::fs::create_dir_all(&outputs).unwrap();
        let source = fixtures.join("audio-overhang.mp4");
        let fixture = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-f",
                "lavfi",
                "-i",
                "color=c=0x00FF00:s=640x360:r=30:d=2,format=yuv420p",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=2.1",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-ar",
                "48000",
                "-ac",
                "2",
            ])
            .arg(&source)
            .output()
            .expect("audio-overhang fixture ffmpeg failed to start");
        assert!(
            fixture.status.success(),
            "could not create audio-overhang fixture: {}",
            String::from_utf8_lossy(&fixture.stderr)
        );

        let fixture_probe = ffprobe_info(&source);
        let parse_seconds = |value: &serde_json::Value| {
            value
                .as_str()
                .and_then(|raw| raw.parse::<f64>().ok())
        };
        let fixture_streams = fixture_probe["streams"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let fixture_video = fixture_streams
            .iter()
            .find(|stream| stream["codec_type"] == "video")
            .expect("fixture has no video stream");
        let fixture_audio = fixture_streams
            .iter()
            .find(|stream| stream["codec_type"] == "audio")
            .expect("fixture has no audio stream");
        let fixture_video_duration = parse_seconds(&fixture_video["duration"])
            .expect("fixture video stream has no duration");
        let fixture_audio_duration = parse_seconds(&fixture_audio["duration"])
            .expect("fixture audio stream has no duration");
        assert!(
            (fixture_video_duration - 2.0).abs() <= 0.02,
            "fixture video must end at 2.0s, got {fixture_video_duration}"
        );
        assert!(
            (fixture_audio_duration - 2.1).abs() <= 0.02,
            "fixture audio must outlive video by 0.1s, got {fixture_audio_duration}"
        );

        let assets = imported_assets(&root, &fixtures, &["audio-overhang.mp4"]).await;
        let asset = asset_by_name(&assets, "audio-overhang.mp4").clone();
        assert!(
            (asset.fps - 30.0).abs() < 0.5,
            "fixture must be 30 fps, got {}",
            asset.fps
        );
        let mut clip = video_clip("overhang", Some(&asset.id), 0.0, asset.duration_sec);
        clip.source_start = 0.0;
        clip.source_span = asset.duration_sec;
        clip.volume = 1.0;
        let mut project = base_project("audio-overhang", 640, 360, 30);
        project.assets = assets;
        project.tracks.push(StudioTrack {
            id: "video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        });
        normalize_project(&mut project);

        // Use the production resolver (ffprobe -> MediaProbe -> ResolvedMedia)
        // so container and video-stream durations match the export graph.
        let settings = clips::load_settings().await;
        let resolved_map = resolve_project_media(&root, &project, &settings)
            .await
            .expect("audio-overhang fixture must resolve");
        let resolved = resolved_map.get(&asset.id).unwrap();
        let resolved_clip = &project.tracks[0].clips[0];
        let planned_input_start = render_clip_timing(resolved_clip, resolved).input_start();
        let clip_summary = serde_json::json!({
            "sourceStart": resolved_clip.source_start,
            "sourceSpan": resolved_clip.source_span,
            "duration": resolved_clip.duration,
            "speed": resolved_clip.speed,
            "freeze": resolved_clip.freeze,
        });
        let expected_rgb = rgb_at_from_mp4(&source, "1.95", 320, 180);
        let destination = outputs.join("audio-overhang.mp4");
        let request = StudioRenderRequest {
            project,
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 1500,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let started = Instant::now();
        let render = render_core(&request, &root, |_| {}).await;
        let render_wall_ms = started.elapsed().as_secs_f64() * 1000.0;

        let mut summary = serde_json::json!({
            "at": now_iso(),
            "purpose": "media clips whose audio track outlives the video stream must hold the last decodable video frame instead of exposing canvas",
            "clip": clip_summary,
            "fixture": {
                "file": "audio-overhang.mp4",
                "fps": asset.fps,
                "containerDurationSec": resolved.duration_sec,
                "videoDurationSec": resolved.video_duration_sec,
                "videoStreamDurationSec": fixture_video_duration,
                "audioStreamDurationSec": fixture_audio_duration,
                "expectedRgb": expected_rgb,
                "canvasRgb": [7, 11, 26],
                "sha256": sha256_file(&source),
            },
            "plannedInputStart": planned_input_start,
            "renderWallMs": render_wall_ms,
            "pass": false,
        });

        let mut pass = false;
        if let Ok(rendered) = &render {
            let graph = std::fs::read_to_string(&rendered.filter_graph_path).unwrap_or_default();
            let probe = ffprobe_info(&destination);
            let streams = probe["streams"].as_array().cloned().unwrap_or_default();
            let video = streams.iter().find(|stream| stream["codec_type"] == "video");
            let audio = streams.iter().find(|stream| stream["codec_type"] == "audio");
            let video_duration = video.and_then(|stream| parse_seconds(&stream["duration"]));
            let audio_duration = audio.and_then(|stream| parse_seconds(&stream["duration"]));
            let video_frames = video
                .and_then(|stream| stream["nb_frames"].as_str())
                .and_then(|raw| raw.parse::<u64>().ok());
            let video_codec = video
                .and_then(|stream| stream["codec_name"].as_str())
                .unwrap_or("");
            let audio_codec = audio
                .and_then(|stream| stream["codec_name"].as_str())
                .unwrap_or("");
            let audio_channels = audio.and_then(|stream| stream["channels"].as_u64());
            let audio_sample_rate = audio
                .and_then(|stream| stream["sample_rate"].as_str())
                .unwrap_or("");
            let rgb_at_195 = try_rgb_at_from_mp4(&destination, "1.95", 320, 180).ok();
            let rgb_at_202 = try_rgb_at_from_mp4(&destination, "2.02", 320, 180).ok();
            let rgb_at_205 = try_rgb_at_from_mp4(&destination, "2.05", 320, 180).ok();
            let tail_audio_peak_db = ffmpeg_segment_peak_db(&destination, 2.0, 0.1);
            let near_expected = |rgb: [u8; 3]| {
                rgb.iter()
                    .zip(expected_rgb.iter())
                    .all(|(a, b)| (*a as i32 - *b as i32).abs() <= 24)
            };
            let not_canvas = |rgb: [u8; 3]| {
                (rgb[0] as i32 - 6).abs() > 12
                    || (rgb[1] as i32 - 10).abs() > 12
                    || (rgb[2] as i32 - 25).abs() > 12
            };
            let frame_ok = rgb_at_195.is_some_and(|rgb| near_expected(rgb) && not_canvas(rgb))
                && rgb_at_202.is_some_and(|rgb| near_expected(rgb) && not_canvas(rgb))
                && rgb_at_205.is_some_and(|rgb| near_expected(rgb) && not_canvas(rgb));
            let graph_tail_hold = graph.contains("tpad=stop_mode=clone:stop_duration=");
            let streams_ok = video_codec == "h264"
                && audio_codec == "aac"
                && audio_channels == Some(2)
                && audio_sample_rate == "48000";
            let durations_ok = video_duration
                .is_some_and(|d| (d - resolved.duration_sec).abs() <= 0.08)
                && audio_duration.is_some_and(|d| (d - resolved.duration_sec).abs() <= 0.08);
            let audio_tail_ok = tail_audio_peak_db.is_finite() && tail_audio_peak_db > -60.0;
            let expected_frames = (resolved.duration_sec * 30.0).round() as u64;
            let frame_count_ok =
                video_frames.is_some_and(|frames| frames >= expected_frames.saturating_sub(1));
            pass = frame_ok
                && graph_tail_hold
                && streams_ok
                && durations_ok
                && audio_tail_ok
                && frame_count_ok;
            summary["render"] = serde_json::json!({
                "videoCodec": video_codec,
                "audioCodec": audio_codec,
                "audioChannels": audio_channels,
                "audioSampleRate": audio_sample_rate,
                "videoDuration": video_duration,
                "audioDuration": audio_duration,
                "videoFrames": video_frames,
                "expectedFrames": expected_frames,
                "rgbAt195": rgb_at_195,
                "rgbAt202": rgb_at_202,
                "rgbAt205": rgb_at_205,
                "tailAudioPeakDb": tail_audio_peak_db.is_finite().then_some(tail_audio_peak_db),
                "renderWallMs": render_wall_ms,
                "outputSha256": sha256_file(&destination),
                "graphTailHold": graph_tail_hold,
                "checks": {
                    "streams": streams_ok,
                    "durations": durations_ok,
                    "frames": frame_ok,
                    "frameCount": frame_count_ok,
                    "audioTail": audio_tail_ok,
                    "graphTailHold": graph_tail_hold,
                },
            });
            summary["filterGraphSha256"] =
                serde_json::json!(sha256_file(Path::new(&rendered.filter_graph_path)));
        } else {
            summary["error"] = serde_json::json!(render.as_ref().err().map(|e| e.to_string()));
        }
        summary["pass"] = serde_json::json!(pass);

        if let Ok(tag) = std::env::var("FULLMOON_STUDIO_EVIDENCE_TAG") {
            let evidence = evidence_dir().join("audio-overhang-tail-hold").join(tag);
            std::fs::create_dir_all(&evidence).unwrap();
            std::fs::write(
                evidence.join("summary.json"),
                serde_json::to_vec_pretty(&summary).unwrap(),
            )
            .unwrap();
            if let Ok(rendered) = &render {
                let _ = std::fs::copy(&rendered.filter_graph_path, evidence.join("filter.txt"));
                let _ = std::fs::write(
                    evidence.join("source.ffprobe.json"),
                    serde_json::to_vec_pretty(&fixture_probe).unwrap(),
                );
                let _ = std::fs::copy(&source, evidence.join("fixture.mp4"));
                if destination.is_file() {
                    let _ = std::fs::copy(&destination, evidence.join("output.mp4"));
                    let _ = std::fs::write(
                        evidence.join("output.ffprobe.json"),
                        serde_json::to_vec_pretty(&ffprobe_info(&destination)).unwrap(),
                    );
                }
                let _ = std::fs::write(
                    evidence.join("render-result.json"),
                    serde_json::to_vec_pretty(rendered).unwrap(),
                );
            }
        }
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&fixtures);
        let _ = std::fs::remove_dir_all(&outputs);
        eprintln!(
            "audio-overhang tail hold: container={:.4}s video={:.4}s rgb202={} rgb205={} graphTailHold={} pass={}",
            resolved.duration_sec,
            resolved.video_duration_sec,
            summary["render"]["rgbAt202"],
            summary["render"]["rgbAt205"],
            summary["render"]["graphTailHold"],
            pass
        );
        assert!(
            pass,
            "audio overhang stripped the held video frame:\n{}",
            serde_json::to_string_pretty(&summary).unwrap()
        );
    }

    #[tokio::test]
    async fn multisegment_trim_speed_crossfade_keeps_av_in_sync() {
        let root = scratch_dir("av-sync-regression-root");
        let fixtures = scratch_dir("av-sync-regression-fixtures");
        let outputs = scratch_dir("av-sync-regression-outputs");
        let source = fixtures.join("av-sync-source.mp4");
        let source_filter = fixtures.join("av-sync-source.filter");
        let beep_expr = "if(lt(mod(t-0.233333,0.5),0.05),0.5*sin(2*PI*880*t),0)";
        let filter = format!(
            "color=c=black:s=640x360:r=30:d=12,drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='eq(mod(n+8,15),0)'[v];aevalsrc=exprs='{beep_expr}|{beep_expr}':s=48000:d=12[a]"
        );
        std::fs::write(&source_filter, &filter).unwrap();
        let fixture = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-filter_complex_script",
            ])
            .arg(&source_filter)
            .args([
                "-map",
                "[v]",
                "-map",
                "[a]",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-crf",
                "20",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-shortest",
            ])
            .arg(&source)
            .output()
            .expect("av-sync fixture ffmpeg failed to start");
        assert!(
            fixture.status.success(),
            "av-sync fixture generation failed: {}",
            String::from_utf8_lossy(&fixture.stderr)
        );

        let assets = imported_assets(&root, &fixtures, &["av-sync-source.mp4"]).await;
        let asset_id = assets[0].id.clone();
        let specs = [
            (0.0_f64, 0.37_f64, 2.20_f64, 1.0_f64, 0.0_f64),
            (1.80, 4.13, 2.55, 1.5, 0.0),
            (3.10, 6.61, 1.92, 0.8, 0.20),
            (5.30, 9.17, 1.875, 1.25, 0.0),
        ];
        let mut clips = Vec::new();
        for (index, (start, source_start, source_span, speed, freeze)) in specs.iter().enumerate() {
            let mut clip = video_clip(
                &format!("seg{index}"),
                Some(&asset_id),
                *start,
                source_span / speed + freeze,
            );
            clip.source_start = *source_start;
            clip.source_span = *source_span;
            clip.speed = *speed;
            clip.freeze = *freeze;
            clips.push(clip);
        }
        let mut track = StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            ..StudioTrack::default()
        };
        track.clips = clips;
        let mut project = base_project("av-sync-regression", 640, 360, 30);
        project.assets = assets;
        project.tracks.push(track);
        project.auto_crossfade = true;
        normalize_project(&mut project);

        let destination = outputs.join("av-sync-regression.mp4");
        let req = StudioRenderRequest {
            project: project.clone(),
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 2_000,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let result = render_core(&req, &root, |_| {}).await.unwrap();
        let filter_graph = std::fs::read_to_string(&result.filter_graph_path).unwrap();

        let siblings = &project.tracks[0].clips;
        let mut expected = Vec::new();
        for clip in siblings {
            let aligned = expected_frame_source_start(clip.source_start, 30.0);
            let base = clip.source_span / clip.speed;
            let (fade_in, fade_out) = clip_fades(clip, siblings);
            let mut marker = 7.0_f64 / 30.0;
            while marker < 12.0 {
                let rel = marker - aligned;
                if rel >= 0.0 && rel <= clip.source_span {
                    let local = rel / clip.speed;
                    if local <= clip.duration && local < base + 0.0001 {
                        let mut alpha = 1.0_f64;
                        if fade_in > 0.0 {
                            alpha *= (local / fade_in).clamp(0.0, 1.0);
                        }
                        if fade_out > 0.0 {
                            alpha *= ((clip.duration - local) / fade_out).clamp(0.0, 1.0);
                        }
                        if alpha >= 0.5 {
                            expected.push(serde_json::json!({
                                "clip": clip.id,
                                "sourceMarker": marker,
                                "alignedStart": aligned,
                                "expected": clip.start + local,
                                "alpha": alpha,
                            }));
                        }
                    }
                }
                marker += 0.5;
            }
        }

        let (flashes, beeps) = decode_av_markers(&destination, 30);
        let mut rows = Vec::new();
        let mut missing = 0usize;
        let mut max_av_delta = 0.0_f64;
        let mut max_audio_error = 0.0_f64;
        let mut max_flash_error = 0.0_f64;
        for item in &expected {
            let clip = item["clip"].as_str().unwrap();
            let target = item["expected"].as_f64().unwrap();
            let flash = nearest_marker(&flashes, target);
            let beep = nearest_marker(&beeps, target);
            let (av_delta, audio_error, flash_error) = match (flash, beep) {
                (Some(flash), Some(beep)) => {
                    let av_delta = (beep - flash).abs();
                    let audio_error = (beep - target).abs();
                    let flash_error = (flash - target).abs();
                    max_av_delta = max_av_delta.max(av_delta);
                    max_audio_error = max_audio_error.max(audio_error);
                    max_flash_error = max_flash_error.max(flash_error);
                    (Some(av_delta), Some(audio_error), Some(flash_error))
                }
                _ => {
                    missing += 1;
                    (None, None, None)
                }
            };
            rows.push(serde_json::json!({
                "clip": clip,
                "expected": target,
                "flash": flash,
                "beep": beep,
                "avDelta": av_delta,
                "audioError": audio_error,
                "flashError": flash_error,
                "alpha": item["alpha"],
            }));
        }

        let probe = ffprobe_info(&destination);
        let video_stream = ffprobe_video_stream(&probe);
        let audio_stream = probe["streams"]
            .as_array()
            .and_then(|streams| streams.iter().find(|stream| stream["codec_type"] == "audio"));
        let max_flash_error_allowed = 1.5 / 30.0;
        let max_audio_error_allowed = 0.015;
        let max_av_delta_allowed = 0.025;
        let summary = serde_json::json!({
            "purpose": "multi-segment trim + speed + crossfade A/V sync",
            "width": 640,
            "height": 360,
            "fps": 30,
            "specs": specs.iter().map(|(start, source_start, source_span, speed, freeze)| {
                serde_json::json!({
                    "start": start,
                    "sourceStart": source_start,
                    "sourceSpan": source_span,
                    "speed": speed,
                    "freeze": freeze,
                    "alignedStart": expected_frame_source_start(*source_start, 30.0),
                })
            }).collect::<Vec<_>>(),
            "expectedMarkers": expected.len(),
            "detectedFlashes": flashes.len(),
            "detectedBeeps": beeps.len(),
            "missing": missing,
            "maxAvDelta": max_av_delta,
            "maxAudioError": max_audio_error,
            "maxFlashError": max_flash_error,
            "maxAudioErrorAllowed": max_audio_error_allowed,
            "maxAvDeltaAllowed": max_av_delta_allowed,
            "maxFlashErrorAllowed": max_flash_error_allowed,
            "videoCodec": video_stream["codec_name"],
            "audioCodec": audio_stream.map(|stream| stream["codec_name"].clone()),
            "rows": rows,
            "pass": missing == 0
                && max_audio_error <= max_audio_error_allowed
                && max_av_delta <= max_av_delta_allowed
                && max_flash_error <= max_flash_error_allowed,
        });
        if let Ok(tag) = std::env::var("FULLMOON_STUDIO_EVIDENCE_TAG") {
            let evidence = evidence_dir().join("multisegment-av-sync").join(tag);
            std::fs::create_dir_all(&evidence).unwrap();
            std::fs::copy(&destination, evidence.join("render.mp4")).unwrap();
            std::fs::write(evidence.join("filter.txt"), &filter_graph).unwrap();
            std::fs::write(evidence.join("source.filter"), &filter).unwrap();
            std::fs::write(
                evidence.join("ffprobe.json"),
                serde_json::to_vec_pretty(&probe).unwrap(),
            )
            .unwrap();
            std::fs::write(
                evidence.join("summary.json"),
                serde_json::to_vec_pretty(&summary).unwrap(),
            )
            .unwrap();
            std::fs::write(
                evidence.join("render-result.json"),
                serde_json::to_vec_pretty(&result).unwrap(),
            )
            .unwrap();
        }

        eprintln!(
            "av-sync regression: expected={} flashes={} beeps={} missing={} maxAudioError={:.4}s maxAvDelta={:.4}s maxFlashError={:.4}s",
            expected.len(),
            flashes.len(),
            beeps.len(),
            missing,
            max_audio_error,
            max_av_delta,
            max_flash_error
        );
        assert!(expected.len() >= 8, "fixture produced too few markers");
        assert_eq!(missing, 0, "missing A/V markers: {summary}");
        assert!(
            max_audio_error <= max_audio_error_allowed,
            "audio drifted {:.4}s from the frame-aligned video in-point (allowed {:.4}s):\n{}",
            max_audio_error,
            max_audio_error_allowed,
            serde_json::to_string_pretty(&summary).unwrap()
        );
        assert!(
            max_av_delta <= max_av_delta_allowed,
            "A/V markers drifted {:.4}s apart (allowed {:.4}s):\n{}",
            max_av_delta,
            max_av_delta_allowed,
            serde_json::to_string_pretty(&summary).unwrap()
        );
        assert!(
            video_stream["codec_name"] == "h264"
                && audio_stream.map(|stream| stream["codec_name"].as_str()) == Some(Some("aac")),
            "unexpected delivery streams in ffprobe: {probe}"
        );
    }

    #[tokio::test]
    #[ignore = "runs a real FFmpeg opacity render and writes evidence"]
    async fn opacity_keyframe_ffmpeg_evidence() {
        let evidence = evidence_dir();
        std::fs::create_dir_all(&evidence).unwrap();
        let tag = std::env::var("FULLMOON_STUDIO_EVIDENCE_TAG")
            .unwrap_or_else(|_| "latest".into());
        let root = scratch_dir("opacity-keyframe-evidence");
        let fixture = root.join("white.mp4");
        let fixture_status = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-threads",
                "1",
                "-f",
                "lavfi",
                "-i",
                "color=c=white:s=640x360:r=30:d=0.5",
                "-frames:v",
                "15",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&fixture)
            .status()
            .expect("ffmpeg white fixture failed to start");
        assert!(fixture_status.success(), "could not create white fixture");

        let keyframes = vec![
            keyframe("k0", 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, StudioEasing::Linear),
            keyframe("k1", 0.5, 0.0, 0.0, 1.0, 0.0, 1.0, StudioEasing::Linear),
        ];
        let mut project = base_project("opacity_keyframe_evidence", 640, 360, 30);
        let mut clip = video_clip("fade", Some("vid"), 0.0, 0.5);
        clip.keyframes = keyframes.clone();
        project.tracks.push(StudioTrack {
            id: "video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        });
        let mut resolved = HashMap::new();
        resolved.insert(
            "vid".into(),
            ResolvedMedia {
                path: fixture.clone(),
                kind: StudioAssetKind::Video,
                fps: 30.0,
                duration_sec: 0.5,
                video_duration_sec: 0.5,
                has_audio: false,
                peak: 0.0,
            },
        );
        let job = root.join("job");
        std::fs::create_dir_all(&job).unwrap();
        let plan = build_render_plan(&project, &resolved, &job, 640, 360, 30, 0.5).unwrap();
        std::fs::write(job.join("filter.txt"), &plan.script).unwrap();
        let filter_path = evidence.join(format!("opacity-keyframe-ffmpeg-{tag}.filter.txt"));
        std::fs::write(&filter_path, &plan.script).unwrap();
        let cmd_path = evidence.join(format!("opacity-keyframe-ffmpeg-{tag}.cmd"));
        std::fs::copy(job.join("opacity-1.cmd"), &cmd_path).unwrap();

        let raw = root.join("opacity.rgb");
        let output = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-threads",
                "1",
                "-filter_threads",
                "1",
            ])
            .args(input_args(&plan.inputs, 30))
            .arg("-filter_complex_script")
            .arg(job.join("filter.txt"))
            .args([
                "-map",
                "[vout]",
                "-frames:v",
                "15",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
            ])
            .arg(&raw)
            .args(["-map", "[aout]", "-f", "null", "-"])
            .current_dir(&job)
            .output()
            .expect("ffmpeg opacity evidence render failed to start");
        assert!(
            output.status.success(),
            "ffmpeg opacity evidence render failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let bytes = std::fs::read(&raw).unwrap();
        let frame_bytes = 640 * 360 * 3;
        assert_eq!(bytes.len(), frame_bytes * 15, "expected 15 rendered frames");

        let mut samples = Vec::new();
        let mut max_channel_error = 0_i32;
        for frame in 0..15_u32 {
            let alpha = keyframe_value_at(
                &keyframes,
                |keyframe| keyframe.opacity,
                1.0,
                frame as f64 / 30.0,
            )
            .clamp(0.0, 1.0);
            let expected = [
                7.0 + (255.0 - 7.0) * alpha,
                11.0 + (255.0 - 11.0) * alpha,
                26.0 + (255.0 - 26.0) * alpha,
            ];
            let center = frame as usize * frame_bytes + (180 * 640 + 320) * 3;
            let measured = [
                bytes[center] as i32,
                bytes[center + 1] as i32,
                bytes[center + 2] as i32,
            ];
            let frame_error = expected
                .iter()
                .enumerate()
                .map(|(channel, value)| (measured[channel] as f64 - value).round().abs() as i32)
                .max()
                .unwrap_or(0);
            max_channel_error = max_channel_error.max(frame_error);
            samples.push(serde_json::json!({
                "frame": frame,
                "time": frame as f64 / 30.0,
                "previewOpacity": alpha,
                "expectedRgb": expected,
                "measuredRgb": measured,
                "maxChannelError": frame_error,
            }));
        }
        let pass = max_channel_error <= 4;
        let summary = serde_json::json!({
            "at": now_iso(),
            "tag": tag,
            "fps": 30,
            "frames": 15,
            "clipDuration": 0.5,
            "keyframes": "opacity 0->1 linear over 0.5s",
            "renderer": "ffmpeg 7.1.5 build_render_plan + sendcmd",
            "maxChannelError": max_channel_error,
            "tolerance": 4,
            "pass": pass,
            "samples": samples,
        });
        let summary_path =
            evidence.join(format!("opacity-keyframe-ffmpeg-{tag}.json"));
        std::fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
        assert!(
            pass,
            "opacity keyframe export is shifted from preview: max channel error {max_channel_error} > 4"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn r4_replaymod_first_third_person_multicam_real_ffmpeg() {
        let root = scratch_dir("r4-replaymod-multicam");
        let fixtures = root.join("fixtures");
        std::fs::create_dir_all(&fixtures).unwrap();
        let first = fixtures.join("first-person.mp4");
        let third = fixtures.join("third-person.mp4");
        for (path, source) in [
            (&first, "testsrc2=s=1280x720:r=30:d=2.5"),
            (&third, "smptebars=s=1280x720:r=30:d=2.5"),
        ] {
            let status = std::process::Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
                .arg(source)
                .args([
                    "-an",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast",
                    "-crf",
                    "30",
                    "-pix_fmt",
                    "yuv420p",
                ])
                .arg(path)
                .status()
                .expect("ffmpeg multicam fixture generation failed to start");
            assert!(status.success(), "multicam fixture generation failed");
        }

        let imported = import_media_in(
            &root,
            &[
                first.to_string_lossy().into_owned(),
                third.to_string_lossy().into_owned(),
            ],
        )
        .await
        .unwrap()
        .assets;
        assert_eq!(imported.len(), 2);
        let first_asset = asset_by_name(&imported, "first-person.mp4");
        let third_asset = asset_by_name(&imported, "third-person.mp4");

        let mut first_person = video_clip("cam-1p", Some(&first_asset.id), 0.0, 2.5);
        first_person.name = "1인칭 캠".into();
        first_person.source_span = 2.5;
        first_person.fit = StudioFit::Cover;

        let mut third_person = video_clip("cam-3p", Some(&third_asset.id), 0.0, 2.5);
        third_person.name = "3인칭 캠".into();
        third_person.source_span = 2.5;
        third_person.fit = StudioFit::Cover;
        third_person.scale = 0.34;
        third_person.pos_x = 0.64;
        third_person.pos_y = -0.64;
        third_person.opacity = 0.96;

        let mut project = StudioProject {
            id: "r4-replaymod-multicam".into(),
            name: "R4 1인칭·3인칭 멀티캠".into(),
            width: 1280,
            height: 720,
            fps: 30,
            assets: imported.clone(),
            tracks: vec![
                StudioTrack {
                    id: "track-third".into(),
                    kind: StudioTrackKind::Overlay,
                    name: "3인칭 캠".into(),
                    clips: vec![third_person],
                    ..StudioTrack::default()
                },
                StudioTrack {
                    id: "track-first".into(),
                    kind: StudioTrackKind::Video,
                    name: "1인칭 캠".into(),
                    clips: vec![first_person],
                    ..StudioTrack::default()
                },
            ],
            markers: vec![
                StudioMarker {
                    id: "bridge-m1".into(),
                    time: 0.8,
                    label: "보스 처치".into(),
                    kind: "kill".into(),
                },
                StudioMarker {
                    id: "bridge-m2".into(),
                    time: 1.9,
                    label: "마지막 클러치".into(),
                    kind: "clutch".into(),
                },
            ],
            ..StudioProject::default()
        };
        normalize_project(&mut project);

        let evidence = std::env::var_os("FULLMOON_R4_EVIDENCE").map(PathBuf::from);
        let output_dir = evidence
            .as_deref()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.join("output"));
        std::fs::create_dir_all(&output_dir).unwrap();
        let destination = output_dir.join("studio-multicam.mp4");
        let _ = std::fs::remove_file(&destination);

        let req = StudioRenderRequest {
            project: project.clone(),
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 1280,
            height: 720,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 4000,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let result = render_core(&req, &root, |_| {})
            .await
            .expect("multicam render failed");
        assert_eq!(
            result.output_path.as_deref(),
            Some(destination.to_string_lossy().as_ref())
        );
        assert_eq!(result.width, 1280);
        assert_eq!(result.height, 720);
        assert_eq!(result.fps, 30);
        assert!(destination.is_file());
        assert!(result.size_bytes > 10_000);

        let graph = std::fs::read_to_string(&result.filter_graph_path).unwrap();
        assert!(
            graph.contains("overlay="),
            "multicam overlay missing from filter graph"
        );
        assert!(
            graph.contains("scale="),
            "third-person camera overlay was not scaled"
        );

        let probe = ffprobe_info(&destination);
        let video = probe["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stream| stream["codec_type"] == "video")
            .expect("rendered mp4 has no video stream");
        assert_eq!(video["codec_name"], "h264");
        assert_eq!(video["width"], 1280);
        assert_eq!(video["height"], 720);
        let duration: f64 = video["duration"].as_str().unwrap().parse().unwrap();
        assert!(
            (duration - 2.5).abs() < 0.25,
            "unexpected render duration {duration}"
        );
        let frames: u64 = video["nb_frames"].as_str().unwrap().parse().unwrap();
        assert!(frames >= 65, "expected at least 65 rendered frames, got {frames}");
        assert_eq!(
            project
                .tracks
                .iter()
                .filter(|track| track.name.contains("인칭 캠"))
                .count(),
            2
        );
        assert_eq!(project.markers.len(), 2);

        if let Some(dir) = evidence {
            std::fs::write(
                dir.join("studio-multicam-project.json"),
                serde_json::to_vec_pretty(&project).unwrap(),
            )
            .unwrap();
            std::fs::write(
                dir.join("studio-multicam-ffprobe.json"),
                serde_json::to_vec_pretty(&probe).unwrap(),
            )
            .unwrap();
            std::fs::write(
                dir.join("studio-multicam-result.json"),
                serde_json::to_vec_pretty(&serde_json::json!({
                    "projectId": result.project_id,
                    "outputPath": result.output_path,
                    "width": result.width,
                    "height": result.height,
                    "fps": result.fps,
                    "codec": format!("{:?}", result.codec).to_lowercase(),
                    "encoder": result.encoder,
                    "gpu": result.gpu,
                    "passes": result.passes,
                    "durationSec": result.duration_sec,
                    "sizeBytes": result.size_bytes,
                    "tracks": project.tracks.iter().map(|track| serde_json::json!({
                        "name": track.name,
                        "kind": format!("{:?}", track.kind).to_lowercase(),
                        "clips": track.clips.len(),
                    })).collect::<Vec<_>>(),
                    "markers": project.markers.len(),
                }))
                .unwrap(),
            )
            .unwrap();
            std::fs::copy(
                &result.filter_graph_path,
                dir.join("studio-multicam-filter.txt"),
            )
            .unwrap();
        }
    }

    #[tokio::test]
    #[ignore = "runs real FFmpeg renders and writes evidence"]
    async fn real_multitrack_render_evidence() {
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        ensure_fixtures(&fixtures);
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("render-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let names = ["clip_a.mp4", "clip_b.mp4", "green.mp4", "overlay.png", "music.wav", "voice.wav"];
        let assets = imported_assets(&root, &fixtures, &names).await;
        let source_hashes_before: Vec<String> = names
            .iter()
            .map(|name| sha256_file(&fixtures.join(name)))
            .collect();
        let project = fancy_evidence_project(&assets, 640, 360, 30);
        let destination = outputs.join("evidence-multitrack.mp4");
        let _ = std::fs::remove_file(&destination);
        let mut log = Vec::new();
        let req = StudioRenderRequest {
            project,
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3500,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let result = run_evidence_render(&root, &outputs, "evidence-multitrack", &req, &mut log).await;
        assert_eq!(result.width, 640);
        assert_eq!(result.height, 360);
        assert_eq!(result.fps, 30);
        if result.gpu {
            assert!(
                ["_nvenc", "_qsv", "_amf", "_vaapi", "_videotoolbox"]
                    .iter()
                    .any(|suffix| result.encoder.ends_with(suffix)),
                "gpu=true requires a hardware encoder, got {}",
                result.encoder
            );
        } else {
            assert_eq!(result.encoder, "libx264");
        }
        assert_eq!(result.passes, 1);
        let source_hashes_after: Vec<String> = names
            .iter()
            .map(|name| sha256_file(&fixtures.join(name)))
            .collect();
        assert_eq!(source_hashes_before, source_hashes_after, "source media was modified");
        let graph = std::fs::read_to_string(outputs.join("evidence-multitrack.filter.txt")).unwrap();
        for needle in [
            "chromakey=",
            "zoompan=z=",
            "sendcmd=f=opacity-",
            "format=gbrap",
            "overlay=format=gbrp",
            "c0_mode=multiply",
            "c0_mode=overlay",
            "maskedmerge=planes=15",
            "drawtext=",
            "alphaextract,format=gray",
            "alphamerge",
            "format=gbrap16",
            "premultiply=inplace=1",
            "unpremultiply=inplace=1",
            "aeval=exprs='val(0)*if(gte(n,12000)*lt(n,211200),0.2800,1)|val(1)*if(gte(n,12000)*lt(n,211200),0.2800,1)':c=stereo",
            "volume=3.0000",
            "volume=4.0000",
            "aeval=exprs='",
            "scale=742:418:force_original_aspect_ratio=increase,crop=640:360",
            "boxblur=8:2",
        ] {
            assert!(graph.contains(needle), "real render graph missing {needle}");
        }
        let out = ffprobe_info(&destination);
        assert_eq!(out["streams"][0]["codec_type"], "video");
        assert!(out["streams"].as_array().unwrap().iter().any(|s| s["codec_type"] == "audio"));
        std::fs::write(
            outputs.join("multitrack-summary.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "cases": log,
                "sourceHashesUnchanged": source_hashes_before == source_hashes_after,
                "sourceHashes": source_hashes_before,
            }))
            .unwrap(),
        )
        .unwrap();
    }

    #[tokio::test]
    #[ignore = "runs real FFmpeg audio renders and writes mix parity evidence"]
    async fn audio_mix_parity_evidence() {
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        ensure_fixtures(&fixtures);
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("mix-parity-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let assets = imported_assets(
            &root,
            &fixtures,
            &[
                "music.wav",
                "voice.wav",
                "sine025-4s.wav",
                "stereo-antiphase-4s.wav",
                "tone16k-4s.wav",
                "noise-4s.wav",
            ],
        )
        .await;
        let music_asset = asset_by_name(&assets, "music.wav").id.clone();
        let voice_asset = asset_by_name(&assets, "voice.wav").id.clone();
        let sine_asset = asset_by_name(&assets, "sine025-4s.wav").id.clone();
        let antiphase_asset = asset_by_name(&assets, "stereo-antiphase-4s.wav").id.clone();
        let tone_asset = asset_by_name(&assets, "tone16k-4s.wav").id.clone();
        let noise_asset = asset_by_name(&assets, "noise-4s.wav").id.clone();

        let music_probe = peaks_for(&root, asset_by_name(&assets, "music.wav")).await.unwrap();
        let voice_probe = peaks_for(&root, asset_by_name(&assets, "voice.wav")).await.unwrap();
        let sine_probe = peaks_for(&root, asset_by_name(&assets, "sine025-4s.wav")).await.unwrap();
        let antiphase_probe =
            peaks_for(&root, asset_by_name(&assets, "stereo-antiphase-4s.wav")).await.unwrap();
        let tone_probe =
            peaks_for(&root, asset_by_name(&assets, "tone16k-4s.wav")).await.unwrap();
        let noise_probe =
            peaks_for(&root, asset_by_name(&assets, "noise-4s.wav")).await.unwrap();
        let music_peak = music_probe.peak.unwrap_or(0.0);
        let voice_peak = voice_probe.peak.unwrap_or(0.0);
        let sine_peak = sine_probe.peak.unwrap_or(0.0);
        let antiphase_peak = antiphase_probe.peak.unwrap_or(0.0);
        let tone_peak = tone_probe.peak.unwrap_or(0.0);
        let noise_peak = noise_probe.peak.unwrap_or(0.0);
        assert!(music_peak > 0.0 && voice_peak > 0.0 && sine_peak > 0.0);
        assert!(
            (tone_peak - 0.2165).abs() < 0.01,
            "16 kHz sine sampled at 48 kHz should keep the 0.2165 sample peak, got {tone_peak}"
        );
        assert!(
            (antiphase_peak - 0.35).abs() < 0.002,
            "anti-phase stereo must keep the per-channel 0.35 peak, got {antiphase_peak}"
        );
        let music_gain = normalize_gain_for_peak(music_peak);
        let sine_gain = normalize_gain_for_peak(sine_peak);
        let antiphase_gain = normalize_gain_for_peak(antiphase_peak);
        let tone_gain = normalize_gain_for_peak(tone_peak);
        let noise_gain = normalize_gain_for_peak(noise_peak);
        let sine_limiter_gain = sine_gain * 1.2;

        let make_clip = |id: &str,
                         asset_id: &str,
                         start: f64,
                         duration: f64,
                         volume: f64,
                         ducking: bool,
                         normalize: bool| {
            let mut clip = audio_clip(id, asset_id, start, duration);
            clip.volume = volume;
            clip.ducking = ducking;
            clip.normalize = normalize;
            clip
        };
        let project_for = |clips: Vec<StudioClip>| {
            let mut project = base_project("mix-parity", 640, 360, 30);
            project.name = "mix parity".into();
            project.assets = assets.clone();
            project.tracks = vec![StudioTrack {
                id: "t-audio".into(),
                kind: StudioTrackKind::Audio,
                name: "Audio".into(),
                clips,
                ..StudioTrack::default()
            }];
            normalize_project(&mut project);
            project
        };

        let specs: Vec<(&str, Vec<StudioClip>, Option<f64>, f64, Option<u32>)> = vec![
            (
                "mix-parity-bed",
                vec![make_clip("bed", &music_asset, 0.0, 8.0, 1.0, false, false)],
                None,
                8.0,
                None,
            ),
            (
                "mix-parity-duck-quietvoice",
                vec![
                    make_clip("bed", &music_asset, 0.0, 8.0, 1.0, true, false),
                    make_clip("voice", &voice_asset, 0.0, 4.0, 0.0002, false, false),
                ],
                None,
                8.0,
                None,
            ),
            (
                "mix-parity-normalize-clamped",
                vec![make_clip("bed", &music_asset, 0.0, 8.0, 1.0, false, true)],
                Some(music_gain),
                8.0,
                None,
            ),
            (
                "mix-parity-duck-voice",
                vec![
                    make_clip("bed", &music_asset, 0.0, 8.0, 1.0, true, false),
                    make_clip("voice", &voice_asset, 0.0, 4.0, 1.0, false, false),
                ],
                None,
                8.0,
                None,
            ),
            (
                "mix-parity-sine-bed",
                vec![make_clip("sine", &sine_asset, 0.0, 4.0, 1.0, false, false)],
                None,
                4.0,
                None,
            ),
            (
                "mix-parity-sine-normalize",
                vec![make_clip("sine", &sine_asset, 0.0, 4.0, 1.0, false, true)],
                Some(sine_gain),
                4.0,
                None,
            ),
            (
                "mix-parity-sine-limiter",
                vec![make_clip("sine", &sine_asset, 0.0, 4.0, 1.2, false, true)],
                Some(sine_limiter_gain),
                4.0,
                None,
            ),
            (
                "mix-parity-antiphase",
                vec![make_clip(
                    "antiphase",
                    &antiphase_asset,
                    0.0,
                    4.0,
                    1.0,
                    false,
                    true,
                )],
                Some(antiphase_gain),
                4.0,
                None,
            ),
            (
                "mix-parity-tone16k-normalize",
                vec![make_clip("tone16k", &tone_asset, 0.0, 4.0, 1.0, false, true)],
                Some(tone_gain),
                4.0,
                None,
            ),
            (
                "mix-parity-noise-normalize",
                vec![make_clip("noise", &noise_asset, 0.0, 4.0, 1.0, false, true)],
                Some(noise_gain),
                4.0,
                None,
            ),
            (
                "mix-parity-tone16k-capped-128k",
                vec![make_clip("tone16k", &tone_asset, 0.0, 4.0, 1.0, false, true)],
                Some(tone_gain),
                4.0,
                Some(1),
            ),
            (
                "mix-parity-noise-capped-128k",
                vec![make_clip("noise", &noise_asset, 0.0, 4.0, 1.0, false, true)],
                Some(noise_gain),
                4.0,
                Some(1),
            ),
        ];

        let mut cases = Vec::new();
        for (name, clips, expected_gain, expected_duration, cap_mb) in specs {
            let destination = outputs.join(format!("{name}.mp4"));
            let _ = std::fs::remove_file(&destination);
            let req = StudioRenderRequest {
                project: project_for(clips),
                preset: "local".into(),
                codec: StudioCodec::H264,
                width: 640,
                height: 360,
                fps: 30,
                cap_mb,
                bitrate_kbps: 1000,
                destination: Some(destination.to_string_lossy().into_owned()),
            };
            let result = render_core(&req, &root, |_| {})
                .await
                .unwrap_or_else(|error| panic!("{name} render failed: {error}"));
            let graph = std::fs::read_to_string(&result.filter_graph_path).unwrap();
            std::fs::write(outputs.join(format!("{name}.filter.txt")), &graph).unwrap();
            let (mean, max) = ffmpeg_mean_max_db(&destination);
            let decoded_peak_db = ffmpeg_decoded_peak_db(&destination);
            let true_peak_db = ffmpeg_true_peak_db(&destination);
            let probe = ffprobe_info(&destination);
            let audio_duration = probe["streams"]
                .as_array()
                .and_then(|streams| streams.iter().find(|s| s["codec_type"] == "audio"))
                .and_then(|s| s["duration"].as_str())
                .and_then(|d| d.parse::<f64>().ok())
                .unwrap_or(f64::NAN);
            let audio_bitrate = probe["streams"]
                .as_array()
                .and_then(|streams| streams.iter().find(|s| s["codec_type"] == "audio"))
                .and_then(|s| s["bit_rate"].as_str())
                .and_then(|b| b.parse::<f64>().ok())
                .unwrap_or(f64::NAN);
            let window_db = ffmpeg_segment_mean_db(&destination, 0.5, 3.0);
            let steady_peak_db = ffmpeg_segment_peak_db(&destination, 0.5, 3.0);
            let tail_db = if expected_duration >= 8.0 {
                ffmpeg_segment_mean_db(&destination, 4.5, 3.0)
            } else {
                f64::NAN
            };
            let has_normalize_gain = expected_gain
                .map(|gain| graph.contains(&format!("volume={gain:.4}")))
                .unwrap_or(false);
            let has_limiter = graph.contains(&format!(
                "aresample={AUDIO_LIMITER_OVERSAMPLE_RATE},aeval=exprs='"
            )) && graph.contains("aeval=exprs='")
                && graph.contains(":c=stereo,aresample=48000")
                && !graph.contains("alimiter=");
            let has_audio_trim = result.audio_trim >= 1.0 - 1e-6
                || graph.contains(&format!("volume={:.6}", result.audio_trim));
            cases.push(serde_json::json!({
                "case": name,
                "expectedDurationSec": expected_duration,
                "expectedNormalizeGain": expected_gain,
                "hasNormalizeGain": has_normalize_gain,
                "hasLimiter": has_limiter,
                "audioTrim": result.audio_trim,
                "hasAudioTrim": has_audio_trim,
                "limiterOversampleRate": AUDIO_LIMITER_OVERSAMPLE_RATE,
                "hasDuckEnable": graph.contains("if(gte(n,"),
                "hasSidechain": graph.contains("sidechaincompress="),
                "hasDynaudnorm": graph.contains("dynaudnorm="),
                "sizeBytes": result.size_bytes,
                "capMb": cap_mb,
                "audioBitrate": audio_bitrate,
                "audioDurationSec": audio_duration,
                "meanDb": mean,
                "maxDb": max,
                "decodedPeakDb": decoded_peak_db,
                "truePeakDb": true_peak_db,
                "windowDb": window_db,
                "steadyPeakDb": steady_peak_db,
                "postVoiceTailDb": tail_db,
            }));
        }

        for (index, case) in cases.iter().enumerate() {
            let name = case["case"].as_str().unwrap_or("unknown");
            let decoded_peak = case["decodedPeakDb"].as_f64().unwrap_or(f64::NAN);
            let true_peak = case["truePeakDb"].as_f64().unwrap_or(f64::NAN);
            let audio_trim = case["audioTrim"].as_f64().unwrap_or(f64::NAN);
            let has_audio_trim = case["hasAudioTrim"].as_bool().unwrap_or(false);
            assert!(decoded_peak.is_finite() && true_peak.is_finite(), "{name}: missing peak metrics");
            assert!(
                audio_trim.is_finite() && (AUDIO_AAC_TRIM_MIN..=1.0).contains(&audio_trim),
                "{name}: audio trim {audio_trim} outside [{AUDIO_AAC_TRIM_MIN}, 1.0]"
            );
            assert!(has_audio_trim, "{name}: final filter graph is missing the computed audio trim");
            // Every case must survive the native AAC-LC round trip below
            // 0 dBFS. The 16 kHz tone and white-noise fixtures exercise the
            // 4x limiter plus the audio-only AAC true-peak preflight trim,
            // which compensates for codec reconstruction overshoot, both at
            // the default 160k bitrate and on the capped 128k delivery path.
            assert!(
                decoded_peak < 0.0,
                "{name}: decoded sample peak {decoded_peak:.2} dBFS must stay below 0 dBFS"
            );
            assert!(
                true_peak < 0.0,
                "{name}: decoded true peak {true_peak:.2} dBFS must stay below 0 dBFS"
            );
            if index >= 8 {
                assert!(
                    audio_trim < 1.0,
                    "{name}: pathological AAC fixture must apply a true-peak preflight trim"
                );
            }
            if let Some(cap) = case["capMb"].as_u64() {
                let size = case["sizeBytes"].as_u64().unwrap_or(u64::MAX);
                assert!(
                    size <= cap * 1_000_000,
                    "{name}: capped export wrote {size} bytes past the {cap} MB cap"
                );
                let audio_bitrate = case["audioBitrate"].as_f64().unwrap_or(f64::NAN);
                assert!(
                    audio_bitrate.is_finite() && audio_bitrate < 150_000.0,
                    "{name}: capped export audio bitrate {audio_bitrate} did not use the 128k track"
                );
            }
        }
        let limiter_input_peak = sine_peak * sine_limiter_gain;
        assert!(
            limiter_input_peak > AUDIO_MIX_CEILING,
            "limiter case must exceed the ceiling: {limiter_input_peak}"
        );
        let sine_normalize_pre_aac = ffmpeg_filter_audio_peak(
            &fixtures.join("sine025-4s.wav"),
            &outputs.join("mix-parity-sine-normalize.filter.txt"),
        );
        let sine_limiter_pre_aac = ffmpeg_filter_audio_peak(
            &fixtures.join("sine025-4s.wav"),
            &outputs.join("mix-parity-sine-limiter.filter.txt"),
        );
        let antiphase_pre_aac = ffmpeg_filter_audio_peak(
            &fixtures.join("stereo-antiphase-4s.wav"),
            &outputs.join("mix-parity-antiphase.filter.txt"),
        );
        let tone16k_pre_aac = ffmpeg_filter_audio_peak(
            &fixtures.join("tone16k-4s.wav"),
            &outputs.join("mix-parity-tone16k-normalize.filter.txt"),
        );
        let noise_pre_aac = ffmpeg_filter_audio_peak(
            &fixtures.join("noise-4s.wav"),
            &outputs.join("mix-parity-noise-normalize.filter.txt"),
        );
        let tone16k_pre_aac_true = ffmpeg_filter_audio_true_peak_db(
            &fixtures.join("tone16k-4s.wav"),
            &outputs.join("mix-parity-tone16k-normalize.filter.txt"),
        );
        let noise_pre_aac_true = ffmpeg_filter_audio_true_peak_db(
            &fixtures.join("noise-4s.wav"),
            &outputs.join("mix-parity-noise-normalize.filter.txt"),
        );
        assert!(
            (antiphase_pre_aac - AUDIO_NORMALIZE_TARGET_PEAK).abs() < 0.002,
            "anti-phase stereo normalize peak {antiphase_pre_aac:.4} != target {}",
            AUDIO_NORMALIZE_TARGET_PEAK
        );
        assert!(
            tone16k_pre_aac <= AUDIO_MIX_CEILING + 0.005,
            "16 kHz sine post-limiter sample peak {tone16k_pre_aac:.4} exceeds the shared ceiling {}",
            AUDIO_MIX_CEILING
        );
        assert!(
            tone16k_pre_aac_true < 0.8,
            "4x limiter must keep the 16 kHz pre-AAC true peak below 0.8 dBFS, got {tone16k_pre_aac_true:.1}"
        );
        assert!(
            noise_pre_aac <= AUDIO_MIX_CEILING + 0.005,
            "white-noise normalize peak {noise_pre_aac:.4} exceeds the shared ceiling {}",
            AUDIO_MIX_CEILING
        );
        assert!(
            noise_pre_aac_true < 1.5,
            "4x limiter must keep white-noise pre-AAC true peak below 1.5 dBFS, got {noise_pre_aac_true:.1}"
        );
        assert!(
            cases[7]["hasNormalizeGain"].as_bool().unwrap_or(false),
            "anti-phase stereo normalize gain must be emitted: {}",
            antiphase_gain
        );

        let base_window = cases[0]["windowDb"].as_f64().unwrap();
        let quiet_window = cases[1]["windowDb"].as_f64().unwrap();
        let norm_window = cases[2]["windowDb"].as_f64().unwrap();
        let duck_gain_db = quiet_window - base_window;
        let normalize_gain_db = norm_window - base_window;
        let expected_duck_db = 20.0 * AUDIO_DUCKING_GAIN.log10();
        let expected_normalize_db = 20.0 * music_gain.log10();
        let sine_base_window = cases[4]["windowDb"].as_f64().unwrap();
        let sine_norm_window = cases[5]["windowDb"].as_f64().unwrap();
        let sine_normalize_db = sine_norm_window - sine_base_window;
        let expected_sine_db = 20.0 * sine_gain.log10();
        let ceiling_db = 20.0 * AUDIO_MIX_CEILING.log10();
        let sine_limiter_decoded_max = cases[6]["maxDb"].as_f64().unwrap();
        let sine_limiter_decoded_peak = cases[6]["decodedPeakDb"].as_f64().unwrap();
        let sine_limiter_true_peak = cases[6]["truePeakDb"].as_f64().unwrap();
        let sine_limiter_steady_peak = cases[6]["steadyPeakDb"].as_f64().unwrap();
        let mut summary = serde_json::json!({
            "at": now_iso(),
            "cases": cases,
            "musicPeak": music_peak,
            "voicePeak": voice_peak,
            "sinePeak": sine_peak,
            "musicNormalizeGain": music_gain,
            "sineNormalizeGain": sine_gain,
            "limiterInputPeak": limiter_input_peak,
            "limiterCeiling": AUDIO_MIX_CEILING,
            "limiterCeilingDb": ceiling_db,
            "sineNormalizePreAacPeak": sine_normalize_pre_aac,
            "sineLimiterPreAacPeak": sine_limiter_pre_aac,
            "sineLimiterDecodedMaxDb": sine_limiter_decoded_max,
            "sineLimiterDecodedPeakDb": sine_limiter_decoded_peak,
            "sineLimiterTruePeakDb": sine_limiter_true_peak,
            "sineLimiterSteadyPeakDb": sine_limiter_steady_peak,
            "antiphasePeak": antiphase_peak,
            "antiphaseNormalizeGain": antiphase_gain,
            "antiphasePreAacPeak": antiphase_pre_aac,
            "limiterOversampleRate": AUDIO_LIMITER_OVERSAMPLE_RATE,
            "tone16kPeak": tone_peak,
            "tone16kNormalizeGain": tone_gain,
            "tone16kPreAacPeak": tone16k_pre_aac,
            "tone16kPreAacTruePeakDb": tone16k_pre_aac_true,
            "tone16kDecodedPeakDb": cases[8]["decodedPeakDb"],
            "tone16kTruePeakDb": cases[8]["truePeakDb"],
            "noisePeak": noise_peak,
            "noiseNormalizeGain": noise_gain,
            "noisePreAacPeak": noise_pre_aac,
            "noisePreAacTruePeakDb": noise_pre_aac_true,
            "noiseDecodedPeakDb": cases[9]["decodedPeakDb"],
            "noiseTruePeakDb": cases[9]["truePeakDb"],
            "duckGainDb": duck_gain_db,
            "expectedDuckDb": expected_duck_db,
            "musicNormalizeGainDb": normalize_gain_db,
            "expectedMusicNormalizeDb": expected_normalize_db,
            "sineNormalizeGainDb": sine_normalize_db,
            "expectedSineNormalizeDb": expected_sine_db,
            "duckVoiceMixMeanDb": cases[3]["meanDb"],
        });
        // Built after the main object so the flat `json!` stays under
        // serde_json's macro recursion limit.
        summary["capped128k"] = serde_json::json!({
            "tone16k": {
                "decodedPeakDb": cases[10]["decodedPeakDb"],
                "truePeakDb": cases[10]["truePeakDb"],
                "audioTrim": cases[10]["audioTrim"],
                "sizeBytes": cases[10]["sizeBytes"],
                "audioBitrate": cases[10]["audioBitrate"],
            },
            "noise": {
                "decodedPeakDb": cases[11]["decodedPeakDb"],
                "truePeakDb": cases[11]["truePeakDb"],
                "audioTrim": cases[11]["audioTrim"],
                "sizeBytes": cases[11]["sizeBytes"],
                "audioBitrate": cases[11]["audioBitrate"],
            },
        });
        std::fs::write(
            evidence.join("mix-parity-ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();

        assert!(
            (duck_gain_db - expected_duck_db).abs() < 0.25,
            "ducked bed gain {duck_gain_db:.2} dB != preview {expected_duck_db:.2} dB"
        );
        assert!(
            (normalize_gain_db - expected_normalize_db).abs() < 0.30,
            "music normalize gain {normalize_gain_db:.2} dB != preview {expected_normalize_db:.2} dB"
        );
        assert!(
            (sine_normalize_db - expected_sine_db).abs() < 0.30,
            "sine normalize gain {sine_normalize_db:.2} dB != preview {expected_sine_db:.2} dB"
        );
        assert!(
            (sine_normalize_pre_aac - AUDIO_NORMALIZE_TARGET_PEAK).abs() < 0.002,
            "pre-AAC normalized peak {sine_normalize_pre_aac:.4} != target {}",
            AUDIO_NORMALIZE_TARGET_PEAK
        );
        assert!(
            (sine_limiter_pre_aac - AUDIO_MIX_CEILING).abs() < 0.002,
            "pre-AAC limiter peak {sine_limiter_pre_aac:.4} != ceiling {}",
            AUDIO_MIX_CEILING
        );
        assert!(
            sine_limiter_pre_aac < limiter_input_peak - 0.05,
            "liniter must reduce {limiter_input_peak:.3} to {sine_limiter_pre_aac:.3}"
        );
        let tail_db = cases[3]["postVoiceTailDb"].as_f64().unwrap();
        assert!(
            tail_db > cases[0]["meanDb"].as_f64().unwrap() - 3.0,
            "bed must stay audible after voice ends, tail {tail_db:.2} dB"
        );
        for case in &cases {
            let expected_duration = case["expectedDurationSec"].as_f64().unwrap();
            assert!(
                (case["audioDurationSec"].as_f64().unwrap() - expected_duration).abs() < 0.05,
                "audio must cover the {expected_duration}s timeline: {case}"
            );
            assert!(
                case["hasLimiter"].as_bool().unwrap(),
                "4x shared aeval limiter missing: {case}"
            );
            assert_eq!(
                case["limiterOversampleRate"].as_u64(),
                Some(AUDIO_LIMITER_OVERSAMPLE_RATE as u64),
                "limiter sample rate contract drifted: {case}"
            );
            if case["expectedNormalizeGain"].is_number() {
                assert!(
                    case["hasNormalizeGain"].as_bool().unwrap(),
                    "peak-derived normalize gain missing from graph: {case}"
                );
            }
            assert!(!case["hasSidechain"].as_bool().unwrap_or(true), "sidechain must be gone: {case}");
            assert!(!case["hasDynaudnorm"].as_bool().unwrap_or(true), "dynaudnorm must be gone: {case}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    #[ignore = "runs real FFmpeg preview-trim probes and renders, writes evidence"]
    async fn preview_trim_evidence() {
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        ensure_fixtures(&fixtures);
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("preview-trim-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let assets = imported_assets(&root, &fixtures, &["tone16k-4s.wav", "noise-4s.wav"]).await;
        let cases = [
            ("tone16k-160k", "tone16k-4s.wav", "preview-trim-tone16k-160k", None),
            ("noise-160k", "noise-4s.wav", "preview-trim-noise-160k", None),
            ("tone16k-128k", "tone16k-4s.wav", "preview-trim-tone16k-128k", Some(1)),
            ("noise-128k", "noise-4s.wav", "preview-trim-noise-128k", Some(1)),
        ];
        let mut log = Vec::new();
        for (label, file_name, output_stem, cap_mb) in cases {
            let asset_id = asset_by_name(&assets, file_name).id.clone();
            let mut clip = audio_clip("clip", &asset_id, 0.0, 4.0);
            clip.volume = 1.0;
            clip.normalize = true;
            let mut project = base_project("preview-trim", 640, 360, 30);
            project.assets = assets.clone();
            project.tracks = vec![StudioTrack {
                id: "t-audio".into(),
                kind: StudioTrackKind::Audio,
                name: "Audio".into(),
                clips: vec![clip],
                ..StudioTrack::default()
            }];
            normalize_project(&mut project);

            let capped = cap_mb.is_some();
            let started = Instant::now();
            let preview = preview_trim_core(&project, capped, &root).await.unwrap();
            let probe_ms = started.elapsed().as_millis() as u64;
            assert!(preview.probed, "{label}: preview trim probe did not run");
            assert!(preview.has_audio, "{label}: preview probe missed the audio clip");
            assert_eq!(preview.capped, capped, "{label}: capped flag drifted");

            let destination = outputs.join(format!("{output_stem}.mp4"));
            let _ = std::fs::remove_file(&destination);
            let req = StudioRenderRequest {
                project,
                preset: "local".into(),
                codec: StudioCodec::H264,
                width: 640,
                height: 360,
                fps: 30,
                cap_mb,
                bitrate_kbps: 1000,
                destination: Some(destination.to_string_lossy().into_owned()),
            };
            let rendered = render_core(&req, &root, |_| {}).await.unwrap();
            assert!(
                (preview.audio_trim - rendered.audio_trim).abs() < 1e-12,
                "{label}: preview trim {} != export trim {}",
                preview.audio_trim,
                rendered.audio_trim
            );
            assert!(
                preview.audio_trim < 1.0,
                "{label}: pathological fixture must need a delivery trim"
            );
            let true_peak = ffmpeg_true_peak_db(&destination);
            assert!(
                true_peak < 0.0,
                "{label}: rendered AAC true peak {true_peak} dBFS must stay below 0 dBFS"
            );
            log.push(serde_json::json!({
                "case": label,
                "audioFile": file_name,
                "capped": capped,
                "capMb": cap_mb,
                "previewTrim": preview.audio_trim,
                "exportTrim": rendered.audio_trim,
                "trimsMatch": true,
                "probed": preview.probed,
                "probeMs": probe_ms,
                "truePeakDb": true_peak,
                "sizeBytes": rendered.size_bytes,
                "output": destination.to_string_lossy(),
            }));
        }
        std::fs::write(
            evidence.join("preview-trim-evidence.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "at": "2026-12-28",
                "cases": log,
                "previewDurationCeilingSec": AUDIO_PREVIEW_TRIM_MAX_DURATION,
                "previewTimeoutSec": AUDIO_PREVIEW_TRIM_TIMEOUT.as_secs(),
            }))
            .unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    #[ignore = "runs real multichannel FFmpeg downmix/limiter renders and writes evidence"]
    async fn multichannel_downmix_limiter_evidence() {
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        ensure_fixtures(&fixtures);
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("multichannel-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let assets = imported_assets(
            &root,
            &fixtures,
            &["multich-quad-4s.wav", "multich-51-4s.wav", "multich-71-4s.wav"],
        )
        .await;
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let cases = [
            ("quad", "multich-quad-4s.wav", 4u32, 0.5 * (1.0 + half)),
            ("51", "multich-51-4s.wav", 6u32, 0.5 * (1.0 + 2.0 * half)),
            ("71", "multich-71-4s.wav", 8u32, 0.5 * (1.0 + 3.0 * half)),
        ];
        let project_for = |asset_id: &str, normalize: bool| {
            let mut clip = audio_clip("clip", asset_id, 0.0, 4.0);
            clip.volume = 1.0;
            clip.normalize = normalize;
            let mut project = base_project("multichannel", 640, 360, 30);
            project.assets = assets.clone();
            project.tracks = vec![StudioTrack {
                id: "t-audio".into(),
                kind: StudioTrackKind::Audio,
                name: "Audio".into(),
                clips: vec![clip],
                ..StudioTrack::default()
            }];
            normalize_project(&mut project);
            project
        };
        let mut log = Vec::new();
        for (label, file_name, channels, expected_downmix_peak) in cases {
            let asset = asset_by_name(&assets, file_name);
            assert_eq!(asset.channels, channels, "{label}: probe channels drifted");
            let peaks = peaks_for(&root, asset).await.unwrap();
            let peak = peaks.peak.unwrap();
            assert!(
                (peak - expected_downmix_peak).abs() < 0.002,
                "{label}: normalize peak {peak:.4} != FFmpeg stereo downmix {expected_downmix_peak:.4}"
            );
            let project = project_for(&asset.id, false);
            let preview = preview_trim_core(&project, false, &root).await.unwrap();
            assert!(preview.probed, "{label}: preview trim probe did not run");

            let destination = outputs.join(format!("multichannel-{label}.mp4"));
            let _ = std::fs::remove_file(&destination);
            let req = StudioRenderRequest {
                project: project.clone(),
                preset: "local".into(),
                codec: StudioCodec::H264,
                width: 640,
                height: 360,
                fps: 30,
                cap_mb: None,
                bitrate_kbps: 1000,
                destination: Some(destination.to_string_lossy().into_owned()),
            };
            let rendered = render_core(&req, &root, |_| {}).await.unwrap();
            assert!(
                (preview.audio_trim - rendered.audio_trim).abs() < 1e-12,
                "{label}: preview trim {} != export trim {}",
                preview.audio_trim,
                rendered.audio_trim
            );
            let graph = std::fs::read_to_string(&rendered.filter_graph_path).unwrap();
            std::fs::write(outputs.join(format!("multichannel-{label}.filter.txt")), &graph).unwrap();
            let pre_aac_peak = ffmpeg_filter_audio_peak(
                &fixtures.join(file_name),
                Path::new(&rendered.filter_graph_path),
            );
            let expected_limited = if expected_downmix_peak <= AUDIO_LIMITER_KNEE {
                expected_downmix_peak
            } else {
                AUDIO_MIX_CEILING
            };
            // The final graph folds the delivery AAC trim in after the limiter,
            // so the measured pre-AAC peak is limiter_ceiling * audio_trim.
            let expected_pre_aac = expected_limited * rendered.audio_trim;
            assert!(
                (pre_aac_peak - expected_pre_aac).abs() < 0.01,
                "{label}: pre-AAC stereo peak {pre_aac_peak:.4} != expected {expected_pre_aac:.4} (limit {expected_limited:.4} x trim {:.6})",
                rendered.audio_trim
            );
            assert!(
                pre_aac_peak <= AUDIO_MIX_CEILING + 0.005,
                "{label}: stereo downmix must pass through the shared limiter ceiling"
            );
            let decoded_peak_db = ffmpeg_decoded_peak_db(&destination);
            let true_peak_db = ffmpeg_true_peak_db(&destination);
            assert!(
                decoded_peak_db < 0.0 && true_peak_db < 0.0,
                "{label}: decoded {decoded_peak_db:.2} / true {true_peak_db:.2} dBFS must stay below 0 dBFS"
            );
            log.push(serde_json::json!({
                "case": label,
                "audioFile": file_name,
                "channels": channels,
                "rawChannelPeak": 0.5,
                "expectedDownmixPeak": expected_downmix_peak,
                "normalizePeak": peak,
                "preAacPeak": pre_aac_peak,
                "decodedPeakDb": decoded_peak_db,
                "truePeakDb": true_peak_db,
                "audioTrim": rendered.audio_trim,
                "previewTrim": preview.audio_trim,
                "trimsMatch": true,
                "sizeBytes": rendered.size_bytes,
                "output": destination.to_string_lossy(),
            }));
        }

        // Normalize must target the stereo downmix: 5.1 at 0.5/channel has a
        // 1.207 downmix peak, so gain is 0.88/1.207 = 0.729 instead of the
        // 1.76 the raw per-channel peak used to allow (which slammed the
        // limiter into its 0.89 ceiling).
        let asset51 = asset_by_name(&assets, "multich-51-4s.wav");
        let measured_peak = peaks_for(&root, asset51).await.unwrap().peak.unwrap();
        assert!(
            (measured_peak - 0.5 * (1.0 + 2.0 * half)).abs() < 0.002,
            "5.1 measured peak {measured_peak:.6} drifted from the stereo downmix"
        );
        let normalized = project_for(&asset51.id, true);
        let norm_gain = normalize_gain_for_peak(measured_peak);
        assert!(
            (norm_gain - 0.88 / measured_peak).abs() < 1e-9 && (norm_gain - 0.729).abs() < 0.002,
            "5.1 normalize gain drifted: {norm_gain} (peak {measured_peak})"
        );
        let destination = outputs.join("multichannel-51-normalize.mp4");
        let _ = std::fs::remove_file(&destination);
        let req = StudioRenderRequest {
            project: normalized.clone(),
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 1000,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let rendered = render_core(&req, &root, |_| {}).await.unwrap();
        let graph = std::fs::read_to_string(&rendered.filter_graph_path).unwrap();
        std::fs::write(outputs.join("multichannel-51-normalize.filter.txt"), &graph).unwrap();
        assert!(
            graph.contains(&format!("volume={norm_gain:.4}")),
            "5.1 normalize gain {norm_gain:.4} missing from the graph"
        );
        let pre_aac_peak = ffmpeg_filter_audio_peak(
            &fixtures.join("multich-51-4s.wav"),
            Path::new(&rendered.filter_graph_path),
        );
        let expected_norm_peak = AUDIO_NORMALIZE_TARGET_PEAK * rendered.audio_trim;
        assert!(
            (pre_aac_peak - expected_norm_peak).abs() < 0.01,
            "5.1 normalize pre-AAC peak {pre_aac_peak:.4} != target {} x trim {:.6}",
            AUDIO_NORMALIZE_TARGET_PEAK,
            rendered.audio_trim
        );
        let true_peak_db = ffmpeg_true_peak_db(&destination);
        assert!(true_peak_db < 0.0, "5.1 normalize true peak {true_peak_db} dBFS");
        log.push(serde_json::json!({
            "case": "51-normalize",
            "audioFile": "multich-51-4s.wav",
            "channels": 6,
            "normalizeGain": norm_gain,
            "preAacPeak": pre_aac_peak,
            "truePeakDb": true_peak_db,
            "audioTrim": rendered.audio_trim,
            "output": destination.to_string_lossy(),
        }));
        std::fs::write(
            evidence.join("multichannel-downmix-evidence.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "at": "2026-12-28",
                "supportedLayouts": [4, 6, 8],
                "cases": log,
            }))
            .unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    #[ignore = "runs a real HE-AAC import + FFmpeg render and writes evidence"]
    async fn he_aac_audio_only_mp4_evidence() {
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        let fixture = fixtures.join("ct_nero-heaac.mp4");
        assert!(
            fixture.is_file(),
            "missing real HE-AAC fixture: {} (see STUDIO_STATUS.md)",
            fixture.display()
        );
        assert_eq!(
            sha256_file(&fixture),
            "e1890d642f7703961caa4954d59d858d755248d6118cb42c7d15c90bdf8b26a4",
            "HE-AAC fixture hash drifted"
        );
        let source_probe = ffprobe_info(&fixture);
        let source_audio = source_probe["streams"]
            .as_array()
            .and_then(|streams| streams.iter().find(|s| s["codec_type"] == "audio"))
            .expect("HE-AAC fixture audio stream missing");
        let source_codec = source_audio["codec_name"].as_str().unwrap_or("");
        let source_profile = source_audio["profile"].as_str().unwrap_or("");
        let source_sample_rate = source_audio["sample_rate"].as_str().unwrap_or("");
        assert_eq!(source_codec, "aac");
        assert_eq!(source_profile, "HE-AAC");
        assert_eq!(source_sample_rate, "44100");
        let settings = clips::load_settings().await;
        let video_ext_probe = probe_media(&settings, &fixture, StudioAssetKind::Video)
            .await
            .unwrap();
        assert_eq!(video_ext_probe.kind, StudioAssetKind::Audio);
        assert_eq!((video_ext_probe.width, video_ext_probe.height), (0, 0));
        assert!(video_ext_probe.has_audio);

        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("he-aac-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let assets = imported_assets(&root, &fixtures, &["ct_nero-heaac.mp4"]).await;
        let asset = asset_by_name(&assets, "ct_nero-heaac.mp4");
        assert_eq!(
            asset.kind,
            StudioAssetKind::Audio,
            "audio-only MP4 with HE-AAC must be imported as audio, not video"
        );
        assert!(asset.has_audio);
        assert!((asset.duration_sec - 19.9516).abs() < 0.05);

        let peaks = peaks_for(&root, asset).await.unwrap();
        let source_peak = peaks.peak.unwrap_or(0.0);
        assert!(
            source_peak > 1.0,
            "real HE-AAC fixture should demonstrate decoded >0 dBFS peaks, got {source_peak}"
        );
        let normalize_gain = normalize_gain_for_peak(source_peak);
        assert!(normalize_gain < 1.0 && normalize_gain >= AUDIO_NORMALIZE_MIN_GAIN);

        let mut clip = audio_clip("he-aac", &asset.id, 0.0, 4.0);
        clip.volume = 1.0;
        clip.normalize = true;
        let mut project = base_project("he-aac-real", 640, 360, 30);
        project.name = "HE-AAC real".into();
        project.assets = assets.clone();
        project.tracks = vec![StudioTrack {
            id: "t-audio".into(),
            kind: StudioTrackKind::Audio,
            name: "Audio".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        }];
        normalize_project(&mut project);

        let destination = outputs.join("he-aac-4s.mp4");
        let _ = std::fs::remove_file(&destination);
        let req = StudioRenderRequest {
            project,
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 1000,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let result = render_core(&req, &root, |_| {})
            .await
            .unwrap_or_else(|error| panic!("HE-AAC render failed: {error}"));
        let graph = std::fs::read_to_string(&result.filter_graph_path).unwrap();
        std::fs::write(outputs.join("he-aac-4s.filter.txt"), &graph).unwrap();

        let graph_path = Path::new(&result.filter_graph_path);
        let pre_aac_peak = ffmpeg_filter_audio_peak(&fixture, graph_path);
        let pre_aac_true_peak_db =
            ffmpeg_filter_audio_true_peak_db(&fixture, graph_path);
        let decoded_peak_db = ffmpeg_decoded_peak_db(&destination);
        let true_peak_db = ffmpeg_true_peak_db(&destination);
        let probe = ffprobe_info(&destination);
        let output_audio = probe["streams"]
            .as_array()
            .and_then(|streams| streams.iter().find(|s| s["codec_type"] == "audio"))
            .expect("rendered audio stream missing");
        let audio_bitrate = output_audio["bit_rate"]
            .as_str()
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(f64::NAN);
        let audio_duration = output_audio["duration"]
            .as_str()
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(f64::NAN);
        let has_normalize_gain = graph.contains(&format!("volume={normalize_gain:.4}"));
        let has_limiter = graph.contains(&format!(
            "aresample={AUDIO_LIMITER_OVERSAMPLE_RATE},aeval=exprs='"
        )) && graph.contains(":c=stereo,aresample=48000")
            && !graph.contains("alimiter=");
        let has_audio_trim = result.audio_trim >= 1.0 - 1e-6
            || graph.contains(&format!("volume={:.6}", result.audio_trim));

        let summary = serde_json::json!({
            "fixture": "ct_nero-heaac.mp4",
            "fixtureSha256": sha256_file(&fixture),
            "sourceCodec": source_codec,
            "sourceProfile": source_profile,
            "sourceSampleRate": source_sample_rate,
            "sourcePeak": source_peak,
            "importedKind": asset.kind,
            "normalizeGain": normalize_gain,
            "hasNormalizeGain": has_normalize_gain,
            "hasLimiter": has_limiter,
            "audioTrim": result.audio_trim,
            "hasAudioTrim": has_audio_trim,
            "preAacPeak": pre_aac_peak,
            "preAacTruePeakDb": pre_aac_true_peak_db,
            "decodedPeakDb": decoded_peak_db,
            "truePeakDb": true_peak_db,
            "audioBitrate": audio_bitrate,
            "audioDurationSec": audio_duration,
            "sizeBytes": result.size_bytes,
            "hasSidechain": graph.contains("sidechaincompress="),
            "hasDynaudnorm": graph.contains("dynaudnorm="),
        });
        std::fs::write(
            evidence.join("he-aac-render.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();

        assert!(has_normalize_gain, "normalize gain missing from HE-AAC render graph");
        assert!(has_limiter, "4x shared limiter missing from HE-AAC render graph");
        assert!(has_audio_trim, "computed AAC trim missing from HE-AAC render graph");
        assert!(pre_aac_peak <= AUDIO_MIX_CEILING + 0.005);
        assert!(decoded_peak_db < 0.0, "HE-AAC source render decoded peak {decoded_peak_db:.2} dBFS");
        assert!(true_peak_db < 0.0, "HE-AAC source render true peak {true_peak_db:.2} dBFS");
        assert!(audio_bitrate > 140_000.0 && audio_bitrate < 180_000.0);
        assert!((audio_duration - 4.0).abs() < 0.05);
        assert!(!summary["hasSidechain"].as_bool().unwrap());
        assert!(!summary["hasDynaudnorm"].as_bool().unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    #[ignore = "runs real FFmpeg blend renders and writes evidence"]
    async fn rgb_blend_render_evidence() {
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        std::fs::create_dir_all(&fixtures).unwrap();
        let base_png = fixtures.join("blend-base.png");
        let top_png = fixtures.join("blend-top-alpha.png");
        ensure_solid_png(&base_png, "0x336699", 640, 360);
        // Keep the blend operand opaque only in the center so the outside
        // corner proves overlay/multiply never bleed past the alpha mask.
        ensure_alpha_box_png(&top_png, 640, 360, "0xD08030", 160, 90, 320, 180);
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();

        let mut cases = Vec::new();
        for (mode, blend) in [
            ("multiply", StudioBlend::Multiply),
            ("overlay", StudioBlend::Overlay),
        ] {
            let root = evidence.join(format!("render-root-blend-{mode}"));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            let assets = imported_assets(&root, &fixtures, &["blend-base.png", "blend-top-alpha.png"]).await;
            let base_asset = asset_by_name(&assets, "blend-base.png");
            let top_asset = asset_by_name(&assets, "blend-top-alpha.png");
            let bottom = image_clip("base", &base_asset.id, 0.0, 3.0);
            let mut upper = image_clip("top", &top_asset.id, 0.0, 3.0);
            upper.blend = blend;
            let mut project = base_project("blend-parity", 640, 360, 30);
            project.assets = assets.to_vec();
            project.tracks = vec![
                StudioTrack {
                    id: "t-top".into(),
                    kind: StudioTrackKind::Overlay,
                    name: "Top".into(),
                    clips: vec![upper],
                    ..StudioTrack::default()
                },
                StudioTrack {
                    id: "t-base".into(),
                    kind: StudioTrackKind::Video,
                    name: "Base".into(),
                    clips: vec![bottom],
                    ..StudioTrack::default()
                },
            ];
            normalize_project(&mut project);
            let name = format!("blend-{mode}");
            let destination = outputs.join(format!("{name}.mp4"));
            let _ = std::fs::remove_file(&destination);
            let req = StudioRenderRequest {
                project,
                preset: "local".into(),
                codec: StudioCodec::H264,
                width: 640,
                height: 360,
                fps: 30,
                cap_mb: None,
                bitrate_kbps: 3500,
                destination: Some(destination.to_string_lossy().into_owned()),
            };
            let mut log = Vec::new();
            let result = run_evidence_render(&root, &outputs, &name, &req, &mut log).await;
            let graph = std::fs::read_to_string(outputs.join(format!("{name}.filter.txt"))).unwrap();
            assert!(graph.contains("format=gbrap[canvas0]"), "missing GBRAP canvas: {graph}");
            assert!(graph.contains("overlay=format=gbrp:"), "missing planar RGB overlay: {graph}");
            assert!(
                graph.contains(&format!(
                    "c0_mode={mode}:c1_mode={mode}:c2_mode={mode}:c3_mode=lighten"
                )),
                "missing {mode} RGB blend: {graph}"
            );
            let rgb = rgb_at_from_mp4(&destination, "0.5", 320, 180);
            let css_rgb = match mode {
                "multiply" => [42, 51, 29],
                "overlay" => [83, 102, 89],
                _ => unreachable!(),
            };
            let max_delta = rgb
                .iter()
                .zip(css_rgb)
                .map(|(actual, expected)| (*actual as i32 - expected as i32).abs())
                .max()
                .unwrap();
            assert!(
                max_delta <= 5,
                "{mode} final RGB {rgb:?} drifted from CSS {css_rgb:?} (max delta {max_delta})"
            );
            let outside = rgb_at_from_mp4(&destination, "0.5", 10, 10);
            let base_rgb = [51, 102, 153];
            let outside_delta = outside
                .iter()
                .zip(base_rgb)
                .map(|(actual, expected)| (*actual as i32 - expected as i32).abs())
                .max()
                .unwrap();
            assert!(
                outside_delta <= 5,
                "{mode} blended outside the layer alpha mask: {outside:?} vs base {base_rgb:?} (max delta {outside_delta})"
            );
            cases.push(serde_json::json!({
                "mode": mode,
                "centerRgb": rgb,
                "cssRgb": css_rgb,
                "maxDelta": max_delta,
                "outsideRgb": outside,
                "baseRgb": base_rgb,
                "outsideMaxDelta": outside_delta,
                "sizeBytes": result.size_bytes,
                "filterGraphPath": result.filter_graph_path,
            }));
            let _ = std::fs::remove_dir_all(&root);
        }
        std::fs::write(
            outputs.join("blend-rgb-summary.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "baseHex": "#336699",
                "topHex": "#D08030",
                "topAlphaBox": [160, 90, 320, 180],
                "cases": cases,
            }))
            .unwrap(),
        )
        .unwrap();
    }

    fn white_bbox_from_mp4(
        path: &Path,
        at: &str,
        width: u32,
        height: u32,
    ) -> (usize, Option<[u32; 4]>, Vec<(u32, u32)>) {
        let output = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-ss", at, "-i"])
            .arg(path)
            .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
            .output()
            .expect("ffmpeg caption frame sample failed to start");
        assert!(output.status.success(), "ffmpeg caption frame sample failed");
        let data = output.stdout;
        let w = width as usize;
        let h = height as usize;
        assert_eq!(data.len(), w * h * 3, "unexpected decoded frame size");
        let mut rows = vec![false; h];
        let mut white = 0usize;
        let mut min_x = w;
        let mut min_y = h;
        let mut max_x = 0usize;
        let mut max_y = 0usize;
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                if data[i] >= 100 && data[i + 1] >= 100 && data[i + 2] >= 100 {
                    white += 1;
                    rows[y] = true;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        let mut bands = Vec::new();
        let mut start: Option<u32> = None;
        for (y, hit) in rows.into_iter().enumerate() {
            if hit {
                if start.is_none() {
                    start = Some(y as u32);
                }
            } else if let Some(first) = start.take() {
                bands.push((first, y as u32 - 1));
            }
        }
        if let Some(first) = start {
            bands.push((first, height - 1));
        }
        let bbox = (white > 0).then(|| [min_x as u32, min_y as u32, max_x as u32, max_y as u32]);
        (white, bbox, bands)
    }

    fn rgb_frame_from_mp4(
        path: &Path,
        frame_index: u32,
        width: u32,
        height: u32,
    ) -> Vec<u8> {
        let filter = format!("select=eq(n\\,{frame_index})");
        let output = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-threads",
                "2",
                "-filter_threads",
                "1",
                "-i",
            ])
            .arg(path)
            .args([
                "-vf",
                &filter,
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-",
            ])
            .output()
            .expect("ffmpeg indexed frame sample failed to start");
        assert!(
            output.status.success(),
            "ffmpeg indexed frame sample failed at frame {frame_index}"
        );
        assert_eq!(
            output.stdout.len(),
            width as usize * height as usize * 3,
            "unexpected decoded frame size at frame {frame_index}"
        );
        output.stdout
    }

    fn mean_luminance_in_rect(
        data: &[u8],
        width: usize,
        x0: usize,
        y0: usize,
        x1: usize,
        y1: usize,
    ) -> f64 {
        let mut sum = 0.0_f64;
        let mut count = 0usize;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * width + x) * 3;
                sum += (f64::from(data[i])
                    + f64::from(data[i + 1])
                    + f64::from(data[i + 2]))
                    / 3.0;
                count += 1;
            }
        }
        sum / count.max(1) as f64
    }

    fn mean_green_in_rect(
        data: &[u8],
        width: usize,
        x0: usize,
        y0: usize,
        x1: usize,
        y1: usize,
    ) -> f64 {
        let mut sum = 0.0_f64;
        let mut count = 0usize;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * width + x) * 3;
                sum += f64::from(data[i + 1]);
                count += 1;
            }
        }
        sum / count.max(1) as f64
    }

    /// Measures the alpha of the top caption, reference caption, and bottom
    /// caption from solid white caption boxes. The reference clip is alone on
    /// its track, so it remains at full opacity and calibrates H.264 output.
    fn auto_crossfade_alpha_samples(
        path: &Path,
        frame_index: u32,
        width: u32,
        height: u32,
    ) -> ((f64, f64, f64), (f64, f64, f64)) {
        let data = rgb_frame_from_mp4(path, frame_index, width, height);
        let w = width as usize;
        let h = height as usize;
        let bg_top = mean_luminance_in_rect(&data, w, 0, 0, 80, 80);
        let bg_bottom = mean_luminance_in_rect(&data, w, 0, h - 80, 80, h);
        let background = (bg_top + bg_bottom) / 2.0;
        let center_x0 = w / 2 - 20;
        let center_x1 = w / 2 + 20;
        let center_y = |offset: f64| (h as f64 * (0.5 + offset * 0.43)) as usize;
        let box_lum = |y: usize| {
            mean_luminance_in_rect(
                &data,
                w,
                center_x0,
                y.saturating_sub(20),
                center_x1,
                (y + 20).min(h),
            )
        };
        let a_lum = box_lum(center_y(-0.8));
        let reference_lum = box_lum(center_y(0.0));
        let b_lum = box_lum(center_y(0.8));
        let span = (reference_lum - background).max(1.0);
        let alphas = (
            ((a_lum - background) / span).clamp(0.0, 1.0),
            ((reference_lum - background) / span).clamp(0.0, 1.0),
            ((b_lum - background) / span).clamp(0.0, 1.0),
        );
        ((a_lum, reference_lum, b_lum), alphas)
    }

    fn save_mp4_frame_png(source: &Path, frame_index: u32, destination: &Path) {
        let filter = format!("select=eq(n\\,{frame_index})");
        let status = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(source)
            .args(["-vf", &filter, "-frames:v", "1"])
            .arg(destination)
            .status()
            .expect("ffmpeg frame png extraction failed to start");
        assert!(
            status.success(),
            "ffmpeg frame png extraction failed at frame {frame_index}"
        );
    }

    #[tokio::test]
    #[ignore = "runs a real FFmpeg caption render and writes evidence"]
    async fn caption_wrap_render_evidence() {
        let evidence = evidence_dir();
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("caption-wrap-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let input = "Fullmoon Clip Studio 긴 한글 자막 자동 줄바꿈과 overlay multiply 블렌드 정합";
        let expected = wrap_caption_text(input, 48.0);
        assert_eq!(expected.lines().count(), 2);
        let mut caption = text_clip("caption", 0.0, 2.0);
        caption.pos_y = 0.74;
        caption.text.as_mut().unwrap().content = input.into();
        let mut project = base_project("caption-wrap-parity", 640, 360, 30);
        project.tracks = vec![StudioTrack {
            id: "t-text".into(),
            kind: StudioTrackKind::Text,
            name: "Captions".into(),
            clips: vec![caption],
            ..StudioTrack::default()
        }];
        normalize_project(&mut project);

        let destination = outputs.join("caption-wrap-parity.mp4");
        let _ = std::fs::remove_file(&destination);
        let req = StudioRenderRequest {
            project,
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3500,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let mut log = Vec::new();
        let result = run_evidence_render(&root, &outputs, "caption-wrap-parity", &req, &mut log).await;

        let graph = std::fs::read_to_string(outputs.join("caption-wrap-parity.filter.txt")).unwrap();
        assert!(graph.contains("line_spacing="));
        assert!(graph.contains("y_align=font"));
        // The actual render job must contain the exact pre-wrapped caption.
        let mut text_job = None;
        for job in std::fs::read_dir(renders_dir(&root)).unwrap().flatten() {
            for file in std::fs::read_dir(job.path()).unwrap().flatten() {
                if file.file_name().to_string_lossy().starts_with("text")
                    && file.file_name().to_string_lossy().ends_with(".txt")
                {
                    text_job = Some((file.path(), std::fs::read_to_string(file.path()).unwrap()));
                }
            }
        }
        let (text_path, textfile) = text_job.expect("real caption job did not write a textfile");
        assert_eq!(textfile, expected, "render textfile must match shared wrapping");
        let (white, bbox, bands) = white_bbox_from_mp4(&destination, "0.5", 640, 360);
        assert!(white > 100, "caption pixels missing from real render: {white}");
        let bbox = bbox.expect("caption bbox missing");
        assert_eq!(bands.len(), 2, "real render did not preserve two caption lines: {bands:?}");
        assert!(bbox[0] > 0 && bbox[1] > 0 && bbox[2] < 639 && bbox[3] < 359, "caption clipped: {bbox:?}");
        let normalized = serde_json::json!({
            "left": bbox[0] as f64 / 640.0,
            "right": (bbox[2] + 1) as f64 / 640.0,
            "top": bbox[1] as f64 / 360.0,
            "bottom": (bbox[3] + 1) as f64 / 360.0,
            "centerX": (bbox[0] + bbox[2] + 1) as f64 / 2.0 / 640.0,
            "centerY": (bbox[1] + bbox[3] + 1) as f64 / 2.0 / 360.0,
        });
        std::fs::write(
            outputs.join("caption-wrap-summary.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "input": input,
                "expected": expected,
                "expectedLines": expected.lines().count(),
                "textfilePath": text_path,
                "textfileMatches": true,
                "width": 640,
                "height": 360,
                "whitePixels": white,
                "bbox": bbox,
                "normalizedBBox": normalized,
                "lineBands": bands,
                "sizeBytes": result.size_bytes,
                "filterGraphPath": result.filter_graph_path,
            }))
            .unwrap(),
        )
        .unwrap();
    }

    #[tokio::test]
    #[ignore = "runs a real FFmpeg caption safe-area render and writes evidence"]
    async fn caption_safe_area_render_evidence() {
        let evidence = evidence_dir();
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("caption-safe-area-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let input = format!("주문번호 {}", "1".repeat(120));
        let wrapped = wrap_caption_text(&input, 42.0);
        let mut caption = text_clip("caption", 0.0, 2.0);
        caption.pos_y = 0.0;
        caption.text.as_mut().unwrap().content = input.clone();
        caption.text.as_mut().unwrap().font_size = 42.0;
        caption.text.as_mut().unwrap().bold = true;
        let mut project = base_project("caption-safe-area", 1920, 1080, 30);
        project.tracks = vec![StudioTrack {
            id: "t-text".into(),
            kind: StudioTrackKind::Text,
            name: "Captions".into(),
            clips: vec![caption],
            ..StudioTrack::default()
        }];
        normalize_project(&mut project);

        let destination = outputs.join("caption-safe-area.mp4");
        let _ = std::fs::remove_file(&destination);
        let req = StudioRenderRequest {
            project,
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 1920,
            height: 1080,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 6000,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let mut log = Vec::new();
        let result = run_evidence_render(&root, &outputs, "caption-safe-area", &req, &mut log).await;

        // The render job must contain the exact pre-wrapped caption.
        let mut text_job = None;
        for job in std::fs::read_dir(renders_dir(&root)).unwrap().flatten() {
            for file in std::fs::read_dir(job.path()).unwrap().flatten() {
                if file.file_name().to_string_lossy().starts_with("text")
                    && file.file_name().to_string_lossy().ends_with(".txt")
                {
                    text_job = Some((file.path(), std::fs::read_to_string(file.path()).unwrap()));
                }
            }
        }
        let (text_path, textfile) = text_job.expect("real caption job did not write a textfile");
        assert_eq!(textfile, wrapped, "render textfile must match shared wrapping");

        let (white, bbox, bands) = white_bbox_from_mp4(&destination, "0.5", 1920, 1080);
        let bbox = bbox.expect("caption bbox missing");
        // The preview draws a 5% safe-area guide; exported captions must stay
        // inside it with extra room for their background padding.
        let safe_margin_x = 96u32;
        let safe_margin_y = 54u32;
        let edges_touched = bbox[0] == 0 || bbox[1] == 0 || bbox[2] == 1919 || bbox[3] == 1079;
        let inside_safe_area = bbox[0] >= safe_margin_x
            && bbox[2] < 1920 - safe_margin_x
            && bbox[1] >= safe_margin_y
            && bbox[3] < 1080 - safe_margin_y;
        let pass = white > 100 && bands.len() >= 3 && inside_safe_area && !edges_touched;
        let summary = serde_json::json!({
            "input": input,
            "fontSize": 42,
            "bold": true,
            "wrapped": wrapped,
            "wrappedLines": wrapped.lines().count(),
            "textfilePath": text_path,
            "textfileMatches": true,
            "width": 1920,
            "height": 1080,
            "safeAreaInsetPx": { "x": safe_margin_x, "y": safe_margin_y },
            "whitePixels": white,
            "bbox": bbox,
            "bboxNormalized": {
                "left": f64::from(bbox[0]) / 1920.0,
                "right": f64::from(bbox[2] + 1) / 1920.0,
                "top": f64::from(bbox[1]) / 1080.0,
                "bottom": f64::from(bbox[3] + 1) / 1080.0,
            },
            "lineBands": bands,
            "edgesTouched": edges_touched,
            "insideFivePercentSafeArea": inside_safe_area,
            "pass": pass,
            "sizeBytes": result.size_bytes,
            "filterGraphPath": result.filter_graph_path,
            "renderLog": log,
        });
        std::fs::write(
            outputs.join("caption-safe-area-summary.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        assert!(white > 100, "caption pixels missing from real render: {white}");
        assert!(
            bands.len() >= 3,
            "wrapped caption should render at least three lines: {bands:?} ({wrapped:?})"
        );
        assert!(
            !edges_touched,
            "caption was clipped at the frame edge: bbox={bbox:?} ({wrapped:?})"
        );
        assert!(
            inside_safe_area,
            "caption escaped the 5% safe area: bbox={bbox:?} ({wrapped:?})"
        );
    }

    #[tokio::test]
    #[ignore = "runs a real FFmpeg audio-crossfade render and writes evidence"]
    async fn audio_crossfade_render_evidence() {
        let phase = std::env::var("FULLMOON_AUDIO_CROSSFADE_PHASE")
            .unwrap_or_else(|_| "latest".into());
        assert!(
            phase
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'),
            "invalid evidence phase: {phase}"
        );
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&fixtures).unwrap();
        std::fs::create_dir_all(&outputs).unwrap();
        let root = scratch_dir("audio-crossfade-evidence");
        let job = root.join("job");
        std::fs::create_dir_all(&job).unwrap();

        fn read_f32_wav(path: &Path) -> Vec<f32> {
            let bytes = std::fs::read(path).unwrap();
            assert!(
                bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE",
                "expected a RIFF/WAVE file at {}",
                path.display()
            );
            let mut offset = 12_usize;
            let mut data: Option<&[u8]> = None;
            while offset + 8 <= bytes.len() {
                let id = &bytes[offset..offset + 4];
                let len = u32::from_le_bytes(
                    bytes[offset + 4..offset + 8].try_into().unwrap(),
                ) as usize;
                let start = offset + 8;
                let end = start.checked_add(len).expect("wav chunk length overflow");
                assert!(end <= bytes.len(), "truncated wav chunk");
                if id == b"data" {
                    data = Some(&bytes[start..end]);
                    break;
                }
                offset = end + (len & 1);
            }
            let data = data.expect("wav data chunk missing");
            assert_eq!(data.len() % 4, 0, "pcm_f32le samples must be 4 bytes");
            data.chunks_exact(4)
                .map(|chunk| f32::from_le_bytes(chunk.try_into().unwrap()))
                .collect()
        }

        fn tone_amplitude(
            samples: &[f32],
            rate: usize,
            start_sec: f64,
            duration_sec: f64,
            hz: f64,
        ) -> f64 {
            let start = (start_sec * rate as f64).round() as usize;
            let count = (duration_sec * rate as f64).round() as usize;
            let mut sin_sum = 0.0_f64;
            let mut cos_sum = 0.0_f64;
            for index in 0..count {
                let Some(sample) = samples.get((start + index) * 2) else {
                    break;
                };
                let phase = 2.0
                    * std::f64::consts::PI
                    * hz
                    * (start + index) as f64
                    / rate as f64;
                sin_sum += *sample as f64 * phase.sin();
                cos_sum += *sample as f64 * phase.cos();
            }
            let amplitude = 2.0 * (sin_sum * sin_sum + cos_sum * cos_sum).sqrt() / count as f64;
            if amplitude < 1e-6 { 0.0 } else { amplitude }
        }

        let tone_a = fixtures.join("audio-crossfade-440.wav");
        let tone_b = fixtures.join("audio-crossfade-880.wav");
        for (path, hz) in [(&tone_a, 440_u32), (&tone_b, 880_u32)] {
            let source = format!("sine=frequency={hz}:sample_rate=48000:duration=8");
            let output = std::process::Command::new("ffmpeg")
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-nostdin",
                    "-y",
                    "-threads",
                    "1",
                    "-filter_threads",
                    "1",
                    "-f",
                    "lavfi",
                    "-i",
                    source.as_str(),
                    "-af",
                    "volume=2",
                    "-ac",
                    "2",
                    "-c:a",
                    "pcm_f32le",
                ])
                .arg(path)
                .output()
                .expect("ffmpeg tone fixture failed to start");
            assert!(
                output.status.success(),
                "ffmpeg tone fixture failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        let mut audio_a = audio_clip("audio-a", "tone-a", 0.0, 4.0);
        audio_a.volume = 1.0;
        audio_a.ducking = false;
        let mut audio_b = audio_clip("audio-b", "tone-b", 2.0, 4.0);
        audio_b.volume = 1.0;
        audio_b.ducking = false;
        let mut project = base_project("audio-crossfade-evidence", 640, 360, 30);
        project.auto_crossfade = true;
        project.tracks = vec![StudioTrack {
            id: "audio".into(),
            kind: StudioTrackKind::Audio,
            name: "Audio".into(),
            clips: vec![audio_a, audio_b],
            ..StudioTrack::default()
        }];
        normalize_project(&mut project);
        assert_eq!(project.tracks[0].clips[0].crossfade, 2.0);
        assert_eq!(project.tracks[0].clips[1].crossfade, 0.0);

        let mut resolved = HashMap::new();
        resolved.insert(
            "tone-a".into(),
            ResolvedMedia {
                path: tone_a.clone(),
                kind: StudioAssetKind::Audio,
                fps: 0.0,
                duration_sec: 8.0,
                video_duration_sec: 8.0,
                has_audio: true,
                peak: 0.25,
            },
        );
        resolved.insert(
            "tone-b".into(),
            ResolvedMedia {
                path: tone_b.clone(),
                kind: StudioAssetKind::Audio,
                fps: 0.0,
                duration_sec: 8.0,
                video_duration_sec: 8.0,
                has_audio: true,
                peak: 0.25,
            },
        );
        let plan = build_render_plan_with_audio(
            &project, &resolved, &job, 640, 360, 30, 6.0, true, 1.0,
        )
        .unwrap();
        let filter_path = job.join("filter.txt");
        std::fs::write(&filter_path, &plan.script).unwrap();
        let evidence_filter = outputs.join(format!("audio-crossfade-{phase}.filter.txt"));
        std::fs::write(&evidence_filter, &plan.script).unwrap();
        let afade_count = plan.script.matches("afade=").count();
        let graph_uses_preview_crossfade = afade_count == 2
            && plan
                .script
                .contains("afade=t=out:ss=96000:ns=96000")
            && plan.script.contains("afade=t=in:ss=0:ns=96000");

        let wav_path = outputs.join(format!("audio-crossfade-{phase}.wav"));
        let render = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-threads",
                "1",
                "-filter_threads",
                "1",
            ])
            .args(input_args(&plan.inputs, 30))
            .arg("-filter_complex_script")
            .arg(&filter_path)
            .args([
                "-map",
                "[aout]",
                "-vn",
                "-c:a",
                "pcm_f32le",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-t",
                "6.0000",
            ])
            .arg(&wav_path)
            .current_dir(&job)
            .output()
            .expect("ffmpeg audio-crossfade render failed to start");
        assert!(
            render.status.success(),
            "ffmpeg audio-crossfade render failed: {}",
            String::from_utf8_lossy(&render.stderr)
        );

        let samples = read_f32_wav(&wav_path);
        let rate = 48_000_usize;
        assert_eq!(samples.len() % 2, 0);
        let frames = samples.len() / 2;
        assert_eq!(frames, rate * 6, "expected a 6s stereo render, got {frames} frames");

        let window = 0.1_f64;
        let base_a = tone_amplitude(&samples, rate, 0.45, window, 440.0);
        let base_b = tone_amplitude(&samples, rate, 4.95, window, 880.0);
        assert!(base_a > 0.1 && base_b > 0.1, "tone calibration failed: {base_a}, {base_b}");
        let tolerance = 0.012_f64;
        let mut max_delta = 0.0_f64;
        let mut measured_samples = Vec::new();
        for step in 0..10 {
            let time = 2.1 + step as f64 * 0.2;
            let measured_a = tone_amplitude(
                &samples,
                rate,
                time - window / 2.0,
                window,
                440.0,
            );
            let measured_b = tone_amplitude(
                &samples,
                rate,
                time - window / 2.0,
                window,
                880.0,
            );
            let expected_a = base_a * ((4.0 - time) / 2.0).clamp(0.0, 1.0);
            let expected_b = base_b * ((time - 2.0) / 2.0).clamp(0.0, 1.0);
            let delta = (measured_a - expected_a)
                .abs()
                .max((measured_b - expected_b).abs());
            max_delta = max_delta.max(delta);
            measured_samples.push(serde_json::json!({
                "time": time,
                "measuredA": measured_a,
                "expectedA": expected_a,
                "measuredB": measured_b,
                "expectedB": expected_b,
                "maxDelta": delta,
            }));
        }

        let pass = graph_uses_preview_crossfade && max_delta <= tolerance;
        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "renderer": "ffmpeg 7.1.5 build_render_plan_with_audio(audio_only=true) graph",
            "sampleRate": rate,
            "timelineSeconds": 6.0,
            "overlapSeconds": 2.0,
            "clips": {
                "audioA": { "start": 0.0, "duration": 4.0, "toneHz": 440, "crossfade": 2.0 },
                "audioB": { "start": 2.0, "duration": 4.0, "toneHz": 880, "crossfade": 0.0 }
            },
            "expectedEnvelope": "gainA=(4-t)/2, gainB=(t-2)/2 for t in [2,4]",
            "calibration": { "toneAAt0.45s": base_a, "toneBAt4.95s": base_b },
            "graph": {
                "filterPath": evidence_filter.to_string_lossy(),
                "outputWav": wav_path.to_string_lossy(),
                "afadeCount": afade_count,
                "usesPreviewCrossfade": graph_uses_preview_crossfade,
            },
            "tolerance": tolerance,
            "maxAmplitudeDelta": max_delta,
            "pass": pass,
            "samples": measured_samples,
        });
        std::fs::write(
            evidence.join(format!("audio-crossfade-{phase}.json")),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        assert!(
            pass,
            "audio crossfade graph/render diverged from preview: graph={graph_uses_preview_crossfade}, max amplitude delta {max_delta:.4} > tolerance {tolerance:.4}\n{}",
            plan.script
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    #[ignore = "runs a real FFmpeg freeze-hold render and writes evidence"]
    async fn freeze_hold_render_evidence() {
        let phase = std::env::var("FULLMOON_FREEZE_HOLD_PHASE")
            .unwrap_or_else(|_| "latest".into());
        assert!(
            phase
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'),
            "invalid evidence phase: {phase}"
        );
        let evidence = evidence_dir();
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = scratch_dir("freeze-hold-evidence");
        let job = root.join("job");
        std::fs::create_dir_all(&job).unwrap();
        let fixture = outputs.join("freeze-hold-source.mp4");

        // 30s solid color cycling red/green/blue each second plus a 440Hz tone.
        // At source 10.5s the frame is green; at 11.5s it is blue. A frozen
        // hold at sourceStart=10 must keep the green frame for the whole clip
        // and emit silence where the preview pauses the audio element.
        let source = "color=c=red:s=320x180:r=30:d=30,hue=h='mod(floor(t),3)*120'";
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-f",
                "lavfi",
                "-i",
                source,
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=30",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-af",
                "volume=4",
                "-shortest",
                "-movflags",
                "+faststart",
            ])
            .arg(&fixture)
            .status()
            .expect("ffmpeg freeze-hold fixture failed to start");
        assert!(status.success(), "could not create freeze-hold fixture");

        let mut clip = video_clip("hold", Some("src"), 0.0, 2.0);
        clip.source_start = 10.0;
        clip.source_span = 0.0;
        clip.freeze = 2.0;
        let mut project = base_project("freeze-hold-evidence", 320, 180, 30);
        project.tracks.push(StudioTrack {
            id: "video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        });
        normalize_project(&mut project);

        let mut resolved = HashMap::new();
        resolved.insert(
            "src".into(),
            ResolvedMedia {
                path: fixture.clone(),
                kind: StudioAssetKind::Video,
                fps: 30.0,
                duration_sec: 30.0,
                video_duration_sec: 30.0,
                has_audio: true,
                peak: 0.5,
            },
        );
        let plan = build_render_plan(&project, &resolved, &job, 320, 180, 30, 2.0).unwrap();
        let filter_path = outputs.join(format!("freeze-hold-{phase}.filter.txt"));
        std::fs::write(&filter_path, &plan.script).unwrap();
        let cmd_path = outputs.join(format!("freeze-hold-{phase}.cmd"));
        std::fs::write(
            &cmd_path,
            format!(
                "ffmpeg -ss {:.4} -i {} -filter_complex_script {} -map [vout] -map [aout] -c:v libx264 -pix_fmt yuv420p -c:a aac -t 2.0000 {}\n",
                plan.inputs[0].start_sec.unwrap_or(0.0),
                fixture.display(),
                filter_path.display(),
                outputs.join(format!("freeze-hold-{phase}.mp4")).display(),
            ),
        )
        .unwrap();

        let mp4 = outputs.join(format!("freeze-hold-{phase}.mp4"));
        let _ = std::fs::remove_file(&mp4);
        let render = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-threads",
                "1",
                "-filter_threads",
                "1",
            ])
            .args(input_args(&plan.inputs, 30))
            .arg("-filter_complex_script")
            .arg(&filter_path)
            .args([
                "-map",
                "[vout]",
                "-map",
                "[aout]",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-crf",
                "18",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-aac_pns",
                "0",
                "-aac_tns",
                "0",
                "-b:a",
                "128k",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-t",
                "2.0000",
                "-movflags",
                "+faststart",
                "-f",
                "mp4",
            ])
            .arg(&mp4)
            .current_dir(&job)
            .output()
            .expect("ffmpeg freeze-hold render failed to start");
        assert!(
            render.status.success(),
            "ffmpeg freeze-hold render failed: {}",
            String::from_utf8_lossy(&render.stderr)
        );

        // 30 fps: frame 15 = 0.5s and frame 45 = 1.5s inside the 2s hold.
        let frame_a = rgb_frame_from_mp4(&mp4, 15, 320, 180);
        let frame_b = rgb_frame_from_mp4(&mp4, 45, 320, 180);
        let mean_abs_diff = frame_a
            .iter()
            .zip(frame_b.iter())
            .map(|(a, b)| (*a as i32 - *b as i32).abs())
            .sum::<i32>() as f64
            / (frame_a.len().max(1) as f64);
        let center = |frame: &[u8]| -> [u8; 3] {
            let offset = (90 * 320 + 160) * 3;
            [frame[offset], frame[offset + 1], frame[offset + 2]]
        };
        let png_a = outputs.join(format!("freeze-hold-{phase}-0.5s.png"));
        let png_b = outputs.join(format!("freeze-hold-{phase}-1.5s.png"));
        save_mp4_frame_png(&mp4, 15, &png_a);
        save_mp4_frame_png(&mp4, 45, &png_b);

        // The 440Hz tone in the source makes any leak into the hold obvious.
        let (mean_db, max_db) = ffmpeg_mean_max_db(&mp4);
        // Preview holds the frame at sourceStart=10, which is green in the
        // fixture. Compare the rendered hold against that source frame so a
        // missing overlay layer (canvas-only background) cannot pass as frozen.
        let preview_rgb = rgb_at_from_mp4(&fixture, "10.0", 160, 90);
        let center_a = center(&frame_a);
        let center_b = center(&frame_b);
        let matches_preview = |rgb: [u8; 3]| -> bool {
            rgb.iter()
                .zip(preview_rgb.iter())
                .all(|(a, b)| (*a as i32 - *b as i32).abs() <= 20)
        };
        let preview_frame_visible = matches_preview(center_a) && matches_preview(center_b);
        let graph_freezes = plan.script.contains("trim=end_frame=1")
            && plan.script.contains("tpad=stop_mode=clone");
        let graph_silence = plan.script.contains("anullsrc=");
        let frame_frozen = mean_abs_diff <= 1.0;
        let audio_silent = max_db <= -60.0;
        let pass =
            graph_freezes && graph_silence && frame_frozen && audio_silent && preview_frame_visible;

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "renderer": "ffmpeg 7.1.5 build_render_plan() full export graph",
            "fixture": fixture.to_string_lossy(),
            "clip": {
                "sourceStart": 10.0,
                "sourceSpan": 0.0,
                "freeze": 2.0,
                "duration": 2.0,
                "speed": 1.0,
                "previewBaseDuration": 0.0,
                "previewHeldSourceTime": 10.0
            },
            "graph": {
                "filterPath": filter_path.to_string_lossy(),
                "outputMp4": mp4.to_string_lossy(),
                "freezesFirstFrame": graph_freezes,
                "audioSilenceSource": graph_silence
            },
            "measurement": {
                "frameA": {
                    "frame": 15,
                    "time": 0.5,
                    "centerRgb": center_a,
                    "png": png_a.to_string_lossy()
                },
                "frameB": {
                    "frame": 45,
                    "time": 1.5,
                    "centerRgb": center_b,
                    "png": png_b.to_string_lossy()
                },
                "previewSourceFrame": {
                    "sourceTime": 10.0,
                    "centerRgb": preview_rgb
                },
                "previewFrameVisible": preview_frame_visible,
                "meanAbsRgbDiff": mean_abs_diff,
                "audioMeanDb": mean_db,
                "audioMaxDb": max_db
            },
            "expectation": {
                "frameDiffMax": 1.0,
                "audioMaxDbMax": -60.0,
                "preview": "sourceStart=10 (green) held for the full 2s with paused audio"
            },
            "pass": pass
        });
        std::fs::write(
            evidence.join(format!("freeze-hold-{phase}.json")),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "freeze-hold export diverged from preview: frozen={frame_frozen} (diff {mean_abs_diff:.3}), visible={preview_frame_visible} (A={center_a:?} B={center_b:?} expected={preview_rgb:?}), silent={audio_silent} (max {max_db:.1} dB), graphFreezes={graph_freezes}, graphSilence={graph_silence}\n{}",
            plan.script
        );
    }

    #[tokio::test]
    #[ignore = "runs a real FFmpeg auto-crossfade render and writes evidence"]
    async fn auto_crossfade_render_evidence() {
        let phase = std::env::var("FULLMOON_AUTO_CROSSFADE_PHASE")
            .unwrap_or_else(|_| "latest".into());
        assert!(
            phase
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'),
            "invalid evidence phase: {phase}"
        );
        let evidence = evidence_dir();
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("auto-crossfade-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let mut caption_a = text_clip("caption-a", 0.0, 4.0);
        caption_a.pos_y = -0.8;
        caption_a.text.as_mut().unwrap().font_size = 400.0;
        caption_a.text.as_mut().unwrap().color = "#FFFFFFFF".into();
        caption_a.text.as_mut().unwrap().background = "#FFFFFFFF".into();
        caption_a.text.as_mut().unwrap().content = "A".into();
        let mut caption_b = text_clip("caption-b", 1.0, 4.0);
        caption_b.pos_y = 0.8;
        caption_b.text.as_mut().unwrap().font_size = 400.0;
        caption_b.text.as_mut().unwrap().color = "#FFFFFFFF".into();
        caption_b.text.as_mut().unwrap().background = "#FFFFFFFF".into();
        caption_b.text.as_mut().unwrap().content = "B".into();
        let mut reference = text_clip("reference", 0.0, 5.0);
        reference.pos_y = 0.0;
        reference.text.as_mut().unwrap().font_size = 400.0;
        reference.text.as_mut().unwrap().color = "#FFFFFFFF".into();
        reference.text.as_mut().unwrap().background = "#FFFFFFFF".into();
        reference.text.as_mut().unwrap().content = "R".into();

        let mut project = base_project("auto-crossfade", 640, 1000, 30);
        project.auto_crossfade = true;
        project.tracks = vec![
            StudioTrack {
                id: "captions".into(),
                kind: StudioTrackKind::Text,
                name: "Captions".into(),
                clips: vec![caption_a, caption_b],
                ..StudioTrack::default()
            },
            StudioTrack {
                id: "reference".into(),
                kind: StudioTrackKind::Text,
                name: "Reference".into(),
                clips: vec![reference],
                ..StudioTrack::default()
            },
        ];
        normalize_project(&mut project);

        let name = format!("auto-crossfade-{phase}");
        let destination = outputs.join(format!("{name}.mp4"));
        let _ = std::fs::remove_file(&destination);
        let req = StudioRenderRequest {
            project,
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 1000,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3500,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let mut log = Vec::new();
        let result = run_evidence_render(&root, &outputs, &name, &req, &mut log).await;

        let graph_path = outputs.join(format!("{name}.filter.txt"));
        let graph = std::fs::read_to_string(&graph_path).unwrap();
        let graph_uses_preview_2s = graph.matches("sendcmd=f=fade").count() == 2
            && !graph.contains(",fade=t=");

        // 30 fps: frame 60 = 2.0 s, frame 75 = 2.5 s, frame 90 = 3.0 s.
        let mut samples = Vec::new();
        let mut max_delta = 0.0_f64;
        for (frame_index, time, expected_a, expected_b) in [
            (60u32, 2.0_f64, 1.0_f64, 0.5_f64),
            (75, 2.5, 0.75, 0.75),
            (90, 3.0, 0.5, 1.0),
        ] {
            let ((a_lum, reference_lum, b_lum), (a_alpha, reference_alpha, b_alpha)) =
                auto_crossfade_alpha_samples(&destination, frame_index, 640, 1000);
            let delta = (a_alpha - expected_a)
                .abs()
                .max((b_alpha - expected_b).abs());
            max_delta = max_delta.max(delta);
            let png = outputs.join(format!("{name}-{time:.1}s.png"));
            save_mp4_frame_png(&destination, frame_index, &png);
            samples.push(serde_json::json!({
                "time": time,
                "frame": frame_index,
                "luminance": {
                    "captionA": a_lum,
                    "reference": reference_lum,
                    "captionB": b_lum
                },
                "measuredAlpha": {
                    "captionA": a_alpha,
                    "reference": reference_alpha,
                    "captionB": b_alpha
                },
                "previewExpectedAlpha": {
                    "captionA": expected_a,
                    "captionB": expected_b
                },
                "maxAlphaDelta": delta,
                "png": png.to_string_lossy()
            }));
        }

        let summary = serde_json::json!({
            "phase": phase,
            "width": 640,
            "height": 1000,
            "fps": 30,
            "clips": {
                "captionA": { "start": 0.0, "duration": 4.0, "posY": -0.8 },
                "captionB": { "start": 1.0, "duration": 4.0, "posY": 0.8 },
                "reference": { "track": "single clip", "start": 0.0, "duration": 5.0, "posY": 0.0 }
            },
            "overlapSeconds": 3.0,
            "previewCrossfadeCapSeconds": 2.0,
            "expected": "preview fades A over [2,4) and B in over [1,3); FFmpeg must use the same 2s window",
            "filterGraph": {
                "path": graph_path.to_string_lossy(),
                "usesPreview2sWindow": graph_uses_preview_2s
            },
            "samples": samples,
            "maxAlphaDelta": max_delta,
            "output": {
                "videoPath": destination.to_string_lossy(),
                "sizeBytes": result.size_bytes,
                "encoder": result.encoder.clone(),
                "gpu": result.gpu
            }
        });
        std::fs::write(
            evidence.join(format!("{name}.json")),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();

        assert!(
            graph_uses_preview_2s,
            "FFmpeg graph diverged from the preview's 2s auto-crossfade\n{graph}"
        );
        assert!(
            max_delta <= 0.06,
            "rendered caption opacity drifted from preview by {max_delta:.3}"
        );
    }

    #[tokio::test]
    #[ignore = "runs a real FFmpeg HEVC/AV1 uncapped bitrate-ceiling probe"]
    async fn uncapped_codec_bitrate_ceiling_evidence() {
        let evidence_root = evidence_dir();
        let fixtures = evidence_root.join("fixtures");
        ensure_fixtures(&fixtures);
        ensure_noisy_preset_fixture(&fixtures);
        let evidence = evidence_root.join("export-presets");
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("codec-ceiling-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let assets = imported_assets(&root, &fixtures, &["noise-720p30-2s.mp4"]).await;
        let noise = asset_by_name(&assets, "noise-720p30-2s.mp4");
        let tag = std::env::var("FULLMOON_STUDIO_EVIDENCE_TAG").unwrap_or_else(|_| "latest".into());
        let requested_kbps = 1_000u32;
        // A 2s clip with a 2s VBV buffer can borrow one second of headroom.
        // Anything above 2x proves the encoder never received a rate ceiling.
        let ceiling_bps = u64::from(requested_kbps) * 1_000 * 2;
        let mut log = Vec::new();
        let mut cases = Vec::new();
        let mut failures = Vec::new();

        for (label, codec, encoder) in [
            ("hevc", StudioCodec::Hevc, "libx265"),
            ("av1", StudioCodec::Av1, "libaom-av1"),
        ] {
            let name = format!("export-codec-ceiling-{tag}-{label}");
            let destination = outputs.join(format!("{name}.mp4"));
            let _ = std::fs::remove_file(&destination);
            let req = StudioRenderRequest {
                project: simple_project_with_asset(&assets, noise, 1280, 720, 30, 2.0, 1),
                preset: "local".into(),
                codec,
                width: 1280,
                height: 720,
                fps: 30,
                cap_mb: None,
                bitrate_kbps: requested_kbps,
                destination: Some(destination.to_string_lossy().into_owned()),
            };
            let result = run_evidence_render(&root, &outputs, &name, &req, &mut log).await;
            assert_eq!(result.encoder, encoder, "{label} must use its software encoder");
            let probe = ffprobe_info(&destination);
            let video = ffprobe_video_stream(&probe);
            let video_bps = ffprobe_stream_bit_rate(video);
            let format_bps = probe["format"]["bit_rate"]
                .as_str()
                .and_then(|raw| raw.parse::<u64>().ok())
                .unwrap_or(0);
            cases.push(serde_json::json!({
                "case": name,
                "codec": label,
                "encoder": result.encoder,
                "requestedBitrateKbps": requested_kbps,
                "videoBitRateBps": video_bps,
                "formatBitRateBps": format_bps,
                "sizeBytes": result.size_bytes,
                "ffprobe": probe,
            }));
            if video_bps > ceiling_bps {
                failures.push(format!(
                    "{label} video {video_bps} bps > {ceiling_bps} bps (2x {requested_kbps} kbps)"
                ));
            }
        }
        let summary = serde_json::json!({
            "tag": tag,
            "purpose": "uncapped HEVC/AV1 codec branch shared by YouTube/Shorts presets",
            "fixture": "noise-720p30-2s.mp4",
            "requestedBitrateKbps": requested_kbps,
            "thresholdBps": ceiling_bps,
            "cases": cases,
            "renderLog": log,
            "pass": failures.is_empty(),
            "failures": failures,
        });
        std::fs::write(
            outputs.join(format!("codec-bitrate-ceiling-{tag}.json")),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        assert!(failures.is_empty(), "uncapped codec bitrate ceiling failed: {}", failures.join("; "));
    }

    #[tokio::test]
    #[ignore = "runs export preset, codec and size-cap FFmpeg benchmarks"]
    async fn real_export_presets_and_codecs_evidence() {
        let evidence_root = evidence_dir();
        let fixtures = evidence_root.join("fixtures");
        ensure_fixtures(&fixtures);
        let evidence = evidence_root.join("export-presets");
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("preset-render-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let assets = imported_assets(&root, &fixtures, &["clip_a.mp4"]).await;
        let mut log = Vec::new();

        let cases: Vec<(&str, StudioProject, StudioCodec, u32, u32, u32, Option<u32>, u32)> = vec![
            ("youtube-1080p60", simple_project(&assets, 1920, 1080, 60, 1.5, 1), StudioCodec::H264, 1920, 1080, 60, None, 12_000),
            ("youtube-4k60", simple_project(&assets, 3840, 2160, 60, 0.75, 1), StudioCodec::H264, 3840, 2160, 60, None, 40_000),
            ("shorts-9x16", {
                let mut p = simple_project(&assets, 1080, 1920, 60, 1.5, 1);
                p.aspect = "9:16".into();
                for track in &mut p.tracks {
                    for clip in &mut track.clips {
                        clip.background_blur = true;
                    }
                }
                p
            }, StudioCodec::H264, 1080, 1920, 60, None, 10_000),
            // 30 Mbps is intentionally above the cap budget so the 8/25 MB ceilings
            // actually bind. The UI presets request 4/10 Mbps, which are below budget.
            ("discord-8mb", simple_project(&assets, 1280, 720, 30, 12.0, 3), StudioCodec::H264, 1280, 720, 30, Some(8), 30_000),
            ("discord-25mb", simple_project(&assets, 1920, 1080, 30, 12.0, 3), StudioCodec::H264, 1920, 1080, 30, Some(25), 30_000),
            ("clip-sns-300mb", simple_project(&assets, 1280, 720, 60, 2.0, 1), StudioCodec::H264, 1280, 720, 60, Some(300), 12_000),
            ("codec-hevc", simple_project(&assets, 640, 360, 30, 1.0, 1), StudioCodec::Hevc, 640, 360, 30, None, 2_000),
            ("codec-av1", simple_project(&assets, 640, 360, 30, 1.0, 1), StudioCodec::Av1, 640, 360, 30, None, 2_000),
        ];

        for (name, project, codec, width, height, fps, cap_mb, bitrate_kbps) in cases {
            let case_name = format!("export-{name}");
            let destination = outputs.join(format!("{case_name}.mp4"));
            let _ = std::fs::remove_file(&destination);
            let req = StudioRenderRequest {
                project,
                preset: name.into(),
                codec,
                width,
                height,
                fps,
                cap_mb,
                bitrate_kbps,
                destination: Some(destination.to_string_lossy().into_owned()),
            };
            let result = run_evidence_render(&root, &outputs, &case_name, &req, &mut log).await;
            let probe = ffprobe_info(&destination);
            let video = ffprobe_video_stream(&probe);
            let audio = probe["streams"]
                .as_array()
                .and_then(|streams| streams.iter().find(|stream| stream["codec_type"] == "audio"))
                .expect("ffprobe output has no AAC audio stream");
            assert_eq!(video["width"].as_u64(), Some(u64::from(width)), "{name} width");
            assert_eq!(video["height"].as_u64(), Some(u64::from(height)), "{name} height");
            let expected_fps = format!("{fps}/1");
            assert_eq!(video["r_frame_rate"].as_str(), Some(expected_fps.as_str()), "{name} r_frame_rate");
            assert_eq!(video["avg_frame_rate"].as_str(), Some(expected_fps.as_str()), "{name} avg_frame_rate");
            let expected_codec = match codec {
                StudioCodec::H264 => "h264",
                StudioCodec::Hevc => "hevc",
                StudioCodec::Av1 => "av1",
            };
            assert_eq!(video["codec_name"].as_str(), Some(expected_codec), "{name} codec");
            let expected_dar = if height > width { "9:16" } else { "16:9" };
            assert_eq!(video["display_aspect_ratio"].as_str(), Some(expected_dar), "{name} display aspect");
            assert_eq!(audio["codec_name"].as_str(), Some("aac"), "{name} audio codec");
            assert_eq!(audio["sample_rate"].as_str(), Some("48000"), "{name} audio sample rate");
            assert_eq!(audio["channels"].as_u64(), Some(2), "{name} audio channels");
            if name == "youtube-4k60" {
                assert!(video["level"].as_u64().unwrap_or(0) >= 51, "4K60 H.264 level: {video}");
            }
            if name == "shorts-9x16" {
                let graph = std::fs::read_to_string(outputs.join("export-shorts-9x16.filter.txt")).unwrap();
                assert!(graph.contains("boxblur=24:2"), "Shorts preset must export the blurred cover background");
            }
            if name == "codec-hevc" {
                assert!(
                    result.encoder == "libx265" || result.encoder.ends_with("_vaapi"),
                    "unexpected hevc encoder {}",
                    result.encoder
                );
                assert_eq!(video["codec_tag_string"].as_str(), Some("hvc1"), "HEVC MP4 tag");
            }
            if name == "codec-av1" {
                assert!(
                    result.encoder == "libaom-av1" || result.encoder.ends_with("_vaapi"),
                    "unexpected av1 encoder {}",
                    result.encoder
                );
                assert_eq!(video["codec_tag_string"].as_str(), Some("av01"), "AV1 MP4 tag");
            }
            if cap_mb.is_some() {
                if result.gpu {
                    assert_eq!(result.passes, 1, "{name} capped GPU export is single-pass VBR");
                } else {
                    assert_eq!(result.passes, 2, "{name} must use H.264 two-pass");
                }
            }
            if let Some(entry) = log.last_mut() {
                entry["preset"] = serde_json::json!(req.preset);
                entry["requestedBitrateKbps"] = serde_json::json!(bitrate_kbps);
                entry["capMb"] = serde_json::json!(cap_mb);
                entry["videoBitRateBps"] = serde_json::json!(ffprobe_stream_bit_rate(video));
                entry["formatBitRateBps"] = serde_json::json!(probe["format"]["bit_rate"]
                    .as_str()
                    .and_then(|raw| raw.parse::<u64>().ok())
                    .unwrap_or(0));
                entry["ffprobeSummary"] = serde_json::json!({
                    "width": video["width"],
                    "height": video["height"],
                    "rFrameRate": video["r_frame_rate"],
                    "avgFrameRate": video["avg_frame_rate"],
                    "codecName": video["codec_name"],
                    "codecTag": video["codec_tag_string"],
                    "profile": video["profile"],
                    "level": video["level"],
                    "pixFmt": video["pix_fmt"],
                    "displayAspectRatio": video["display_aspect_ratio"],
                    "audioCodec": audio["codec_name"],
                    "audioSampleRate": audio["sample_rate"],
                    "audioChannels": audio["channels"],
                });
            }
        }
        let summary = serde_json::json!({
            "note": "Discord probes set 30 Mbps to force the 8/25 MB cap budget; the UI model requests 4/10 Mbps, both below the cap budget.",
            "cases": log,
        });
        std::fs::write(
            evidence.join("export-presets-summary.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
    }

    #[tokio::test]
    #[ignore = "runs a real VA-API hardware encode and writes evidence"]
    async fn real_vaapi_gpu_encode_evidence() {
        if std::env::var("FULLMOON_STUDIO_VAAPI").as_deref() != Ok("1") {
            eprintln!("skipped: FULLMOON_STUDIO_VAAPI=1 is required for the VA-API boundary");
            return;
        }
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        ensure_fixtures(&fixtures);
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("vaapi-render-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let assets = imported_assets(&root, &fixtures, &["clip_a.mp4"]).await;
        let device = vaapi_device().expect("VA-API render node must be readable");
        let mut log = Vec::new();

        let gpu_destination = outputs.join("vaapi-h264.mp4");
        let _ = std::fs::remove_file(&gpu_destination);
        let gpu_req = StudioRenderRequest {
            project: simple_project(&assets, 1280, 720, 30, 3.0, 1),
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 1280,
            height: 720,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 6_000,
            destination: Some(gpu_destination.to_string_lossy().into_owned()),
        };
        let gpu = run_evidence_render(&root, &outputs, "vaapi-h264", &gpu_req, &mut log).await;
        assert_eq!(gpu.encoder, "h264_vaapi", "uncapped H.264 did not pick VA-API");
        assert!(gpu.gpu, "VA-API encode must report gpu=true");
        let vaapi_graph = PathBuf::from(&gpu.filter_graph_path)
            .parent()
            .map(|dir| dir.join("filter-vaapi.txt"))
            .unwrap();
        assert!(vaapi_graph.is_file(), "VA-API upload script was not written");
        let vaapi_script = std::fs::read_to_string(&vaapi_graph).unwrap();
        assert!(vaapi_script.contains(";[vout]format=nv12,hwupload[vout_vaapi]"));
        let _ = std::fs::copy(&vaapi_graph, outputs.join("vaapi-h264.filter-vaapi.txt"));
        let _ = std::fs::copy(
            PathBuf::from(&gpu.filter_graph_path),
            outputs.join("vaapi-h264.filter.txt"),
        );

        // Same timeline through the capped software two-pass path as a CPU reference.
        let cpu_destination = outputs.join("vaapi-cpu-reference.mp4");
        let _ = std::fs::remove_file(&cpu_destination);
        let cpu_req = StudioRenderRequest {
            project: simple_project(&assets, 1280, 720, 30, 3.0, 1),
            preset: "discord-25mb".into(),
            codec: StudioCodec::H264,
            width: 1280,
            height: 720,
            fps: 30,
            cap_mb: Some(25),
            bitrate_kbps: 6_000,
            destination: Some(cpu_destination.to_string_lossy().into_owned()),
        };
        let cpu = run_evidence_render(&root, &outputs, "vaapi-cpu-reference", &cpu_req, &mut log).await;
        assert_eq!(cpu.encoder, "libx264");
        assert!(!cpu.gpu);
        assert_eq!(cpu.passes, 2);

        let ssim = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "info", "-i"])
            .arg(&cpu_destination)
            .arg("-i")
            .arg(&gpu_destination)
            .args(["-lavfi", "[0:v][1:v]ssim", "-f", "null", "-"])
            .output()
            .expect("ffmpeg ssim failed to start");
        let stderr = String::from_utf8_lossy(&ssim.stderr);
        let ssim_line = stderr
            .lines()
            .find(|line| line.contains("SSIM") && line.contains("All:"))
            .map(|line| line.trim().to_string())
            .unwrap_or_else(|| panic!("ssim output missing: {stderr}"));
        let ssim_all: f64 = ssim_line
            .split("All:")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|value| value.parse::<f64>().ok())
            .expect("ssim All value");
        assert!(
            ssim_all > 0.90,
            "VA-API output diverged from the CPU reference: SSIM {ssim_all}"
        );

        let summary = serde_json::json!({
            "device": device,
            "gpuEncoder": gpu.encoder,
            "cpuEncoder": cpu.encoder,
            "ssimAll": ssim_all,
            "ssimLine": ssim_line,
            "cases": log,
        });
        std::fs::write(
            outputs.join("vaapi-evidence-summary.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
    }

    #[tokio::test]
    #[ignore = "runs a real capped GPU-first VA-API encode plus a software 2-pass reference"]
    async fn real_vaapi_capped_gpu_evidence() {
        if std::env::var("FULLMOON_STUDIO_VAAPI_CAP").as_deref() != Ok("1") {
            eprintln!("skipped: FULLMOON_STUDIO_VAAPI_CAP=1 is required");
            return;
        }
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        ensure_fixtures(&fixtures);
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("vaapi-capped-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let assets = imported_assets(&root, &fixtures, &["clip_a.mp4"]).await;
        let mut log = Vec::new();
        let cap_mb = 2u32;

        let gpu_destination = outputs.join("vaapi-capped-gpu.mp4");
        let _ = std::fs::remove_file(&gpu_destination);
        let gpu_req = StudioRenderRequest {
            project: simple_project(&assets, 1280, 720, 30, 6.0, 2),
            preset: "discord-8mb".into(),
            codec: StudioCodec::H264,
            width: 1280,
            height: 720,
            fps: 30,
            cap_mb: Some(cap_mb),
            bitrate_kbps: 30_000,
            destination: Some(gpu_destination.to_string_lossy().into_owned()),
        };
        let gpu = run_evidence_render(&root, &outputs, "vaapi-capped-gpu", &gpu_req, &mut log).await;
        assert_eq!(gpu.encoder, "h264_vaapi", "capped H.264 did not try VA-API first");
        assert!(gpu.gpu, "capped VA-API encode must report gpu=true");
        assert_eq!(gpu.passes, 1);
        assert!(gpu.size_bytes <= u64::from(cap_mb) * 1_000_000);

        // Same request with VA-API disabled: software two-pass must still honor the cap.
        std::env::set_var("FULLMOON_VAAPI_DEVICE", "");
        let software_destination = outputs.join("vaapi-capped-software.mp4");
        let _ = std::fs::remove_file(&software_destination);
        let software_req = StudioRenderRequest {
            destination: Some(software_destination.to_string_lossy().into_owned()),
            ..gpu_req
        };
        let software =
            run_evidence_render(&root, &outputs, "vaapi-capped-software", &software_req, &mut log).await;
        std::env::remove_var("FULLMOON_VAAPI_DEVICE");
        assert_eq!(software.encoder, "libx264");
        assert!(!software.gpu);
        assert_eq!(software.passes, 2);
        assert!(software.size_bytes <= u64::from(cap_mb) * 1_000_000);

        let ssim = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "info", "-i"])
            .arg(&software_destination)
            .arg("-i")
            .arg(&gpu_destination)
            .args(["-lavfi", "[0:v][1:v]ssim", "-f", "null", "-"])
            .output()
            .expect("ffmpeg ssim failed to start");
        let stderr = String::from_utf8_lossy(&ssim.stderr);
        let ssim_line = stderr
            .lines()
            .find(|line| line.contains("SSIM") && line.contains("All:"))
            .map(|line| line.trim().to_string())
            .unwrap_or_else(|| panic!("ssim output missing: {stderr}"));
        let ssim_all: f64 = ssim_line
            .split("All:")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|value| value.parse::<f64>().ok())
            .expect("ssim All value");
        assert!(
            ssim_all > 0.90,
            "capped VA-API output diverged from the software 2-pass reference: SSIM {ssim_all}"
        );

        // Tight short cap: the hardware VBR burst can overshoot a 1MB budget, which
        // exercises the shrink retry (and the software 2-pass fallback if needed).
        let tight_destination = outputs.join("vaapi-capped-tight.mp4");
        let _ = std::fs::remove_file(&tight_destination);
        let tight_req = StudioRenderRequest {
            project: simple_project(&assets, 1280, 720, 30, 1.0, 1),
            preset: "discord-8mb".into(),
            codec: StudioCodec::H264,
            width: 1280,
            height: 720,
            fps: 30,
            cap_mb: Some(1),
            bitrate_kbps: 30_000,
            destination: Some(tight_destination.to_string_lossy().into_owned()),
        };
        let tight =
            run_evidence_render(&root, &outputs, "vaapi-capped-tight", &tight_req, &mut log).await;
        assert!(tight.size_bytes <= 1_000_000, "tight cap was not enforced");
        assert!(
            tight.gpu || (tight.encoder == "libx264" && tight.passes == 2),
            "tight capped export must be a GPU single pass or the software 2-pass fallback"
        );

        std::fs::write(
            outputs.join("vaapi-capped-summary.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "capMb": cap_mb,
                "ssimAll": ssim_all,
                "ssimLine": ssim_line,
                "cases": log,
            }))
            .unwrap(),
        )
        .unwrap();
    }

    #[tokio::test]
    #[ignore = "runs real 1080p/25MB and 30s UI-shaped capped exports with GPU and software references"]
    async fn real_vaapi_capped_hd_long_evidence() {
        if std::env::var("FULLMOON_STUDIO_VAAPI_HD").as_deref() != Ok("1") {
            eprintln!("skipped: FULLMOON_STUDIO_VAAPI_HD=1 is required");
            return;
        }
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        ensure_fixtures(&fixtures);
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("vaapi-hd-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let assets = imported_assets(&root, &fixtures, &["clip_a.mp4"]).await;
        let mut log = Vec::new();

        // 1) The exact UI `discord-25mb` request: 1080p30, 12s, 25MB cap, 10 Mbps.
        let hd_gpu_dest = outputs.join("vaapi-hd25-gpu.mp4");
        let _ = std::fs::remove_file(&hd_gpu_dest);
        let hd_gpu_req = StudioRenderRequest {
            project: simple_project(&assets, 1920, 1080, 30, 12.0, 3),
            preset: "discord-25mb".into(),
            codec: StudioCodec::H264,
            width: 1920,
            height: 1080,
            fps: 30,
            cap_mb: Some(25),
            bitrate_kbps: 10_000,
            destination: Some(hd_gpu_dest.to_string_lossy().into_owned()),
        };
        let hd_gpu =
            run_evidence_render(&root, &outputs, "vaapi-hd25-gpu", &hd_gpu_req, &mut log).await;
        assert_eq!(hd_gpu.encoder, "h264_vaapi", "1080p capped export must try VA-API first");
        assert!(hd_gpu.gpu && hd_gpu.passes == 1);
        assert!(hd_gpu.size_bytes <= 25_000_000);

        // 2) Same UI request with VA-API disabled: software 2-pass reference.
        std::env::set_var("FULLMOON_VAAPI_DEVICE", "");
        let hd_sw_dest = outputs.join("vaapi-hd25-software.mp4");
        let _ = std::fs::remove_file(&hd_sw_dest);
        let hd_sw_req = StudioRenderRequest {
            destination: Some(hd_sw_dest.to_string_lossy().into_owned()),
            ..hd_gpu_req
        };
        let hd_sw =
            run_evidence_render(&root, &outputs, "vaapi-hd25-software", &hd_sw_req, &mut log).await;
        std::env::remove_var("FULLMOON_VAAPI_DEVICE");
        assert_eq!(hd_sw.encoder, "libx264");
        assert!(!hd_sw.gpu && hd_sw.passes == 2);
        assert!(hd_sw.size_bytes <= 25_000_000);

        let ssim = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "info", "-i"])
            .arg(&hd_sw_dest)
            .arg("-i")
            .arg(&hd_gpu_dest)
            .args(["-lavfi", "[0:v][1:v]ssim", "-f", "null", "-"])
            .output()
            .expect("ffmpeg ssim failed to start");
        let stderr = String::from_utf8_lossy(&ssim.stderr);
        let ssim_line = stderr
            .lines()
            .find(|line| line.contains("SSIM") && line.contains("All:"))
            .map(|line| line.trim().to_string())
            .unwrap_or_else(|| panic!("ssim output missing: {stderr}"));
        let ssim_all: f64 = ssim_line
            .split("All:")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|value| value.parse::<f64>().ok())
            .expect("ssim All value");
        assert!(ssim_all > 0.90, "1080p capped VA-API diverged: SSIM {ssim_all}");

        // 3) Long 30s timeline with the UI `discord-8mb` request (4 Mbps request,
        //    8MB cap -> the cap budget binds to ~1877 kbps).
        let long_dest = outputs.join("vaapi-long30-gpu.mp4");
        let _ = std::fs::remove_file(&long_dest);
        let long_req = StudioRenderRequest {
            project: simple_project(&assets, 1280, 720, 30, 30.0, 6),
            preset: "discord-8mb".into(),
            codec: StudioCodec::H264,
            width: 1280,
            height: 720,
            fps: 30,
            cap_mb: Some(8),
            bitrate_kbps: 4_000,
            destination: Some(long_dest.to_string_lossy().into_owned()),
        };
        let long = run_evidence_render(&root, &outputs, "vaapi-long30-gpu", &long_req, &mut log).await;
        assert!(long.size_bytes <= 8_000_000, "30s export exceeded the 8MB cap");
        assert!(
            long.gpu || (long.encoder == "libx264" && long.passes == 2),
            "30s capped export must be a GPU single pass or the software 2-pass fallback"
        );

        // 4) 1080p30 30s with the same 25MB cap: the cap budget binds to ~6.1 Mbps.
        let hd_long_dest = outputs.join("vaapi-hd25-long30-gpu.mp4");
        let _ = std::fs::remove_file(&hd_long_dest);
        let hd_long_req = StudioRenderRequest {
            project: simple_project(&assets, 1920, 1080, 30, 30.0, 6),
            preset: "discord-25mb".into(),
            codec: StudioCodec::H264,
            width: 1920,
            height: 1080,
            fps: 30,
            cap_mb: Some(25),
            bitrate_kbps: 10_000,
            destination: Some(hd_long_dest.to_string_lossy().into_owned()),
        };
        let hd_long = run_evidence_render(
            &root,
            &outputs,
            "vaapi-hd25-long30-gpu",
            &hd_long_req,
            &mut log,
        )
        .await;
        assert!(hd_long.size_bytes <= 25_000_000, "1080p 30s export exceeded the 25MB cap");
        assert!(
            hd_long.gpu || (hd_long.encoder == "libx264" && hd_long.passes == 2),
            "1080p 30s capped export must be a GPU single pass or the software 2-pass fallback"
        );

        std::fs::write(
            outputs.join("vaapi-hd-long-summary.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "ssimAll": ssim_all,
                "ssimLine": ssim_line,
                "cases": log,
            }))
            .unwrap(),
        )
        .unwrap();
    }

    #[tokio::test]
    #[ignore = "runs a real software-fallback render when VA-API is unavailable"]
    async fn real_vaapi_fallback_evidence() {
        if std::env::var("FULLMOON_STUDIO_VAAPI_FALLBACK").as_deref() != Ok("1") {
            eprintln!("skipped: FULLMOON_STUDIO_VAAPI_FALLBACK=1 is required");
            return;
        }
        // Simulates an unreadable /dev/dri/renderD* node: discovery must decline
        // instead of failing the export, and the render must land on libx264.
        std::env::set_var("FULLMOON_VAAPI_DEVICE", "");
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        ensure_fixtures(&fixtures);
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("vaapi-fallback-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let assets = imported_assets(&root, &fixtures, &["clip_a.mp4"]).await;
        let destination = outputs.join("vaapi-fallback-h264.mp4");
        let _ = std::fs::remove_file(&destination);
        let req = StudioRenderRequest {
            project: simple_project(&assets, 1280, 720, 30, 2.0, 1),
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 1280,
            height: 720,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 6_000,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let mut log = Vec::new();
        let result = run_evidence_render(&root, &outputs, "vaapi-fallback-h264", &req, &mut log).await;
        std::env::remove_var("FULLMOON_VAAPI_DEVICE");
        assert!(!result.gpu, "VA-API must not be selected when the render node is unavailable");
        assert_eq!(result.encoder, "libx264");
        assert!(ffprobe_info(&destination)["streams"][0]["codec_name"] == "h264");
        std::fs::write(
            outputs.join("vaapi-fallback-summary.json"),
            serde_json::to_vec_pretty(&serde_json::json!({ "cases": log, "vaapiDevice": null })).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn emoji_clusters_wrap_identically_to_preview() {
        let family = "👨‍👩‍👧‍👦";
        let flag = "🇰🇷";
        let heart = "❤️";
        let thumb = "👍🏽";
        let keycap = "1️⃣";
        let technologist = "👩‍💻";

        assert_eq!(wrap_caption_text(&family.repeat(12), 42.0), family.repeat(12));
        let fam_lines: Vec<String> = wrap_caption_text(&family.repeat(40), 42.0)
            .split('\n')
            .map(str::to_string)
            .collect();
        assert_eq!(
            fam_lines.iter().map(|l| l.chars().count()).collect::<Vec<_>>(),
            vec![210, 70]
        );
        assert_eq!(fam_lines.join(""), family.repeat(40));
        assert!(fam_lines
            .iter()
            .all(|l| !l.starts_with('\u{200d}') && !l.ends_with('\u{200d}')));

        let flag_lines: Vec<String> = wrap_caption_text(&flag.repeat(40), 42.0)
            .split('\n')
            .map(str::to_string)
            .collect();
        assert_eq!(
            flag_lines.iter().map(|l| l.chars().count()).collect::<Vec<_>>(),
            vec![60, 20]
        );
        assert_eq!(flag_lines.join(""), flag.repeat(40));

        let heart_lines: Vec<String> = wrap_caption_text(&heart.repeat(31), 42.0)
            .split('\n')
            .map(str::to_string)
            .collect();
        assert_eq!(
            heart_lines.iter().map(|l| l.chars().count()).collect::<Vec<_>>(),
            vec![60, 2]
        );
        assert_eq!(heart_lines.join(""), heart.repeat(31));

        let thumb_lines: Vec<String> = wrap_caption_text(&thumb.repeat(31), 42.0)
            .split('\n')
            .map(str::to_string)
            .collect();
        assert_eq!(
            thumb_lines.iter().map(|l| l.chars().count()).collect::<Vec<_>>(),
            vec![60, 2]
        );
        assert_eq!(thumb_lines.join(""), thumb.repeat(31));

        let tech_lines: Vec<String> = wrap_caption_text(&technologist.repeat(31), 42.0)
            .split('\n')
            .map(str::to_string)
            .collect();
        assert_eq!(
            tech_lines.iter().map(|l| l.chars().count()).collect::<Vec<_>>(),
            vec![90, 3]
        );
        assert_eq!(tech_lines.join(""), technologist.repeat(31));

        assert_eq!(wrap_caption_text(&keycap.repeat(5), 42.0), keycap.repeat(5));
        let korean = "가".repeat(80);
        assert_eq!(
            wrap_caption_text(&korean, 42.0),
            format!("{}\n{}\n{}", "가".repeat(35), "가".repeat(35), "가".repeat(10))
        );
    }
    #[tokio::test]
    #[ignore = "runs a real 190s preview-trim + render and writes long-timeline evidence"]
    async fn long_timeline_preview_trim_evidence() {
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        ensure_fixtures(&fixtures);
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = evidence.join("long-timeline-root");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let assets = imported_assets(&root, &fixtures, &["long-noise-190s.wav"]).await;
        let asset_id = asset_by_name(&assets, "long-noise-190s.wav").id.clone();
        let mut clip = audio_clip("clip", &asset_id, 0.0, 190.0);
        clip.volume = 1.0;
        clip.normalize = true;
        let mut project = base_project("long-timeline", 320, 320, 15);
        project.assets = assets.clone();
        project.tracks = vec![StudioTrack {
            id: "t-audio".into(),
            kind: StudioTrackKind::Audio,
            name: "Audio".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        }];
        normalize_project(&mut project);
        assert_eq!(project_duration(&project), 190.0);

        // The old 180s ceiling returned unity instantly here. The deadline-aware
        // probe must now produce the same delivery trim as the real export.
        let started = Instant::now();
        let preview = preview_trim_core(&project, false, &root).await.unwrap();
        let preview_ms = started.elapsed().as_millis() as u64;
        assert!(preview.has_audio, "long timeline must report audio");
        assert!(preview.probed, "360s ceiling must let a 190s timeline probe");
        assert!(
            preview.audio_trim < 1.0,
            "normalized white noise needs a delivery trim"
        );
        assert!(
            preview_ms < 30_000,
            "preview trim must stay inside the bounded window: {preview_ms}ms"
        );

        let destination = outputs.join("long-timeline-190s.mp4");
        let _ = std::fs::remove_file(&destination);
        let req = StudioRenderRequest {
            project: project.clone(),
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 320,
            height: 320,
            fps: 15,
            cap_mb: None,
            bitrate_kbps: 500,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let started = Instant::now();
        let rendered = render_core(&req, &root, |_| {}).await.unwrap();
        let render_ms = started.elapsed().as_millis() as u64;
        assert!(rendered.audio_trim < 1.0, "export trim must be active");
        assert!(
            (preview.audio_trim - rendered.audio_trim).abs() < 1e-12,
            "preview trim {} != export trim {}",
            preview.audio_trim,
            rendered.audio_trim
        );
        let true_peak = ffmpeg_true_peak_db_async(
            Path::new("ffmpeg"),
            &destination,
            Duration::from_secs(300),
            None,
        )
        .await
        .unwrap();
        assert!(
            true_peak < 0.0,
            "rendered AAC true peak {true_peak} dBFS must stay below 0 dBFS"
        );
        let settings = clips::load_settings().await;
        let probe = probe_media(&settings, &destination, StudioAssetKind::Video)
            .await
            .unwrap();
        assert!(
            (probe.duration_sec - 190.0).abs() < 0.25,
            "output duration drifted: {}",
            probe.duration_sec
        );
        assert_eq!(
            (probe.width, probe.height),
            (320, 320),
            "output dimensions drifted"
        );
        assert!(rendered.size_bytes > 0);
        let log = serde_json::json!({
            "at": "2026-12-28",
            "durationSec": 190.0,
            "project": {"width": 320, "height": 320, "fps": 15},
            "previewDurationCeilingSec": AUDIO_PREVIEW_TRIM_MAX_DURATION,
            "previewTimeoutSec": AUDIO_PREVIEW_TRIM_TIMEOUT.as_secs(),
            "previewTrim": preview.audio_trim,
            "previewProbed": preview.probed,
            "previewMs": preview_ms,
            "exportTrim": rendered.audio_trim,
            "trimsMatch": true,
            "truePeakDb": true_peak,
            "outputDurationSec": probe.duration_sec,
            "outputWidth": probe.width,
            "outputHeight": probe.height,
            "renderMs": render_ms,
            "sizeBytes": rendered.size_bytes,
            "output": destination.to_string_lossy(),
        });
        std::fs::write(
            evidence.join("long-timeline-preview-trim.json"),
            serde_json::to_vec_pretty(&log).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn cancelled_render_kills_ffmpeg_and_removes_scratch_outputs() {
        let root = scratch_dir("cancel-after");
        let fixtures = scratch_dir("cancel-fixture");
        let outputs = scratch_dir("cancel-output");
        let png = fixtures.join("white.png");
        ensure_solid_png(&png, "white", 64, 64);
        let assets = imported_assets(&root, &fixtures, &["white.png"]).await;

        let mut project = base_project("cancel-after", 1920, 1080, 60);
        project.assets = assets.clone();
        let mut clip = image_clip("long-image", &assets[0].id, 0.0, 60.0);
        clip.source_span = 60.0;
        project.tracks.push(StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "Video".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        });
        normalize_project(&mut project);
        let destination = outputs.join("cancelled.mp4");
        std::fs::write(&destination, b"previous export").unwrap();
        let req = StudioRenderRequest {
            project,
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 1920,
            height: 1080,
            fps: 60,
            cap_mb: None,
            bitrate_kbps: 12_000,
            destination: Some(destination.to_string_lossy().into_owned()),
        };

        let render_id = "cancel-after-render";
        let cancel = register_render_cancel(render_id);
        let progress_seen = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let progress_flag = Arc::clone(&progress_seen);
        let started = Instant::now();
        let error = render_core_with_cancel(
            &req,
            &root,
            move |pct| {
                if pct > 0 {
                    progress_flag.store(true, Ordering::SeqCst);
                    request_render_cancel(render_id);
                }
            },
            Some(cancel),
        )
        .await
        .expect_err("a cancelled render must not return a result");
        finish_render_cancel(render_id);
        let elapsed_ms = started.elapsed().as_millis() as u64;

        assert!(matches!(error, Error::Cancelled), "unexpected error: {error}");
        assert!(
            progress_seen.load(Ordering::SeqCst),
            "cancellation must interrupt an encode that has started"
        );
        assert_eq!(
            std::fs::read(&destination).unwrap(),
            b"previous export",
            "cancelling must not overwrite an existing destination"
        );
        let partial_outputs: Vec<String> = std::fs::read_dir(&outputs)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".fullmoon-render-"))
            .collect();
        let leftover_job_dirs: Vec<String> = std::fs::read_dir(renders_dir(&root))
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        assert!(partial_outputs.is_empty(), "partial MP4 leaked: {partial_outputs:?}");
        assert!(leftover_job_dirs.is_empty(), "render scratch leaked: {leftover_job_dirs:?}");
        assert!(elapsed_ms < 20_000, "cancel took too long: {elapsed_ms}ms");

        let evidence = serde_json::json!({
            "error": error.to_string(),
            "progressObserved": progress_seen.load(Ordering::SeqCst),
            "elapsedMs": elapsed_ms,
            "existingDestinationPreserved": true,
            "partialOutputs": partial_outputs,
            "leftoverJobDirs": leftover_job_dirs,
        });
        std::fs::write(
            evidence_dir().join("render-cancel-backend-after.json"),
            serde_json::to_vec_pretty(&evidence).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&fixtures);
        let _ = std::fs::remove_dir_all(&outputs);
    }

    fn list_hidden_proxy_files(root: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(proxies_dir(root))
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .filter(|name| name.starts_with('.') && name.ends_with(".mp4"))
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    fn ffprobe_json(path: &Path) -> serde_json::Value {
        let output = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
            ])
            .arg(path)
            .output()
            .expect("ffprobe failed to start");
        assert!(
            output.status.success(),
            "ffprobe failed for {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).expect("ffprobe returned invalid JSON")
    }

    /// Regression (R7): cancelling an active proxy transcode must kill FFmpeg
    /// and remove the hidden partial MP4. A successful retry must still produce
    /// a real 480p H.264 proxy with audio that ffprobe can validate.
    #[tokio::test]
    async fn r7_proxy_transcode_cancel_removes_partial_temp_and_success_verifies_with_ffprobe() {
        let root = scratch_dir("r7-proxy-cancel");
        let fixtures = root.join("fixtures");
        std::fs::create_dir_all(&fixtures).unwrap();
        let evidence = evidence_dir();

        let source = fixtures.join("한글 리플레이 전환.mp4");
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=3840x2160:r=60:d=4",
                "-an",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-crf",
                "30",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&source)
            .status()
            .expect("ffmpeg long fixture generation failed to start");
        assert!(status.success(), "long proxy fixture generation failed");

        let source_probe = ffprobe_json(&source);
        let source_stream = source_probe["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stream| stream["codec_type"] == "video")
            .expect("source fixture must have a video stream");
        assert_eq!(source_stream["width"].as_u64(), Some(3840));
        assert_eq!(source_stream["height"].as_u64(), Some(2160));

        let mut imported = import_media_in(&root, &[source.to_string_lossy().into_owned()])
            .await
            .unwrap();
        let asset = imported.assets.remove(0);
        assert_eq!(asset.kind, StudioAssetKind::Video);
        assert_eq!((asset.width, asset.height), (3840, 2160));

        let proxies = proxies_dir(&root);
        let key = sanitize_key(&asset.id, "asset");
        let temp_prefix = format!(".{key}-480-");
        let cache = proxies.join(format!("{key}-480.mp4"));
        let root_for_task = root.clone();
        let asset_for_task = asset.clone();
        let started = Instant::now();
        let task =
            tokio::spawn(async move { proxy_for(&root_for_task, &asset_for_task, 480).await });

        let mut observed_temp = None;
        let mut observed_bytes = 0u64;
        while started.elapsed() < Duration::from_secs(15) {
            if let Ok(entries) = std::fs::read_dir(&proxies) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.starts_with(&temp_prefix) && name.ends_with(".mp4") {
                        let path = entry.path();
                        let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                        if len > 0 {
                            observed_temp = Some(path);
                            observed_bytes = len;
                            break;
                        }
                    }
                }
            }
            if observed_temp.is_some() {
                break;
            }
            if task.is_finished() {
                let outcome = task.await;
                panic!(
                    "proxy transcode finished before cancellation could be exercised: {outcome:?}"
                );
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let temp_path = observed_temp.expect("proxy transcode never created a partial temp file");
        let temp_name = temp_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let elapsed_before_cancel_ms = started.elapsed().as_millis() as u64;

        task.abort();
        let joined = task.await;
        assert!(
            joined.is_err() && joined.unwrap_err().is_cancelled(),
            "proxy task must be cancelled while FFmpeg is active"
        );
        tokio::time::sleep(Duration::from_millis(350)).await;

        let leftovers = list_hidden_proxy_files(&root);
        let cancel_evidence = serde_json::json!({
            "source": {
                "path": source.to_string_lossy(),
                "width": source_stream["width"],
                "height": source_stream["height"],
                "durationSec": source_probe["format"]["duration"],
            },
            "tempObserved": temp_name,
            "tempBytesBeforeCancel": observed_bytes,
            "elapsedBeforeCancelMs": elapsed_before_cancel_ms,
            "taskCancelled": true,
            "leftoverTempFiles": leftovers,
            "cacheCreatedAfterCancel": cache.exists(),
        });
        std::fs::write(
            evidence.join("proxy-cancel-observed.json"),
            serde_json::to_vec_pretty(&cancel_evidence).unwrap(),
        )
        .unwrap();
        assert!(
            leftovers.is_empty(),
            "cancelled proxy transcode leaked temporary MP4 files: {leftovers:?}"
        );
        assert!(
            !cache.exists(),
            "cancelled proxy must not publish a cache file"
        );

        let small = fixtures.join("한글 리플레이 정상.mp4");
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=1280x720:r=30:d=1.2",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=1.2",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "64k",
                "-shortest",
                "-movflags",
                "+faststart",
            ])
            .arg(&small)
            .status()
            .expect("ffmpeg small fixture generation failed to start");
        assert!(status.success(), "small proxy fixture generation failed");
        let mut imported_small = import_media_in(&root, &[small.to_string_lossy().into_owned()])
            .await
            .unwrap();
        let small_asset = imported_small.assets.remove(0);
        let (proxy_path, cached) = proxy_for(&root, &small_asset, 480).await.unwrap();
        assert!(!cached, "first proxy encode must not report a cache hit");
        assert!(proxy_path.is_file(), "proxy output was not written");
        assert!(
            list_hidden_proxy_files(&root).is_empty(),
            "completed proxy left a hidden temp file behind"
        );
        let proxy_probe = ffprobe_json(&proxy_path);
        let video = proxy_probe["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stream| stream["codec_type"] == "video")
            .expect("proxy must contain a video stream");
        let audio = proxy_probe["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stream| stream["codec_type"] == "audio")
            .expect("proxy must contain an audio stream");
        assert_eq!(video["codec_name"], "h264");
        // 1280x720 scaled to height 480 keeps aspect with an even width.
        assert_eq!(video["width"].as_u64(), Some(854));
        assert_eq!(video["height"].as_u64(), Some(480));
        assert_eq!(audio["codec_name"], "aac");
        let duration: f64 = proxy_probe["format"]["duration"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            (duration - 1.2).abs() < 0.2,
            "proxy duration drifted: {duration}"
        );
        let (cached_path, hit) = proxy_for(&root, &small_asset, 480).await.unwrap();
        assert!(
            hit && cached_path == proxy_path,
            "second proxy request must hit the cache"
        );

        std::fs::write(
            evidence.join("proxy-output-ffprobe.json"),
            serde_json::to_vec_pretty(&proxy_probe).unwrap(),
        )
        .unwrap();
        std::fs::write(
            evidence.join("proxy-success-observed.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "asset": small_asset.name,
                "proxy": proxy_path.to_string_lossy(),
                "cached": hit,
                "codec": video["codec_name"],
                "width": video["width"],
                "height": video["height"],
                "audioCodec": audio["codec_name"],
                "durationSec": duration,
                "hiddenTemps": list_hidden_proxy_files(&root),
            }))
            .unwrap(),
        )
        .unwrap();

        let _ = std::fs::remove_dir_all(&root);
    }

    /// Regression (R9): a valid font path containing Korean, spaces, and
    /// FFmpeg filtergraph/option metacharacters must render through the
    /// production drawtext option builder. The rendered frame is compared to
    /// the same font copied under a safe name so a silent fallback font
    /// cannot mask a broken escape.
    #[test]
    fn r9_fontfile_escaping_handles_unicode_spaces_and_filter_metacharacters() {
        let work = scratch_dir("r9-font-path");
        let evidence = std::env::var_os("FULLMOON_R9_EVIDENCE").map(PathBuf::from);
        if let Some(dir) = &evidence {
            std::fs::create_dir_all(dir).unwrap();
        }

        let serif = Path::new("/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf");
        let sans = Path::new("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf");
        assert!(
            serif.is_file(),
            "missing DejaVu Serif fixture font: {}",
            serif.display()
        );
        assert!(
            sans.is_file(),
            "missing DejaVu Sans reference font: {}",
            sans.display()
        );

        let safe_serif = work.join("safe-serif.ttf");
        std::fs::copy(serif, &safe_serif).unwrap();
        let tricky_name = "한글 '어포스트로피' [1],:;%&=$#!\\폰트.ttf";
        let tricky_font = work.join(tricky_name);
        std::fs::copy(serif, &tricky_font).unwrap();
        let sans_ref = work.join("sans-reference.ttf");
        std::fs::copy(sans, &sans_ref).unwrap();
        std::fs::write(work.join("caption.txt"), b"WAVE").unwrap();

        fn render_probe(
            work: &Path,
            label: &str,
            font: &Path,
        ) -> (std::process::Output, PathBuf, PathBuf) {
            let script_path = work.join(format!("{label}.filter.txt"));
            let output_path = work.join(format!("{label}.mp4"));
            let font_text = font.to_string_lossy();
            let font_opt = drawtext_font_option(Some(font_text.as_ref()));
            let script = format!(
                "[0:v]drawtext={font_opt}:textfile=caption.txt:expansion=none:fontsize=80:fontcolor=white:x=20:y=30,format=rgb24[vout]\n"
            );
            std::fs::write(&script_path, script.as_bytes()).unwrap();
            let output = std::process::Command::new("ffmpeg")
                .current_dir(work)
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=c=black:s=320x180:r=10:d=0.2",
                    "-filter_complex_script",
                ])
                .arg(&script_path)
                .args([
                    "-map",
                    "[vout]",
                    "-frames:v",
                    "1",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast",
                    "-crf",
                    "0",
                ])
                .arg(&output_path)
                .output()
                .expect("ffmpeg font-path probe failed to start");
            (output, script_path, output_path)
        }

        fn decoded_rgb_frame(path: &Path) -> Vec<u8> {
            let output = std::process::Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-i"])
                .arg(path)
                .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
                .output()
                .expect("ffmpeg font-frame decode failed to start");
            assert!(
                output.status.success(),
                "ffmpeg font-frame decode failed for {}: {}",
                path.display(),
                String::from_utf8_lossy(&output.stderr)
            );
            output.stdout
        }

        let tricky_text = tricky_font.to_string_lossy();
        let tricky_option = drawtext_font_option(Some(tricky_text.as_ref()));
        let (tricky_output, tricky_script, tricky_mp4) =
            render_probe(&work, "tricky", &tricky_font);
        let tricky_script_text = std::fs::read_to_string(&tricky_script).unwrap();
        let tricky_log = format!(
            "font={}\nescapedFontOption={}\nffmpegExit={:?}\nffmpegStdout={}\nffmpegStderr={}\nfilterScript=\n{}",
            tricky_font.display(),
            tricky_option,
            tricky_output.status.code(),
            String::from_utf8_lossy(&tricky_output.stdout),
            String::from_utf8_lossy(&tricky_output.stderr),
            tricky_script_text,
        );
        if let Some(dir) = &evidence {
            std::fs::write(dir.join("font-path-ffmpeg.log"), &tricky_log).unwrap();
            std::fs::write(
                dir.join("font-path-ffmpeg.exit"),
                format!("{}\n", tricky_output.status.code().unwrap_or(-1)),
            )
            .unwrap();
            std::fs::write(dir.join("tricky-filter.txt"), &tricky_script_text).unwrap();
        }
        assert!(
            tricky_output.status.success(),
            "FFmpeg drawtext rejected a valid Unicode/apostrophe font path (exit {:?}): {}",
            tricky_output.status.code(),
            String::from_utf8_lossy(&tricky_output.stderr),
        );

        let (safe_output, _, safe_mp4) = render_probe(&work, "safe", &safe_serif);
        assert!(
            safe_output.status.success(),
            "safe font reference render failed: {}",
            String::from_utf8_lossy(&safe_output.stderr)
        );
        let (sans_output, _, sans_mp4) = render_probe(&work, "sans", &sans_ref);
        assert!(
            sans_output.status.success(),
            "sans font reference render failed: {}",
            String::from_utf8_lossy(&sans_output.stderr)
        );

        let tricky_probe = ffprobe_info(&tricky_mp4);
        let safe_probe = ffprobe_info(&safe_mp4);
        let tricky_video = tricky_probe["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stream| stream["codec_type"] == "video")
            .expect("tricky font render must contain a video stream");
        let safe_video = safe_probe["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stream| stream["codec_type"] == "video")
            .expect("safe font render must contain a video stream");
        assert_eq!(tricky_video["codec_name"], "h264");
        assert_eq!(tricky_video["width"].as_u64(), Some(320));
        assert_eq!(tricky_video["height"].as_u64(), Some(180));
        assert_eq!(safe_video["codec_name"], "h264");

        let tricky_rgb = decoded_rgb_frame(&tricky_mp4);
        let safe_rgb = decoded_rgb_frame(&safe_mp4);
        let sans_rgb = decoded_rgb_frame(&sans_mp4);
        assert_eq!(
            tricky_rgb.len(),
            320 * 180 * 3,
            "unexpected decoded frame size"
        );
        assert_eq!(
            tricky_rgb, safe_rgb,
            "escaped Unicode/metacharacter font path did not load the same DejaVu Serif face"
        );
        assert_ne!(
            safe_rgb, sans_rgb,
            "reference Serif and Sans renders must differ so font selection is observable"
        );

        if let Some(dir) = &evidence {
            std::fs::copy(&tricky_mp4, dir.join("tricky-font.mp4")).unwrap();
            std::fs::copy(&safe_mp4, dir.join("safe-font.mp4")).unwrap();
            std::fs::copy(&sans_mp4, dir.join("sans-font.mp4")).unwrap();
            let observed = serde_json::json!({
                "fontPath": tricky_font.to_string_lossy(),
                "escapedFontOption": tricky_option,
                "trickyFfmpegExit": tricky_output.status.code(),
                "filterScript": tricky_script_text,
                "trickyProbe": tricky_probe,
                "safeProbe": safe_probe,
                "frameBytes": tricky_rgb.len(),
                "trickyRgbSha256": hex::encode(Sha256::digest(&tricky_rgb)),
                "safeRgbSha256": hex::encode(Sha256::digest(&safe_rgb)),
                "sansRgbSha256": hex::encode(Sha256::digest(&sans_rgb)),
                "escapedPathMatchesSafeFontPixels": tricky_rgb == safe_rgb,
                "serifDiffersFromSansPixels": safe_rgb != sans_rgb,
                "trickyMp4Sha256": sha256_file(&tricky_mp4),
                "safeMp4Sha256": sha256_file(&safe_mp4),
                "sansMp4Sha256": sha256_file(&sans_mp4),
            });
            std::fs::write(
                dir.join("font-path-observed.json"),
                serde_json::to_vec_pretty(&observed).unwrap(),
            )
            .unwrap();
            std::fs::write(
                dir.join("font-path-ffmpeg.log"),
                format!(
                    "font={}\nescapedFontOption={}\nffmpegExit=0\nffprobe=tricky/safe valid H.264 320x180\npixelMatch=serif\nfilterScript=\n{}",
                    tricky_font.display(),
                    tricky_option,
                    tricky_script_text,
                ),
            )
            .unwrap();
            std::fs::write(dir.join("font-path-ffmpeg.exit"), "0\n").unwrap();
        }

        let _ = std::fs::remove_dir_all(&work);
    }

    fn read_split_fade_project(path: &Path) -> StudioProject {
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
        serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("could not parse {}: {error}", path.display()))
    }

    fn render_split_fade_project(
        project: &StudioProject,
        job: &Path,
        outputs: &Path,
        name: &str,
        resolved: &HashMap<String, ResolvedMedia>,
    ) -> PathBuf {
        std::fs::create_dir_all(job).unwrap();
        let plan = build_render_plan(project, resolved, job, 320, 180, 30, 7.0).unwrap();
        let filter_path = outputs.join(format!("{name}.filter.txt"));
        std::fs::write(&filter_path, &plan.script).unwrap();
        let input_text = input_args(&plan.inputs, 30)
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        let mp4 = outputs.join(format!("{name}.mp4"));
        let _ = std::fs::remove_file(&mp4);
        std::fs::write(
            outputs.join(format!("{name}.cmd")),
            format!(
                "ffmpeg {input_text} -filter_complex_script {} -map [vout] -map [aout] -c:v libx264 -preset ultrafast -crf 18 -pix_fmt yuv420p -c:a aac -b:a 128k -ar 48000 -ac 2 -t 7.0000 -movflags +faststart -f mp4 {}\n",
                filter_path.display(),
                mp4.display()
            ),
        )
        .unwrap();
        let render = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-threads",
                "1",
                "-filter_threads",
                "1",
            ])
            .args(input_args(&plan.inputs, 30))
            .arg("-filter_complex_script")
            .arg(&filter_path)
            .args([
                "-map",
                "[vout]",
                "-map",
                "[aout]",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-crf",
                "18",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-aac_pns",
                "0",
                "-aac_tns",
                "0",
                "-b:a",
                "128k",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-t",
                "7.0000",
                "-movflags",
                "+faststart",
                "-f",
                "mp4",
            ])
            .arg(&mp4)
            .current_dir(job)
            .output()
            .expect("ffmpeg split-fade render failed to start");
        assert!(
            render.status.success(),
            "ffmpeg split-fade render failed for {name}: {}",
            String::from_utf8_lossy(&render.stderr)
        );
        mp4
    }

    /// Renders the real TS-split project through build_render_plan() and
    /// compares it with the unsplit reference clip. Split is a pure cut: once
    /// fades stay on their original clip edges, every rendered frame and audio
    /// window must match the unsplit clip. Writes evidence before asserting.
    #[test]
    #[ignore = "runs a real FFmpeg split-fade render and writes evidence"]
    fn split_fade_render_evidence() {
        let phase = std::env::var("FULLMOON_SPLIT_FADE_PHASE").unwrap_or_else(|_| "before".into());
        assert!(
            phase == "before" || phase == "after",
            "FULLMOON_SPLIT_FADE_PHASE must be before or after, got {phase}"
        );
        let evidence = evidence_dir();
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let fixture = outputs.join("split-fade-source.mp4");

        // 6s white frame + quiet 440Hz sine. White over the #070B1A canvas
        // makes the fade envelope visible directly in the center pixel; the
        // quiet sine stays below the shared limiter knee so afade is linear.
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-f",
                "lavfi",
                "-i",
                "color=c=white:s=320x180:r=30:d=6",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=6",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-shortest",
                "-movflags",
                "+faststart",
            ])
            .arg(&fixture)
            .status()
            .expect("ffmpeg split-fade fixture failed to start");
        assert!(status.success(), "could not create split-fade fixture");

        let reference = read_split_fade_project(&outputs.join("split-fade-reference.project.json"));
        let split = read_split_fade_project(&outputs.join(format!("split-fade-{phase}.project.json")));
        let mut resolved = HashMap::new();
        resolved.insert(
            "src".into(),
            ResolvedMedia {
                path: fixture.clone(),
                kind: StudioAssetKind::Video,
                fps: 30.0,
                duration_sec: 6.0,
                video_duration_sec: 6.0,
                has_audio: true,
                peak: 0.125,
            },
        );
        let root = scratch_dir("split-fade-evidence");
        let reference_mp4 = render_split_fade_project(
            &reference,
            &root.join("reference"),
            &outputs,
            "split-fade-reference-render",
            &resolved,
        );
        let split_name = format!("split-fade-{phase}");
        let split_mp4 = render_split_fade_project(
            &split,
            &root.join("split"),
            &outputs,
            &split_name,
            &resolved,
        );

        // 30 fps sample points: inside fade-in, before/at/after the 2.5s cut,
        // full-opacity body, fade-out, and near the end. The seam samples are
        // the ones where the pre-fix split inserted a spurious dip.
        let frame_samples = [
            (15u32, 0.5_f64),
            (30, 1.0),
            (45, 1.5),
            (72, 2.4),
            (75, 2.5),
            (78, 2.6),
            (105, 3.5),
            (120, 4.0),
            (135, 4.5),
            (147, 4.9),
        ];
        let center = |frame: &[u8]| -> [u8; 3] {
            let offset = (90 * 320 + 160) * 3;
            [frame[offset], frame[offset + 1], frame[offset + 2]]
        };
        let mut rows = Vec::new();
        let mut max_mean_abs_diff = 0.0_f64;
        let mut max_channel_diff = 0i32;
        let mut max_audio_diff_db = 0.0_f64;
        let mut max_seam_mean_abs_diff = 0.0_f64;
        for (frame_index, time) in frame_samples {
            let reference_frame = rgb_frame_from_mp4(&reference_mp4, frame_index, 320, 180);
            let split_frame = rgb_frame_from_mp4(&split_mp4, frame_index, 320, 180);
            let mean_abs_diff = reference_frame
                .iter()
                .zip(split_frame.iter())
                .map(|(a, b)| (*a as i32 - *b as i32).abs())
                .sum::<i32>() as f64
                / (reference_frame.len().max(1) as f64);
            let channel_diff = reference_frame
                .iter()
                .zip(split_frame.iter())
                .map(|(a, b)| (*a as i32 - *b as i32).abs())
                .max()
                .unwrap_or(0);
            max_mean_abs_diff = max_mean_abs_diff.max(mean_abs_diff);
            max_channel_diff = max_channel_diff.max(channel_diff);
            if (time - 2.5).abs() <= 0.11 {
                max_seam_mean_abs_diff = max_seam_mean_abs_diff.max(mean_abs_diff);
            }
            let window_start = (time - 0.05).max(0.0);
            let peak = |path: &Path| -> f64 {
                let db = ffmpeg_segment_peak_db(path, window_start, 0.1);
                if db.is_finite() { db } else { -120.0 }
            };
            let reference_peak_db = peak(&reference_mp4);
            let split_peak_db = peak(&split_mp4);
            let audio_diff_db = (reference_peak_db - split_peak_db).abs();
            if audio_diff_db.is_finite() {
                max_audio_diff_db = max_audio_diff_db.max(audio_diff_db);
            }
            rows.push(serde_json::json!({
                "time": time,
                "frame": frame_index,
                "referenceCenterRgb": center(&reference_frame),
                "splitCenterRgb": center(&split_frame),
                "meanAbsRgbDiff": mean_abs_diff,
                "maxChannelDiff": channel_diff,
                "referenceAudioPeakDb": reference_peak_db,
                "splitAudioPeakDb": split_peak_db,
                "audioDiffDb": audio_diff_db
            }));
        }

        for (label, path) in [("reference", &reference_mp4), ("split", &split_mp4)] {
            for (time, frame) in [("2.4s", 72u32), ("2.5s", 75), ("2.6s", 78)] {
                let png = outputs.join(format!("split-fade-{phase}-{label}-{time}.png"));
                save_mp4_frame_png(path, frame, &png);
            }
        }
        let reference_filter = outputs.join("split-fade-reference-render.filter.txt");
        let split_filter = outputs.join(format!("{split_name}.filter.txt"));
        let split_script = std::fs::read_to_string(&split_filter).unwrap_or_default();
        let reference_script = std::fs::read_to_string(&reference_filter).unwrap_or_default();
        let graph = serde_json::json!({
            "referenceFilter": reference_filter.to_string_lossy(),
            "splitFilter": split_filter.to_string_lossy(),
            "referenceFadeOut": reference_script.lines().filter(|line| line.contains("fade=t=out")).collect::<Vec<_>>(),
            "splitFadeOut": split_script.lines().filter(|line| line.contains("fade=t=out")).collect::<Vec<_>>(),
            "referenceFades": reference_script.lines().filter(|line| line.contains("fade=")).count(),
            "splitFades": split_script.lines().filter(|line| line.contains("fade=")).count()
        });

        // Thresholds allow only H.264/AAC codec noise. Before the fix the
        // 2.4/2.5/2.6s seam frames diverge by >100 RGB levels and >20 dB.
        let pass = max_mean_abs_diff <= 4.0 && max_channel_diff <= 16 && max_audio_diff_db <= 2.5;
        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "renderer": "ffmpeg 7.1.5 build_render_plan() full export graph",
            "fixture": fixture.to_string_lossy(),
            "splitAt": 2.5,
            "outputs": {
                "referenceMp4": reference_mp4.to_string_lossy(),
                "splitMp4": split_mp4.to_string_lossy()
            },
            "graph": graph,
            "tolerances": {
                "maxMeanAbsRgbDiff": 4.0,
                "maxChannelDiff": 16,
                "maxAudioDiffDb": 2.5
            },
            "measurement": {
                "samples": rows,
                "maxMeanAbsRgbDiff": max_mean_abs_diff,
                "maxChannelDiff": max_channel_diff,
                "maxSeamMeanAbsRgbDiff": max_seam_mean_abs_diff,
                "maxAudioDiffDb": max_audio_diff_db
            },
            "pass": pass
        });
        std::fs::write(
            evidence.join(format!("split-fade-{phase}.ffmpeg.json")),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "split render diverged from the unsplit reference: maxMeanAbsRgbDiff={max_mean_abs_diff:.3}, maxChannelDiff={max_channel_diff}, maxSeamMeanAbsRgbDiff={max_seam_mean_abs_diff:.3}, maxAudioDiffDb={max_audio_diff_db:.2}\n{split_script}"
        );
    }

    fn mean_rgb_in_region(
        frame: &[u8],
        width: u32,
        height: u32,
        x0: f64,
        x1: f64,
        y0: f64,
        y1: f64,
    ) -> [f64; 3] {
        let ax = (x0 * f64::from(width)).floor().max(0.0) as u32;
        let bx = (x1 * f64::from(width)).ceil().min(f64::from(width)) as u32;
        let ay = (y0 * f64::from(height)).floor().max(0.0) as u32;
        let by = (y1 * f64::from(height)).ceil().min(f64::from(height)) as u32;
        let mut sum = [0.0_f64; 3];
        let mut count = 0.0_f64;
        for y in ay..by {
            for x in ax..bx {
                let i = ((y * width + x) * 3) as usize;
                for channel in 0..3 {
                    sum[channel] += f64::from(frame[i + channel]);
                }
                count += 1.0;
            }
        }
        let n = count.max(1.0);
        [sum[0] / n, sum[1] / n, sum[2] / n]
    }

    fn rgb_saturation(rgb: [f64; 3]) -> f64 {
        let max = rgb[0].max(rgb[1]).max(rgb[2]);
        let min = rgb[0].min(rgb[1]).min(rgb[2]);
        if max <= 0.0 { 0.0 } else { (max - min) / max }
    }

    fn max_channel_delta(a: [f64; 3], b: [f64; 3]) -> f64 {
        (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0_f64, f64::max)
    }

    fn browser_rgb(value: &serde_json::Value, section: &str, region: &str, channel: usize) -> f64 {
        value[section][region]["rgb"][channel]
            .as_f64()
            .unwrap_or_else(|| panic!("browser.json missing {section}.{region}.rgb[{channel}]"))
    }

    fn browser_triplet(value: &serde_json::Value, section: &str, region: &str) -> [f64; 3] {
        [
            browser_rgb(value, section, region, 0),
            browser_rgb(value, section, region, 1),
            browser_rgb(value, section, region, 2),
        ]
    }

    /// Real FFmpeg evidence for the 16:9 background-blur preview mismatch.
    /// TS `presetToRenderRequest()` + Rust `build_media_layer()` blur the
    /// pillarbox bars on every canvas (the 16:9 1280x720 formula is already
    /// locked by `background_blur_normalizes_zoom_and_radius_to_canvas`), while
    /// the preview used to gate `.studio-layer-bg` behind `shorts &&`. Renders
    /// the exact TS project through `render_core()` and compares the exported
    /// pillarbox bars with the pixels the headless-Chromium probe measured in
    /// the real 16:9 preview stage. Before the fix the preview bars stay at the
    /// stage void while the export is blurred; after the fix both match.
    #[tokio::test]
    #[ignore = "runs a real FFmpeg 16:9 background-blur render and compares it with the browser preview evidence"]
    async fn background_blur_16x9_preview_parity_evidence() {
        let phase = std::env::var("FULLMOON_BLUR_16X9_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_BLUR_16X9_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let evidence = evidence_dir().join("blur-16x9-parity");
        let fixture_dir = evidence.join("fixtures");
        let fixture = fixture_dir.join("blur-square-stripes.png");
        assert!(fixture.is_file(), "missing fixture {}", fixture.display());
        let project_text = std::fs::read_to_string(evidence.join("project.json"))
            .expect("blur-16x9-parity/project.json missing; run make-project.mjs first");
        let project: StudioProject =
            serde_json::from_str(&project_text).expect("project.json must parse as StudioProject");
        assert_eq!(project.aspect, "16:9");
        assert_eq!((project.width, project.height), (640, 360));
        let browser_path = evidence.join(&phase).join("browser.json");
        let browser: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(&browser_path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", browser_path.display())),
        )
        .expect("browser.json must parse");

        let out_dir = evidence.join(&phase);
        let root = scratch_dir("blur-16x9-evidence");
        let assets = imported_assets(&root, &fixture_dir, &["blur-square-stripes.png"]).await;
        let imported_id = assets[0].id.clone();
        let mut imported = project.clone();
        imported.assets = assets;
        for track in &mut imported.tracks {
            for clip in &mut track.clips {
                if clip.asset_id.is_some() {
                    clip.asset_id = Some(imported_id.clone());
                }
            }
        }
        let name = format!("blur-16x9-{phase}");
        let destination = out_dir.join(format!("{name}.mp4"));
        let _ = std::fs::remove_file(&destination);
        let req = StudioRenderRequest {
            project: imported,
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3_500,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let mut log = Vec::new();
        let result = run_evidence_render(&root, &out_dir, &name, &req, &mut log).await;
        let graph_path = out_dir.join(format!("{name}.filter.txt"));
        let graph = std::fs::read_to_string(&graph_path).unwrap_or_default();
        // 640x360 canvas -> 1.16x cover crop 742x418, short side 360 -> boxblur 8:2.
        let blur_chain = "scale=742:417:force_original_aspect_ratio=increase,crop=640:360,boxblur=8:2,eq=saturation=1.15";
        let blur_chain_alt = "scale=742:418:force_original_aspect_ratio=increase,crop=640:360,boxblur=8:2,eq=saturation=1.15";
        assert!(
            graph.contains(blur_chain) || graph.contains(blur_chain_alt),
            "16:9 export graph lost the background blur chain:\n{graph}"
        );
        assert!(
            graph.contains("overlay=format=gbrp:x=0:y=0") && graph.contains("colorchannelmixer=aa=0.8200"),
            "16:9 export graph lost the 0.82 blurred background overlay:\n{graph}"
        );

        // Frame 0 matches the browser probe's playhead (t=0, scale keyframe 1.0).
        let frame = rgb_frame_from_mp4(&destination, 0, 640, 360);
        let ff_left = mean_rgb_in_region(&frame, 640, 360, 0.07, 0.17, 0.35, 0.65);
        let ff_right = mean_rgb_in_region(&frame, 640, 360, 0.84, 0.96, 0.35, 0.65);
        let ff_center = mean_rgb_in_region(&frame, 640, 360, 0.46, 0.54, 0.35, 0.65);

        let preview_left = browser_triplet(&browser, "afterBlur", "leftBar");
        let preview_right = browser_triplet(&browser, "afterBlur", "rightBar");
        let preview_center = browser_triplet(&browser, "afterBlur", "center");
        let preview_off_left = browser_triplet(&browser, "beforeBlur", "leftBar");
        let bg_count = browser["afterBlur"]["bgCount"].as_u64().unwrap_or(0);
        let toggle_checked = browser["afterBlur"]["blurToggle"]["checked"]
            .as_str()
            .unwrap_or("false")
            == "true";
        let preview_errors = browser["errors"].as_array().map(|errors| errors.len()).unwrap_or(0);

        let preview_bar_is_void = preview_left.iter().cloned().fold(0.0_f64, f64::max) <= 20.0;
        let export_bar_is_blurred = ff_left.iter().cloned().fold(0.0_f64, f64::max) >= 40.0
            && rgb_saturation(ff_left) >= 0.25;
        let left_delta = max_channel_delta(ff_left, preview_left);
        let right_delta = max_channel_delta(ff_right, preview_right);
        let center_delta = max_channel_delta(ff_center, preview_center);
        let off_delta = max_channel_delta(ff_left, preview_off_left);
        // Toggling blur on must change nothing in the pre-fix preview (the gate
        // drops the layer) and must repaint the bars after the fix.
        let toggle_delta = max_channel_delta(preview_left, preview_off_left);
        let parallax_match = left_delta <= 25.0 && right_delta <= 25.0 && center_delta <= 25.0;

        let pass = preview_errors == 0
            && toggle_checked
            && export_bar_is_blurred
            && if phase == "pre-fix" {
                bg_count == 0
                    && preview_bar_is_void
                    && toggle_delta <= 2.0
                    && left_delta >= 40.0
                    && right_delta >= 40.0
            } else {
                bg_count >= 1 && !preview_bar_is_void && toggle_delta >= 40.0 && parallax_match
            };

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "16:9 background blur: preview must mount the blurred background bar that FFmpeg exports",
            "fixture": fixture.to_string_lossy(),
            "canvas": [640, 360],
            "fps": 30,
            "browserReport": browser_path.to_string_lossy(),
            "filterGraph": graph_path.to_string_lossy(),
            "output": {
                "path": destination.to_string_lossy(),
                "sizeBytes": result.size_bytes,
                "encoder": result.encoder,
                "videoWidth": result.width,
                "videoHeight": result.height,
            },
            "preview": {
                "bgCount": bg_count,
                "blurToggleChecked": toggle_checked,
                "leftBar": preview_left,
                "rightBar": preview_right,
                "center": preview_center,
                "blurOffLeftBar": preview_off_left,
                "leftBarIsStageVoid": preview_bar_is_void,
                "errors": preview_errors,
            },
            "export": {
                "blurLine": graph.lines().find(|line| line.contains("boxblur=")).unwrap_or("").trim(),
                "leftBar": ff_left,
                "rightBar": ff_right,
                "center": ff_center,
                "leftBarSaturation": rgb_saturation(ff_left),
                "leftBarIsBlurred": export_bar_is_blurred,
            },
            "delta": {
                "previewVsExportLeftBar": left_delta,
                "previewVsExportRightBar": right_delta,
                "previewVsExportCenter": center_delta,
                "previewBlurOffVsExportLeftBar": off_delta,
                "previewToggleOnVsOffLeftBar": toggle_delta,
            },
            "tolerances": {
                "postFixPreviewExportMaxChannelDelta": 25.0,
                "preFixExpectedMinLeftBarDelta": 40.0,
                "preFixToggleDelta": 2.0,
                "postFixToggleDelta": 40.0,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "16:9 blur preview/export parity failed for phase {phase}: bgCount={bg_count}, previewLeft={preview_left:?}, exportLeft={ff_left:?}, leftDelta={left_delta:.1}, rightDelta={right_delta:.1}, centerDelta={center_delta:.1}\n{graph}"
        );
    }

    fn green_bbox(frame: &[u8], width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
        let mut min_x = width;
        let mut max_x = 0u32;
        let mut min_y = height;
        let mut max_y = 0u32;
        let mut found = false;
        for y in 0..height {
            for x in 0..width {
                let i = ((y * width + x) * 3) as usize;
                let (r, g, b) = (frame[i], frame[i + 1], frame[i + 2]);
                if g > 120 && g > r + 40 && g > b + 40 {
                    found = true;
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        found.then_some((min_x, min_y, max_x, max_y))
    }

    /// Real FFmpeg evidence for the head-trim keyframe desync: `trimClip(...,
    /// "start", t)` is the same cut as `splitClipAt(t)` with the left half
    /// discarded, so the remaining animation must stay anchored to the same
    /// timeline/source moments. The pre-fix model left keyframe offsets
    /// untouched, so the export's keyframed scale slid later against the
    /// footage and keyframes beyond the new duration collapsed onto the last
    /// frame (the animation flattened). Renders the TS `reference` project and
    /// the TS head-trimmed project through `render_core()` and compares the
    /// green-square bounding box at the same timeline frames.
    #[tokio::test]
    #[ignore = "runs real FFmpeg renders of a keyframed clip before/after a head trim"]
    async fn keyframe_head_trim_parity_evidence() {
        let phase = std::env::var("FULLMOON_KF_TRIM_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_KF_TRIM_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let evidence = evidence_dir().join("kf-head-trim");
        let fixture_dir = evidence.join("fixtures");
        let fixture = fixture_dir.join("keyframe-square.png");
        assert!(fixture.is_file(), "missing fixture {}", fixture.display());
        let read_project = |path: &Path| -> StudioProject {
            let text = std::fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
            serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("could not parse {}: {error}", path.display()))
        };
        let reference = read_project(&evidence.join("reference.project.json"));
        let trimmed = read_project(&evidence.join(&phase).join("trimmed.project.json"));
        let out_dir = evidence.join(&phase);

        let root = scratch_dir("kf-head-trim-evidence");
        let assets = imported_assets(&root, &fixture_dir, &["keyframe-square.png"]).await;
        let imported_id = assets[0].id.clone();
        let prepare = |source: &StudioProject| -> StudioProject {
            let mut project = source.clone();
            project.assets = assets.clone();
            for track in &mut project.tracks {
                for clip in &mut track.clips {
                    if clip.asset_id.is_some() {
                        clip.asset_id = Some(imported_id.clone());
                    }
                }
            }
            project
        };
        let reference = prepare(&reference);
        let trimmed = prepare(&trimmed);

        let mut log = Vec::new();
        let reference_mp4 = out_dir.join("kf-head-trim-reference.mp4");
        let _ = std::fs::remove_file(&reference_mp4);
        let reference_req = StudioRenderRequest {
            project: reference.clone(),
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3_500,
            destination: Some(reference_mp4.to_string_lossy().into_owned()),
        };
        let reference_result = run_evidence_render(
            &root,
            &out_dir,
            "kf-head-trim-reference",
            &reference_req,
            &mut log,
        )
        .await;
        assert_eq!((reference_result.width, reference_result.height), (640, 360));

        let trimmed_name = format!("kf-head-trim-{phase}");
        let trimmed_mp4 = out_dir.join(format!("{trimmed_name}.mp4"));
        let _ = std::fs::remove_file(&trimmed_mp4);
        let trimmed_req = StudioRenderRequest {
            project: trimmed.clone(),
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3_500,
            destination: Some(trimmed_mp4.to_string_lossy().into_owned()),
        };
        let trimmed_result = run_evidence_render(
            &root,
            &out_dir,
            &trimmed_name,
            &trimmed_req,
            &mut log,
        )
        .await;
        assert_eq!((trimmed_result.width, trimmed_result.height), (640, 360));

        let frames = [(60u32, 2.0_f64), (75, 2.5), (90, 3.0), (105, 3.5)];
        let mut rows = Vec::new();
        let mut max_width_delta = 0i64;
        let mut max_height_delta = 0i64;
        let mut min_trimmed_width = u32::MAX;
        let mut max_trimmed_width = 0u32;
        for (frame_index, time) in frames {
            let reference_frame = rgb_frame_from_mp4(&reference_mp4, frame_index, 640, 360);
            let trimmed_frame = rgb_frame_from_mp4(&trimmed_mp4, frame_index, 640, 360);
            let reference_box = green_bbox(&reference_frame, 640, 360)
                .unwrap_or_else(|| panic!("reference frame {frame_index} lost the green clip"));
            let trimmed_box = green_bbox(&trimmed_frame, 640, 360)
                .unwrap_or_else(|| panic!("trimmed frame {frame_index} lost the green clip"));
            let width = |b: (u32, u32, u32, u32)| (b.2 - b.0 + 1) as i64;
            let height = |b: (u32, u32, u32, u32)| (b.3 - b.1 + 1) as i64;
            let width_delta = (width(trimmed_box) - width(reference_box)).abs();
            let height_delta = (height(trimmed_box) - height(reference_box)).abs();
            max_width_delta = max_width_delta.max(width_delta);
            max_height_delta = max_height_delta.max(height_delta);
            min_trimmed_width = min_trimmed_width.min(width(trimmed_box) as u32);
            max_trimmed_width = max_trimmed_width.max(width(trimmed_box) as u32);
            rows.push(serde_json::json!({
                "time": time,
                "frame": frame_index,
                "referenceBbox": [reference_box.0, reference_box.1, reference_box.2, reference_box.3],
                "referenceWidth": width(reference_box),
                "trimmedBbox": [trimmed_box.0, trimmed_box.1, trimmed_box.2, trimmed_box.3],
                "trimmedWidth": width(trimmed_box),
                "widthDelta": width_delta,
                "heightDelta": height_delta,
            }));
        }
        let first_ref = rows[0]["referenceWidth"].as_i64().unwrap();
        let last_ref = rows[rows.len() - 1]["referenceWidth"].as_i64().unwrap();
        let reference_width_span = first_ref - last_ref;
        let trimmed_span = i64::from(max_trimmed_width) - i64::from(min_trimmed_width);

        // Pre-fix the trim flattened the animation (every sampled frame the
        // same small 0.30 box) and lost ~220px against the reference. Post-fix
        // the trimmed clip follows the reference scale curve within a frame.
        let pass = if phase == "pre-fix" {
            max_width_delta >= 50 && trimmed_span <= 6 && reference_width_span >= 50
        } else {
            max_width_delta <= 6 && max_height_delta <= 6 && trimmed_span >= 50
        };

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "head trim keeps keyframe animation anchored to the same footage/timeline moments",
            "fixture": fixture.to_string_lossy(),
            "canvas": [640, 360],
            "fps": 30,
            "referenceProject": evidence.join("reference.project.json").to_string_lossy(),
            "trimmedProject": evidence.join(&phase).join("trimmed.project.json").to_string_lossy(),
            "outputs": {
                "reference": reference_mp4.to_string_lossy(),
                "trimmed": trimmed_mp4.to_string_lossy(),
            },
            "measurement": {
                "frames": rows,
                "maxWidthDeltaPx": max_width_delta,
                "maxHeightDeltaPx": max_height_delta,
                "referenceWidthSpanPx": reference_width_span,
                "trimmedWidthSpanPx": trimmed_span,
            },
            "tolerances": {
                "postFixMaxWidthDeltaPx": 6,
                "postFixMaxHeightDeltaPx": 6,
                "preFixExpectedMinWidthDeltaPx": 50,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "head-trim keyframe parity failed for phase {phase}: maxWidthDelta={max_width_delta}px, maxHeightDelta={max_height_delta}px, referenceWidthSpan={reference_width_span}, trimmedWidthSpan={trimmed_span}\n{}",
            serde_json::to_string_pretty(&rows).unwrap()
        );
    }

    /// Real FFmpeg evidence for the end-trim keyframe clamp: `trimClip(...,
    /// "end", t)` must leave every surviving frame's animation unchanged and
    /// pin the value that was on screen at the new out-point. The pre-fix model
    /// left the future keyframe in the list and `normalize_project()` clamped
    /// it onto the new duration, so the surviving [2s..3s] span was rebuilt
    /// from the 4s endpoint: frames after 2s drifted and the last frame showed
    /// 0.3 instead of 0.6. Renders the TS reference project and the TS
    /// end-trimmed project through `render_core()` and compares the
    /// green-square bounding box on the same timeline frames.
    #[tokio::test]
    #[ignore = "runs real FFmpeg renders of a keyframed clip before/after an end trim"]
    async fn keyframe_end_trim_parity_evidence() {
        let phase =
            std::env::var("FULLMOON_KF_END_TRIM_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_KF_END_TRIM_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let evidence = evidence_dir().join("kf-end-trim");
        let fixture_dir = evidence.join("fixtures");
        let fixture = fixture_dir.join("keyframe-square.png");
        assert!(fixture.is_file(), "missing fixture {}", fixture.display());
        let read_project = |path: &Path| -> StudioProject {
            let text = std::fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
            serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("could not parse {}: {error}", path.display()))
        };
        let reference = read_project(&evidence.join("reference.project.json"));
        let trimmed = read_project(&evidence.join(&phase).join("trimmed.project.json"));
        let out_dir = evidence.join(&phase);

        let root = scratch_dir("kf-end-trim-evidence");
        let assets = imported_assets(&root, &fixture_dir, &["keyframe-square.png"]).await;
        let imported_id = assets[0].id.clone();
        let prepare = |source: &StudioProject| -> StudioProject {
            let mut project = source.clone();
            project.assets = assets.clone();
            for track in &mut project.tracks {
                for clip in &mut track.clips {
                    if clip.asset_id.is_some() {
                        clip.asset_id = Some(imported_id.clone());
                    }
                }
            }
            project
        };
        let reference = prepare(&reference);
        let trimmed = prepare(&trimmed);

        let mut log = Vec::new();
        let reference_mp4 = out_dir.join("kf-end-trim-reference.mp4");
        let _ = std::fs::remove_file(&reference_mp4);
        let reference_req = StudioRenderRequest {
            project: reference.clone(),
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3_500,
            destination: Some(reference_mp4.to_string_lossy().into_owned()),
        };
        let reference_result = run_evidence_render(
            &root,
            &out_dir,
            "kf-end-trim-reference",
            &reference_req,
            &mut log,
        )
        .await;
        assert_eq!((reference_result.width, reference_result.height), (640, 360));

        let trimmed_name = format!("kf-end-trim-{phase}");
        let trimmed_mp4 = out_dir.join(format!("{trimmed_name}.mp4"));
        let _ = std::fs::remove_file(&trimmed_mp4);
        let trimmed_req = StudioRenderRequest {
            project: trimmed.clone(),
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3_500,
            destination: Some(trimmed_mp4.to_string_lossy().into_owned()),
        };
        let trimmed_result = run_evidence_render(
            &root,
            &out_dir,
            &trimmed_name,
            &trimmed_req,
            &mut log,
        )
        .await;
        assert_eq!((trimmed_result.width, trimmed_result.height), (640, 360));

        // Timeline frames inside both clips. The 2.0s anchor is the interior
        // keyframe; 2.2..2.9667s are the span that the pre-fix clamp rebuilt.
        let frames = [
            (60u32, 2.0_f64),
            (66, 2.2),
            (75, 2.5),
            (84, 2.8),
            (89, 2.9666667),
        ];
        let mut rows = Vec::new();
        let mut max_width_delta = 0i64;
        let mut max_height_delta = 0i64;
        let mut min_trimmed_width = u32::MAX;
        let mut max_trimmed_width = 0u32;
        for (frame_index, time) in frames {
            let reference_frame = rgb_frame_from_mp4(&reference_mp4, frame_index, 640, 360);
            let trimmed_frame = rgb_frame_from_mp4(&trimmed_mp4, frame_index, 640, 360);
            let reference_box = green_bbox(&reference_frame, 640, 360)
                .unwrap_or_else(|| panic!("reference frame {frame_index} lost the green clip"));
            let trimmed_box = green_bbox(&trimmed_frame, 640, 360)
                .unwrap_or_else(|| panic!("trimmed frame {frame_index} lost the green clip"));
            let width = |b: (u32, u32, u32, u32)| (b.2 - b.0 + 1) as i64;
            let height = |b: (u32, u32, u32, u32)| (b.3 - b.1 + 1) as i64;
            let width_delta = (width(trimmed_box) - width(reference_box)).abs();
            let height_delta = (height(trimmed_box) - height(reference_box)).abs();
            max_width_delta = max_width_delta.max(width_delta);
            max_height_delta = max_height_delta.max(height_delta);
            min_trimmed_width = min_trimmed_width.min(width(trimmed_box) as u32);
            max_trimmed_width = max_trimmed_width.max(width(trimmed_box) as u32);
            rows.push(serde_json::json!({
                "time": time,
                "frame": frame_index,
                "referenceBbox": [reference_box.0, reference_box.1, reference_box.2, reference_box.3],
                "referenceWidth": width(reference_box),
                "trimmedBbox": [trimmed_box.0, trimmed_box.1, trimmed_box.2, trimmed_box.3],
                "trimmedWidth": width(trimmed_box),
                "widthDelta": width_delta,
                "heightDelta": height_delta,
            }));
        }
        let first_ref = rows[0]["referenceWidth"].as_i64().unwrap();
        let last_ref = rows[rows.len() - 1]["referenceWidth"].as_i64().unwrap();
        let reference_width_span = first_ref - last_ref;
        let trimmed_span = i64::from(max_trimmed_width) - i64::from(min_trimmed_width);

        let reference_probe = ffprobe_info(&reference_mp4);
        let trimmed_probe = ffprobe_info(&trimmed_mp4);
        let reference_duration = ffprobe_video_stream(&reference_probe)["duration"]
            .as_str()
            .and_then(|raw| raw.parse::<f64>().ok())
            .unwrap_or(0.0);
        let trimmed_duration = ffprobe_video_stream(&trimmed_probe)["duration"]
            .as_str()
            .and_then(|raw| raw.parse::<f64>().ok())
            .unwrap_or(0.0);
        let durations_match = (reference_duration - 4.0).abs() <= 0.05
            && (trimmed_duration - 3.0).abs() <= 0.05;

        // Pre-fix the 4s endpoint was clamped to 3s, so the tail span was
        // compressed and drifted up to ~100px from the reference. Post-fix the
        // trimmed render follows the reference curve within a frame.
        let pass = if phase == "pre-fix" {
            max_width_delta >= 40
                && trimmed_span >= reference_width_span + 40
                && reference_width_span >= 40
                && durations_match
        } else {
            max_width_delta <= 6
                && max_height_delta <= 6
                && (trimmed_span - reference_width_span).abs() <= 6
                && durations_match
        };

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "end trim preserves the keyframe curve and holds the value that was on screen at the new out-point instead of clamping the future keyframe onto the cut",
            "fixture": fixture.to_string_lossy(),
            "canvas": [640, 360],
            "fps": 30,
            "referenceProject": evidence.join("reference.project.json").to_string_lossy(),
            "trimmedProject": evidence.join(&phase).join("trimmed.project.json").to_string_lossy(),
            "outputs": {
                "reference": reference_mp4.to_string_lossy(),
                "trimmed": trimmed_mp4.to_string_lossy(),
                "referenceSizeBytes": reference_result.size_bytes,
                "trimmedSizeBytes": trimmed_result.size_bytes,
                "referenceDurationSec": reference_duration,
                "trimmedDurationSec": trimmed_duration,
            },
            "measurement": {
                "frames": rows,
                "maxWidthDeltaPx": max_width_delta,
                "maxHeightDeltaPx": max_height_delta,
                "referenceWidthSpanPx": reference_width_span,
                "trimmedWidthSpanPx": trimmed_span,
            },
            "tolerances": {
                "postFixMaxWidthDeltaPx": 6,
                "postFixMaxHeightDeltaPx": 6,
                "preFixExpectedMinWidthDeltaPx": 40,
                "durationToleranceSec": 0.05,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "end-trim keyframe parity failed for phase {phase}: maxWidthDelta={max_width_delta}px, maxHeightDelta={max_height_delta}px, referenceWidthSpan={reference_width_span}, trimmedWidthSpan={trimmed_span}, durations=({reference_duration:.3},{trimmed_duration:.3})\n{}",
            serde_json::to_string_pretty(&rows).unwrap()
        );
    }

    /// Real FFmpeg evidence for addKeyframeAt() fade baking: the TS model's
    /// addKeyframeAt() samples transformAt(), which multiplies explicit fades,
    /// transitions and overlap alpha into opacity. Adding a middle keyframe to
    /// a 4s clip with 1s fade-in/out therefore stored opacity 0.5 at 0.5s and
    /// transformAt() / FFmpeg multiplied that same 0.5 fade again. Renders the
    /// TS no-keyframe reference and TS added-keyframe project through
    /// `render_core()` and compares the green channel in the fixture center on
    /// identical timeline frames.
    #[tokio::test]
    #[ignore = "runs real FFmpeg renders of a fade clip before/after adding a keyframe"]
    async fn keyframe_add_fade_parity_evidence() {
        let phase = std::env::var("FULLMOON_KF_ADD_FADE_PHASE")
            .unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_KF_ADD_FADE_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let evidence = evidence_dir().join("kf-add-fade");
        let fixture_dir = evidence.join("fixtures");
        let fixture = fixture_dir.join("keyframe-square.png");
        assert!(fixture.is_file(), "missing fixture {}", fixture.display());
        let read_project = |path: &Path| -> StudioProject {
            let text = std::fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
            serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("could not parse {}: {error}", path.display()))
        };
        let reference = read_project(&evidence.join("reference.project.json"));
        let added = read_project(&evidence.join(&phase).join("added.project.json"));
        let out_dir = evidence.join(&phase);

        let root = scratch_dir("kf-add-fade-evidence");
        let assets = imported_assets(&root, &fixture_dir, &["keyframe-square.png"]).await;
        let imported_id = assets[0].id.clone();
        let prepare = |source: &StudioProject| -> StudioProject {
            let mut project = source.clone();
            project.assets = assets.clone();
            for track in &mut project.tracks {
                for clip in &mut track.clips {
                    if clip.asset_id.is_some() {
                        clip.asset_id = Some(imported_id.clone());
                    }
                }
            }
            project
        };
        let reference = prepare(&reference);
        let added = prepare(&added);

        let mut log = Vec::new();
        let reference_mp4 = out_dir.join("kf-add-fade-reference.mp4");
        let _ = std::fs::remove_file(&reference_mp4);
        let reference_req = StudioRenderRequest {
            project: reference.clone(),
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3_500,
            destination: Some(reference_mp4.to_string_lossy().into_owned()),
        };
        let reference_result = run_evidence_render(
            &root,
            &out_dir,
            "kf-add-fade-reference",
            &reference_req,
            &mut log,
        )
        .await;
        assert_eq!((reference_result.width, reference_result.height), (640, 360));

        let added_name = format!("kf-add-fade-{phase}");
        let added_mp4 = out_dir.join(format!("{added_name}.mp4"));
        let _ = std::fs::remove_file(&added_mp4);
        let added_req = StudioRenderRequest {
            project: added.clone(),
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3_500,
            destination: Some(added_mp4.to_string_lossy().into_owned()),
        };
        let added_result = run_evidence_render(
            &root,
            &out_dir,
            &added_name,
            &added_req,
            &mut log,
        )
        .await;
        assert_eq!((added_result.width, added_result.height), (640, 360));

        // Fixture is 320x320 #22C55E contained at 360x360 centered x=140..500.
        // x=200..440/y=80..280 stays well inside the square through fades.
        let frames = [(15u32, 0.5_f64), (30, 1.0), (60, 2.0), (105, 3.5)];
        let mut rows = Vec::new();
        let mut max_green_delta = 0.0_f64;
        let mut min_reference_green = f64::INFINITY;
        let mut max_reference_green = 0.0_f64;
        let mut min_added_green = f64::INFINITY;
        let mut max_added_green = 0.0_f64;
        for (frame_index, time) in frames {
            let reference_frame = rgb_frame_from_mp4(&reference_mp4, frame_index, 640, 360);
            let added_frame = rgb_frame_from_mp4(&added_mp4, frame_index, 640, 360);
            let reference_green = mean_green_in_rect(&reference_frame, 640, 200, 80, 440, 280);
            let added_green = mean_green_in_rect(&added_frame, 640, 200, 80, 440, 280);
            let delta = (added_green - reference_green).abs();
            max_green_delta = max_green_delta.max(delta);
            min_reference_green = min_reference_green.min(reference_green);
            max_reference_green = max_reference_green.max(reference_green);
            min_added_green = min_added_green.min(added_green);
            max_added_green = max_added_green.max(added_green);
            rows.push(serde_json::json!({
                "time": time,
                "frame": frame_index,
                "referenceGreen": reference_green,
                "addedGreen": added_green,
                "greenDelta": delta,
            }));
        }

        let reference_probe = ffprobe_info(&reference_mp4);
        let added_probe = ffprobe_info(&added_mp4);
        let reference_duration = ffprobe_video_stream(&reference_probe)["duration"]
            .as_str()
            .and_then(|raw| raw.parse::<f64>().ok())
            .unwrap_or(0.0);
        let added_duration = ffprobe_video_stream(&added_probe)["duration"]
            .as_str()
            .and_then(|raw| raw.parse::<f64>().ok())
            .unwrap_or(0.0);
        let durations_match = (reference_duration - 4.0).abs() <= 0.05
            && (added_duration - 4.0).abs() <= 0.05;

        // Pre-fix the baked fade double-applies (max ~120 green levels at 1s);
        // post-fix flat keyframes leave the FFmpeg graph equivalent.
        let pass = if phase == "pre-fix" {
            max_green_delta >= 40.0 && durations_match
        } else {
            max_green_delta <= 8.0 && durations_match
        };

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "adding an interior keyframe must preserve the fade/transition opacity curve instead of baking the clip fade into the stored keyframe opacity",
            "fixture": fixture.to_string_lossy(),
            "canvas": [640, 360],
            "fps": 30,
            "referenceProject": evidence.join("reference.project.json").to_string_lossy(),
            "addedProject": evidence.join(&phase).join("added.project.json").to_string_lossy(),
            "outputs": {
                "reference": reference_mp4.to_string_lossy(),
                "added": added_mp4.to_string_lossy(),
                "referenceSizeBytes": reference_result.size_bytes,
                "addedSizeBytes": added_result.size_bytes,
                "referenceDurationSec": reference_duration,
                "addedDurationSec": added_duration,
            },
            "measurement": {
                "frames": rows,
                "maxGreenDelta": max_green_delta,
                "referenceGreenSpan": max_reference_green - min_reference_green,
                "addedGreenSpan": max_added_green - min_added_green,
            },
            "tolerances": {
                "postFixMaxGreenDelta": 8.0,
                "preFixExpectedMinGreenDelta": 40.0,
                "durationToleranceSec": 0.05,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "add-keyframe fade parity failed for phase {phase}: maxGreenDelta={max_green_delta:.2}, durations=({reference_duration:.3},{added_duration:.3})\n{}",
            serde_json::to_string_pretty(&rows).unwrap()
        );
    }

    /// Real FFmpeg evidence for the 256-keyframe editor/exporter limit.
    /// The TS editor accepted a 257th keyframe and `transformAt()` previewed
    /// it, while `render_core()` -> `normalize_project()` truncated the list to
    /// 256 before building the filter graph. This project has 256 opacity=1
    /// keyframes over 0..0.6 s plus a 257th opacity=0 keyframe at 1.0 s. The TS
    /// preview at frame 27 (0.9 s) is therefore 0.25 opacity when the 257th
    /// survives, while the truncated FFmpeg export stays at alpha 1.0.
    #[tokio::test]
    #[ignore = "runs real FFmpeg renders of a 257-keyframe clip at the editor limit"]
    async fn keyframe_limit_parity_ffmpeg_evidence() {
        let phase = std::env::var("FULLMOON_KF_LIMIT_PHASE")
            .unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_KF_LIMIT_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let evidence = evidence_dir().join("keyframe-limit-parity");
        let fixture_dir = evidence.join("fixtures");
        let fixture = fixture_dir.join("green.png");
        assert!(fixture.is_file(), "missing fixture {}", fixture.display());
        let out_dir = evidence.join(&phase);
        // Both phases render the same raw 257-keyframe seed so Rust's own
        // normalize_project() is what proves the post-fix cap.
        let project_path = evidence.join("seed.project.json");
        let model_path = out_dir.join("model.json");
        let project_text = std::fs::read_to_string(&project_path)
            .unwrap_or_else(|error| panic!("could not read {}: {error}", project_path.display()));
        let mut project: StudioProject = serde_json::from_str(&project_text)
            .unwrap_or_else(|error| panic!("could not parse {}: {error}", project_path.display()));
        let model_text = std::fs::read_to_string(&model_path)
            .unwrap_or_else(|error| panic!("could not read {}: {error}", model_path.display()));
        let model: serde_json::Value = serde_json::from_str(&model_text)
            .unwrap_or_else(|error| panic!("could not parse {}: {error}", model_path.display()));
        let model_count = model["normalizedKeyframeCount"]
            .as_u64()
            .expect("model.json needs normalizedKeyframeCount");
        assert_eq!((project.width, project.height, project.fps), (640, 360, 30));

        let root = scratch_dir("keyframe-limit-evidence");
        let assets = imported_assets(&root, &fixture_dir, &["green.png"]).await;
        let imported_id = assets[0].id.clone();
        project.assets = assets.clone();
        for track in &mut project.tracks {
            for clip in &mut track.clips {
                if clip.asset_id.is_some() {
                    clip.asset_id = Some(imported_id.clone());
                }
            }
        }

        let name = format!("keyframe-limit-{phase}");
        let destination = out_dir.join(format!("{name}.mp4"));
        let _ = std::fs::remove_file(&destination);
        let req = StudioRenderRequest {
            project,
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3_500,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let mut log = Vec::new();
        let result = run_evidence_render(&root, &out_dir, &name, &req, &mut log).await;
        assert_eq!((result.width, result.height, result.fps), (640, 360, 30));
        assert!(
            (result.duration_sec - 1.0).abs() <= 0.05,
            "keyframe-limit render duration was {:.3}s, expected 1.0s",
            result.duration_sec
        );
        let graph_path = out_dir.join(format!("{name}.filter.txt"));
        let graph = std::fs::read_to_string(&graph_path).unwrap_or_default();

        let samples = model["previewTailSamples"]
            .as_array()
            .expect("model.json needs previewTailSamples");
        let mut rows = Vec::new();
        let mut max_green_delta = 0.0_f64;
        for sample in samples {
            let frame = sample["frame"].as_u64().expect("sample frame") as u32;
            let timeline_time = sample["timelineTime"].as_f64().expect("sample time");
            let preview_opacity = sample["previewOpacity"].as_f64().expect("sample opacity");
            let rgb = rgb_frame_from_mp4(&destination, frame, 640, 360);
            let mean = mean_rgb_in_region(&rgb, 640, 360, 0.25, 0.75, 0.25, 0.75);
            let export_green = mean[1];
            let preview_green = preview_opacity * 255.0;
            let delta = (export_green - preview_green).abs();
            max_green_delta = max_green_delta.max(delta);
            rows.push(serde_json::json!({
                "frame": frame,
                "timelineTime": timeline_time,
                "previewOpacity": preview_opacity,
                "previewGreen": preview_green,
                "exportRgb": [mean[0], mean[1], mean[2]],
                "exportGreen": export_green,
                "greenDelta": delta,
            }));
        }

        // Pre-fix the 257-keyframe TS model previews opacity ~0.25 at 0.9 s
        // while the truncated Rust export renders opaque green; after the fix
        // both sides hold the first 256 chronological keyframes (opacity 1).
        let preview_agrees_with_export = max_green_delta <= 8.0;
        let graph_is_static_opaque = graph.contains("colorchannelmixer=aa=1.0000")
            && !graph.contains("sendcmd=");
        let pass = if phase == "pre-fix" {
            model_count == 257
                && max_green_delta >= 80.0
                && !preview_agrees_with_export
                && graph_is_static_opaque
        } else {
            model_count == 256
                && max_green_delta <= 8.0
                && preview_agrees_with_export
                && graph_is_static_opaque
        };
        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "256-keyframe cap must trim the same chronological keyframes in the editor preview and the FFmpeg exporter",
            "fixture": fixture.to_string_lossy(),
            "canvas": [640, 360],
            "fps": 30,
            "project": project_path.to_string_lossy(),
            "model": model_path.to_string_lossy(),
            "modelNormalizedKeyframeCount": model_count,
            "filterGraph": graph_path.to_string_lossy(),
            "exportGraph": {
                "staticOpaqueColorChannelMixer": graph_is_static_opaque,
                "hasSendCmdOpacityCurve": graph.contains("sendcmd="),
            },
            "output": {
                "path": destination.to_string_lossy(),
                "sizeBytes": result.size_bytes,
                "encoder": result.encoder,
                "durationSec": result.duration_sec,
                "videoWidth": result.width,
                "videoHeight": result.height,
                "fps": result.fps,
            },
            "measurement": {
                "frames": rows,
                "maxGreenDelta": max_green_delta,
            },
            "comparison": {
                "previewAgreesWithExport": preview_agrees_with_export,
                "phaseBehaviorReproduced": pass,
            },
            "tolerances": {
                "postFixMaxGreenDelta": 8.0,
                "preFixExpectedMinGreenDelta": 80.0,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "keyframe-limit parity evidence failed for phase {phase}: modelCount={model_count}, maxGreenDelta={max_green_delta:.2}, staticOpaque={graph_is_static_opaque}\n{}",
            serde_json::to_string_pretty(&rows).unwrap()
        );
    }

    /// Real FFmpeg evidence for the preview stage / export canvas background
    /// parity. Both the TS CSS probe and the Rust render use the same 100x100
    /// contain-fitted green image on a 640x360 canvas; the pillarbox bars must
    /// be the same #070B1A in both. Pre-fix the preview used theme-specific
    /// near-black voids (#07080A light, #050608 dark) while the exporter used
    /// #070B1A, so contain clips changed background colour on export.
    #[tokio::test]
    #[ignore = "runs a real FFmpeg render and compares it with the Chromium stage PNG"]
    async fn stage_background_parity_ffmpeg_evidence() {
        let phase = std::env::var("FULLMOON_STAGE_BG_PHASE")
            .unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_STAGE_BG_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let evidence = evidence_dir().join("stage-background-parity");
        let fixture_dir = evidence.join("fixtures");
        let fixture = fixture_dir.join("green-square-100.png");
        assert!(fixture.is_file(), "missing fixture {}", fixture.display());
        let project_path = evidence.join("project.json");
        let project_text = std::fs::read_to_string(&project_path)
            .unwrap_or_else(|error| panic!("could not read {}: {error}", project_path.display()));
        let project: StudioProject =
            serde_json::from_str(&project_text).expect("project.json must parse as StudioProject");
        assert_eq!((project.width, project.height, project.fps), (640, 360, 30));
        let clip = project
            .tracks
            .iter()
            .flat_map(|track| track.clips.iter())
            .find(|clip| clip.id == "green-square-clip")
            .expect("green-square-clip missing");
        assert_eq!(clip.fit, StudioFit::Contain);
        assert!(!clip.background_blur);

        let out_dir = evidence.join(&phase);
        let browser_path = out_dir.join("browser.json");
        let browser_text = std::fs::read_to_string(&browser_path)
            .unwrap_or_else(|error| panic!("could not read {}: {error}", browser_path.display()));
        let browser: serde_json::Value =
            serde_json::from_str(&browser_text).expect("browser.json must parse");
        let browser_errors = browser["errors"].as_array().map(Vec::len).unwrap_or(0);
        assert_eq!(browser_errors, 0, "browser probe reported errors");
        let browser_rgb = |theme: &str, region: &str| -> [f64; 3] {
            let rgb = &browser["themes"][theme]["screenshot"][region]["rgb"];
            [
                rgb[0].as_f64().expect("browser rgb channel 0"),
                rgb[1].as_f64().expect("browser rgb channel 1"),
                rgb[2].as_f64().expect("browser rgb channel 2"),
            ]
        };
        let preview_light_left = browser_rgb("light", "leftBar");
        let preview_light_right = browser_rgb("light", "rightBar");
        let preview_dark_left = browser_rgb("dark", "leftBar");
        let preview_dark_right = browser_rgb("dark", "rightBar");
        let preview_light_center = browser_rgb("light", "center");
        let preview_dark_center = browser_rgb("dark", "center");

        let root = scratch_dir("stage-background-evidence");
        let assets = imported_assets(&root, &fixture_dir, &["green-square-100.png"]).await;
        let imported_id = assets[0].id.clone();
        let mut imported = project.clone();
        imported.assets = assets;
        for track in &mut imported.tracks {
            for clip in &mut track.clips {
                if clip.asset_id.is_some() {
                    clip.asset_id = Some(imported_id.clone());
                }
            }
        }
        let name = format!("stage-background-{phase}");
        let destination = out_dir.join(format!("{name}.mp4"));
        let _ = std::fs::remove_file(&destination);
        let req = StudioRenderRequest {
            project: imported,
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3_500,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let mut log = Vec::new();
        let result = run_evidence_render(&root, &out_dir, &name, &req, &mut log).await;
        assert_eq!((result.width, result.height, result.fps), (640, 360, 30));
        let graph_path = out_dir.join(format!("{name}.filter.txt"));
        let graph = std::fs::read_to_string(&graph_path).unwrap_or_default();
        assert!(
            graph.contains("color=c=0x070B1A:s=640x360:r=30:d=1.000,format=gbrap[canvas0]"),
            "export graph changed its canvas background:\n{graph}"
        );
        assert!(
            graph.contains("force_original_aspect_ratio=decrease"),
            "contain-fit image no longer letterboxes:\n{graph}"
        );

        let frame = rgb_frame_from_mp4(&destination, 0, 640, 360);
        let ff_left = mean_rgb_in_region(&frame, 640, 360, 0.02, 0.20, 0.40, 0.60);
        let ff_right = mean_rgb_in_region(&frame, 640, 360, 0.82, 0.98, 0.40, 0.60);
        let ff_center = mean_rgb_in_region(&frame, 640, 360, 0.45, 0.55, 0.40, 0.60);
        let export_canvas = [7.0, 11.0, 26.0];

        let light_left_delta = max_channel_delta(ff_left, preview_light_left);
        let light_right_delta = max_channel_delta(ff_right, preview_light_right);
        let dark_left_delta = max_channel_delta(ff_left, preview_dark_left);
        let dark_right_delta = max_channel_delta(ff_right, preview_dark_right);
        let max_preview_export_delta = light_left_delta
            .max(light_right_delta)
            .max(dark_left_delta)
            .max(dark_right_delta);
        let export_left_is_canvas = max_channel_delta(ff_left, export_canvas) <= 4.0;
        let export_right_is_canvas = max_channel_delta(ff_right, export_canvas) <= 4.0;
        let green_center_ok = mean_rgb_in_region(&frame, 640, 360, 0.45, 0.55, 0.40, 0.60)[1] >= 245.0
            && preview_light_center[1] >= 245.0
            && preview_dark_center[1] >= 245.0;
        let preview_agrees_with_export = max_preview_export_delta <= 3.0;
        let phase_reproduced = if phase == "pre-fix" {
            max_preview_export_delta >= 10.0
        } else {
            preview_agrees_with_export
        };
        let pass = export_left_is_canvas
            && export_right_is_canvas
            && green_center_ok
            && phase_reproduced;

        let summary = serde_json::json!({
            "phase": phase,
            "fixture": fixture.to_string_lossy(),
            "project": project_path.to_string_lossy(),
            "expectedCanvas": { "hex": "#070B1A", "rgb": export_canvas },
            "filterGraph": graph_path.to_string_lossy(),
            "output": {
                "path": destination.to_string_lossy(),
                "sizeBytes": result.size_bytes,
                "encoder": result.encoder,
                "durationSec": result.duration_sec,
                "videoWidth": result.width,
                "videoHeight": result.height,
                "fps": result.fps,
            },
            "ffmpeg": {
                "leftBarRgb": ff_left,
                "rightBarRgb": ff_right,
                "centerRgb": ff_center,
                "leftBarMatchesCanvas": export_left_is_canvas,
                "rightBarMatchesCanvas": export_right_is_canvas,
            },
            "preview": {
                "light": {
                    "leftBarRgb": preview_light_left,
                    "rightBarRgb": preview_light_right,
                    "centerRgb": preview_light_center,
                },
                "dark": {
                    "leftBarRgb": preview_dark_left,
                    "rightBarRgb": preview_dark_right,
                    "centerRgb": preview_dark_center,
                },
            },
            "comparison": {
                "lightLeftBarDelta": light_left_delta,
                "lightRightBarDelta": light_right_delta,
                "darkLeftBarDelta": dark_left_delta,
                "darkRightBarDelta": dark_right_delta,
                "maxPreviewVsExportDelta": max_preview_export_delta,
                "previewAgreesWithExport": preview_agrees_with_export,
                "phaseBehaviorReproduced": phase_reproduced,
                "greenCenterMatchesPreview": green_center_ok,
            },
            "tolerances": {
                "postFixMaxPreviewVsExportDelta": 3.0,
                "preFixExpectedMinPreviewVsExportDelta": 10.0,
                "exportCanvasTolerance": 4.0,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "stage background parity failed for phase {phase}: previewLight={preview_light_left:?}, previewDark={preview_dark_left:?}, exportLeft={ff_left:?}, exportRight={ff_right:?}, maxDelta={max_preview_export_delta:.2}, exportCanvasOk={}/{} , greenCenterOk={green_center_ok}\n{graph}",
            export_left_is_canvas, export_right_is_canvas
        );
    }

    /// Real FFmpeg 7.1.5 evidence for the preview AAC delivery-trim cache key.
    /// `transitionAlpha()` and Rust `clip_fades()` apply explicit fades,
    /// one-click transitionDuration and auto-crossfade to the normalized /
    /// ducked audio envelope, so `previewAudioSignature()` must hash all of
    /// them. This measures the trims that a stale cache would keep versus the
    /// freshly probed export trim.
    #[tokio::test]
    #[ignore = "runs real FFmpeg AAC trim probes and renders normalized/ducked envelope cases"]
    async fn audio_trim_envelope_evidence() {
        let phase = std::env::var("FULLMOON_TRIM_ENVELOPE_PHASE").unwrap_or_else(|_| "after".into());
        assert!(
            phase == "before" || phase == "after",
            "FULLMOON_TRIM_ENVELOPE_PHASE must be before or after, got {phase}"
        );
        let evidence = evidence_dir();
        let fixtures = evidence.join("fixtures");
        ensure_fixtures(&fixtures);
        let outputs = evidence.join("outputs");
        std::fs::create_dir_all(&outputs).unwrap();
        let root = scratch_dir("audio-trim-envelope");
        let assets = imported_assets(&root, &fixtures, &["tone16k-4s.wav"]).await;
        let tone_id = asset_by_name(&assets, "tone16k-4s.wav").id.clone();

        let project_for = |id: &str,
                           transition: StudioTransition,
                           transition_duration: f64,
                           auto_crossfade: bool,
                           duck_overlap: bool| {
            let mut project = base_project(id, 640, 360, 30);
            project.name = format!("audio trim envelope {id}");
            project.assets = assets.clone();
            project.auto_crossfade = auto_crossfade;
            let (voice_start, bed_ducking) = if duck_overlap { (2.0, true) } else { (4.0, false) };
            let mut bed = audio_clip("bed", &tone_id, 0.0, 4.0);
            bed.normalize = true;
            bed.volume = 1.0;
            bed.ducking = bed_ducking;
            bed.transition = transition;
            bed.transition_duration = transition_duration;
            let mut voice = audio_clip("voice", &tone_id, voice_start, 4.0);
            voice.normalize = true;
            voice.volume = 1.0;
            voice.ducking = false;
            voice.transition = transition;
            voice.transition_duration = transition_duration;
            project.tracks = vec![StudioTrack {
                id: "t-audio".into(),
                kind: StudioTrackKind::Audio,
                name: "Audio".into(),
                clips: vec![bed, voice],
                ..StudioTrack::default()
            }];
            normalize_project(&mut project);
            project
        };

        let cases = vec![
            (
                "normalized-transition-none",
                project_for(
                    "transition-none",
                    StudioTransition::None,
                    0.35,
                    false,
                    false,
                ),
            ),
            (
                "normalized-transition-fade",
                project_for(
                    "transition-fade",
                    StudioTransition::Fade,
                    4.0,
                    false,
                    false,
                ),
            ),
            (
                "normalized-duck-crossfade-off",
                project_for(
                    "crossfade-off",
                    StudioTransition::None,
                    0.35,
                    false,
                    true,
                ),
            ),
            (
                "normalized-duck-crossfade-on",
                project_for(
                    "crossfade-on",
                    StudioTransition::None,
                    0.35,
                    true,
                    true,
                ),
            ),
        ];

        let mut rows = Vec::new();
        let mut trims: HashMap<String, f64> = HashMap::new();
        for (name, project) in cases {
            let destination = outputs.join(format!("audio-trim-envelope-{phase}-{name}.mp4"));
            let _ = std::fs::remove_file(&destination);
            let preview = preview_trim_core(&project, false, &root).await.unwrap();
            assert!(preview.probed, "{name}: AAC trim probe did not run");
            assert!(preview.has_audio, "{name}: AAC trim probe missed audio");
            let req = StudioRenderRequest {
                project,
                preset: "local".into(),
                codec: StudioCodec::H264,
                width: 640,
                height: 360,
                fps: 30,
                cap_mb: None,
                bitrate_kbps: 1000,
                destination: Some(destination.to_string_lossy().into_owned()),
            };
            let rendered = render_core(&req, &root, |_| {}).await.unwrap();
            assert!(
                (preview.audio_trim - rendered.audio_trim).abs() < 1e-12,
                "{name}: preview trim {} != export trim {}",
                preview.audio_trim,
                rendered.audio_trim
            );
            let graph = std::fs::read_to_string(&rendered.filter_graph_path).unwrap();
            let graph_copy = outputs.join(format!("audio-trim-envelope-{phase}-{name}.filter.txt"));
            std::fs::write(&graph_copy, &graph).unwrap();
            let probe = ffprobe_info(&destination);
            let audio_stream = probe["streams"]
                .as_array()
                .and_then(|streams| streams.iter().find(|s| s["codec_type"] == "audio"))
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let true_peak = ffmpeg_true_peak_db(&destination);
            assert!(
                true_peak < 0.0,
                "{name}: rendered AAC true peak {true_peak} dBFS must stay below 0 dBFS"
            );
            trims.insert(name.to_string(), rendered.audio_trim);
            rows.push(serde_json::json!({
                "case": name,
                "previewTrim": preview.audio_trim,
                "exportTrim": rendered.audio_trim,
                "trimsMatch": (preview.audio_trim - rendered.audio_trim).abs() < 1e-12,
                "probed": preview.probed,
                "hasDuckEnable": graph.contains("if(gte(n,"),
                "hasTransitionFadeOut": graph.contains("afade=t=out:"),
                "truePeakDb": true_peak,
                "audioCodec": audio_stream["codec_name"],
                "audioBitrate": audio_stream["bit_rate"],
                "audioDuration": audio_stream["duration"],
                "sizeBytes": rendered.size_bytes,
                "output": destination.to_string_lossy(),
                "filterGraph": graph_copy.to_string_lossy(),
            }));
        }
        let transition_delta_db = 20.0
            * (trims["normalized-transition-fade"] / trims["normalized-transition-none"])
                .abs()
                .log10();
        let crossfade_delta_db = 20.0
            * (trims["normalized-duck-crossfade-on"]
                / trims["normalized-duck-crossfade-off"])
                .abs()
                .log10();
        let ffmpeg_version = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .and_then(|text| text.lines().next().map(str::to_string))
            .unwrap_or_default();
        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "ffmpegVersion": ffmpeg_version,
            "renderer": "preview_trim_core / render_core real FFmpeg AAC 160k + H.264",
            "fixture": "tone16k-4s.wav (16 kHz sine, 48 kHz PCM, peak ~0.2165)",
            "cases": rows,
            "pairs": {
                "transitionFadeVsNone": {
                    "falseKeyTriggers": ["clip.transition", "clip.transitionDuration"],
                    "trimNone": trims["normalized-transition-none"],
                    "trimFade": trims["normalized-transition-fade"],
                    "trimDeltaDb": transition_delta_db
                },
                "autoCrossfadeOnVsOff": {
                    "falseKeyTriggers": ["project.autoCrossfade", "clip.crossfade"],
                    "trimOff": trims["normalized-duck-crossfade-off"],
                    "trimOn": trims["normalized-duck-crossfade-on"],
                    "trimDeltaDb": crossfade_delta_db
                }
            },
            "pass": transition_delta_db > 0.25 && crossfade_delta_db > 0.25
        });
        std::fs::write(
            evidence.join(format!("audio-trim-envelope-{phase}.ffmpeg.json")),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            transition_delta_db > 0.25,
            "transition envelope must change the FFmpeg AAC trim, got {transition_delta_db:.3} dB"
        );
        assert!(
            crossfade_delta_db > 0.25,
            "auto-crossfade envelope must change the FFmpeg AAC trim, got {crossfade_delta_db:.3} dB"
        );
    }

    async fn render_legacy_evidence_case(
        root: &Path,
        out_dir: &Path,
        name: &str,
        project: StudioProject,
        log: &mut Vec<serde_json::Value>,
    ) -> (StudioRenderResult, PathBuf) {
        let mp4 = out_dir.join(format!("{name}.mp4"));
        let _ = std::fs::remove_file(&mp4);
        let req = StudioRenderRequest {
            project,
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 1_500,
            destination: Some(mp4.to_string_lossy().into_owned()),
        };
        let result = run_evidence_render(root, out_dir, name, &req, log).await;
        assert_eq!((result.width, result.height), (640, 360));
        (result, mp4)
    }

    /// Real FFmpeg evidence for the legacy clip effect defaults. A v0 project
    /// written before blend/fit/colorPreset/transition/backgroundBlur/
    /// normalize/ducking existed is decoded by the TS codec and by Rust. Rust
    /// serde fills the absent keys with Normal/Contain/None/false, so the
    /// FFmpeg render has no transition fade; pre-fix TS left them `undefined`,
    /// and `transitionAlpha()` read `clip.transition !== "none"` as an active
    /// transition, fading preview opacity and audio gain over the last 0.35 s.
    /// Renders the explicit reference and the raw legacy JSON through
    /// `render_core()`, samples the tail frames and audio level, and compares
    /// them with the TS preview envelope recorded in `<phase>/model.json`.
    /// Also replays the TS-encoded `.fmproj` saves through the native decoder:
    /// pre-fix the invalid-enum save is rejected (`unknown variant`), post-fix
    /// it clamps to the defaults, decodes and renders.
    #[tokio::test]
    #[ignore = "runs real FFmpeg renders of a legacy project and its TS-reencoded .fmproj saves"]
    async fn legacy_clip_defaults_ffmpeg_evidence() {
        let phase = std::env::var("FULLMOON_LEGACY_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_LEGACY_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let evidence = evidence_dir().join("legacy-clip-defaults");
        let fixture_dir = evidence.join("fixtures");
        let out_dir = evidence.join(&phase);
        let fixture = fixture_dir.join("legacy-green.png");
        assert!(fixture.is_file(), "missing fixture {}", fixture.display());

        let read_project = |path: &Path| -> StudioProject {
            let text = std::fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
            serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("could not parse {}: {error}", path.display()))
        };
        let model: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(out_dir.join("model.json")).unwrap())
                .unwrap();

        let root = scratch_dir("legacy-clip-defaults-evidence");
        let assets = imported_assets(
            &root,
            &fixture_dir,
            &["legacy-green.png", "legacy-blue.png", "tone-4s.wav"],
        )
        .await;
        let prepare = |source: &StudioProject| -> StudioProject {
            let mut project = source.clone();
            let names: HashMap<String, String> = source
                .assets
                .iter()
                .map(|asset| (asset.id.clone(), asset.name.clone()))
                .collect();
            project.assets = assets.clone();
            for track in &mut project.tracks {
                for clip in &mut track.clips {
                    if let Some(name) = clip.asset_id.as_deref().and_then(|id| names.get(id)) {
                        if let Some(imported) = assets.iter().find(|asset| asset.name == *name) {
                            clip.asset_id = Some(imported.id.clone());
                        }
                    }
                }
            }
            project
        };

        let reference = prepare(&read_project(&evidence.join("reference.project.json")));
        let legacy = prepare(&read_project(&out_dir.join("legacy.project.json")));

        let mut log = Vec::new();
        let (_, reference_mp4) = render_legacy_evidence_case(
            &root,
            &out_dir,
            "legacy-clip-defaults-reference",
            reference,
            &mut log,
        )
        .await;
        let (_, legacy_mp4) = render_legacy_evidence_case(
            &root,
            &out_dir,
            "legacy-clip-defaults-legacy",
            legacy,
            &mut log,
        )
        .await;

        let green_at = |path: &Path, frame: u32| -> f64 {
            let rgb = rgb_frame_from_mp4(path, frame, 640, 360);
            mean_rgb_in_region(&rgb, 640, 360, 0.44, 0.56, 0.40, 0.60)[1]
        };
        let samples = model["samples"].as_array().expect("model.json samples").clone();
        let steady_frame = samples[0]["frame"].as_u64().unwrap() as u32;
        let steady_legacy = green_at(&legacy_mp4, steady_frame);
        let steady_reference = green_at(&reference_mp4, steady_frame);
        assert!(
            steady_legacy > 150.0,
            "legacy export steady green {steady_legacy} is not the fixture colour"
        );
        let steady_peak = ffmpeg_segment_peak_db(&legacy_mp4, 0.95, 0.1);

        let mut rows = Vec::new();
        let mut max_video_mismatch = 0.0_f64;
        let mut max_reference_delta = 0.0_f64;
        let mut min_export_ratio = 1.0_f64;
        let mut max_audio_mismatch_db = 0.0_f64;
        let mut audio_windows = 0usize;
        for sample in &samples {
            let time = sample["time"].as_f64().unwrap();
            let frame = sample["frame"].as_u64().unwrap() as u32;
            let export_ratio = green_at(&legacy_mp4, frame) / steady_legacy;
            let reference_ratio = green_at(&reference_mp4, frame) / steady_reference;
            let preview_alpha = sample["previewAlpha"].as_f64().unwrap();
            let video_mismatch = (preview_alpha - export_ratio).abs();
            max_video_mismatch = max_video_mismatch.max(video_mismatch);
            max_reference_delta = max_reference_delta.max((export_ratio - reference_ratio).abs());
            min_export_ratio = min_export_ratio.min(export_ratio);
            let mut audio_db_mismatch = None;
            if (1.65..=1.95).contains(&time) {
                let tail_peak = ffmpeg_segment_peak_db(&legacy_mp4, time - 0.05, 0.1);
                let measured_db = tail_peak - steady_peak;
                let preview_gain = sample["previewAudioGain"].as_f64().unwrap();
                let preview_db = 20.0 * preview_gain.max(1e-6).log10();
                let mismatch = (preview_db - measured_db).abs();
                max_audio_mismatch_db = max_audio_mismatch_db.max(mismatch);
                audio_windows += 1;
                audio_db_mismatch = Some(mismatch);
            }
            rows.push(serde_json::json!({
                "time": time,
                "frame": frame,
                "previewAlpha": preview_alpha,
                "referenceAlpha": sample["referenceAlpha"].as_f64().unwrap(),
                "exportOpacityRatio": export_ratio,
                "referenceOpacityRatio": reference_ratio,
                "videoMismatch": video_mismatch,
                "previewAudioGain": sample["previewAudioGain"].as_f64().unwrap(),
                "audioDbMismatch": audio_db_mismatch,
            }));
        }

        // TS save -> native decode. `decode_project_file` runs the same serde
        // defaults as the loader, so the missing-key save loads in both phases
        // while the invalid-enum save only loads once TS clamps the strings.
        let legacy_save = std::fs::read_to_string(out_dir.join("ts-reencoded-legacy.fmproj"))
            .expect("ts-reencoded-legacy.fmproj");
        let legacy_decode = decode_project_file(legacy_save.as_bytes());
        let legacy_decode_ok = legacy_decode.is_ok();
        let legacy_decode_fields = legacy_decode.as_ref().ok().map(|project| {
            let clip = &project.tracks[0].clips[0];
            serde_json::json!({
                "blend": format!("{:?}", clip.blend),
                "fit": format!("{:?}", clip.fit),
                "colorPreset": format!("{:?}", clip.color_preset),
                "transition": format!("{:?}", clip.transition),
                "transitionDuration": clip.transition_duration,
                "backgroundBlur": clip.background_blur,
                "normalize": clip.normalize,
                "ducking": clip.ducking,
            })
        });
        let invalid_save = std::fs::read_to_string(out_dir.join("ts-reencoded-invalid.fmproj"))
            .expect("ts-reencoded-invalid.fmproj");
        let invalid_decode = decode_project_file(invalid_save.as_bytes());
        let invalid_decode_ok = invalid_decode.is_ok();
        let invalid_decode_error = invalid_decode
            .as_ref()
            .err()
            .map(|error| format!("{}: {error}", error.code()));
        let invalid_decode_fields = invalid_decode.as_ref().ok().map(|project| {
            let clip = &project.tracks[0].clips[0];
            serde_json::json!({
                "blend": format!("{:?}", clip.blend),
                "fit": format!("{:?}", clip.fit),
                "colorPreset": format!("{:?}", clip.color_preset),
                "transition": format!("{:?}", clip.transition),
                "backgroundBlur": clip.background_blur,
                "normalize": clip.normalize,
                "ducking": clip.ducking,
            })
        });
        let defaults_ok = legacy_decode_fields
            .as_ref()
            .map(|fields| {
                fields["blend"] == "Normal"
                    && fields["fit"] == "Contain"
                    && fields["colorPreset"] == "None"
                    && fields["transition"] == "None"
                    && fields["backgroundBlur"] == false
                    && fields["normalize"] == false
                    && fields["ducking"] == false
            })
            .unwrap_or(false);
        let invalid_defaults_ok = invalid_decode_fields
            .as_ref()
            .map(|fields| {
                fields["blend"] == "Normal"
                    && fields["fit"] == "Contain"
                    && fields["colorPreset"] == "None"
                    && fields["transition"] == "None"
                    && fields["backgroundBlur"] == false
                    && fields["normalize"] == false
                    && fields["ducking"] == false
            })
            .unwrap_or(false);

        let mut reencoded_cases = Vec::new();
        let mut reencoded_pass = true;
        match legacy_decode {
            Ok(project) => {
                let (_, mp4) = render_legacy_evidence_case(
                    &root,
                    &out_dir,
                    "legacy-clip-defaults-reencoded-legacy",
                    prepare(&project),
                    &mut log,
                )
                .await;
                let tail_ratio = green_at(&mp4, 59) / green_at(&mp4, 30);
                reencoded_pass &= tail_ratio >= 0.97;
                reencoded_cases.push(serde_json::json!({
                    "case": "ts-reencoded-legacy.fmproj",
                    "tailOpacityRatio": tail_ratio,
                    "tailKeepsClipOpacity": tail_ratio >= 0.97,
                }));
            }
            Err(_) => reencoded_pass = false,
        }
        match invalid_decode {
            Ok(project) => {
                let (_, mp4) = render_legacy_evidence_case(
                    &root,
                    &out_dir,
                    "legacy-clip-defaults-reencoded-invalid",
                    prepare(&project),
                    &mut log,
                )
                .await;
                let tail_ratio = green_at(&mp4, 59) / green_at(&mp4, 30);
                reencoded_pass &= tail_ratio >= 0.97;
                reencoded_cases.push(serde_json::json!({
                    "case": "ts-reencoded-invalid.fmproj",
                    "tailOpacityRatio": tail_ratio,
                    "tailKeepsClipOpacity": tail_ratio >= 0.97,
                }));
            }
            Err(_) => {}
        }

        let export_clean = min_export_ratio >= 0.97 && max_reference_delta <= 0.03;
        let pass = if phase == "pre-fix" {
            // Pre-fix: TS preview applies the ghost 0.35 s fade while the real
            // FFmpeg export stays at full opacity/level, and the TS save of a
            // project with unknown enum strings is a .fmproj the native
            // decoder rejects.
            export_clean
                && max_video_mismatch >= 0.25
                && max_audio_mismatch_db >= 5.0
                && legacy_decode_ok
                && defaults_ok
                && !invalid_decode_ok
                && reencoded_pass
        } else {
            export_clean
                && max_video_mismatch <= 0.03
                && max_audio_mismatch_db <= 1.5
                && legacy_decode_ok
                && defaults_ok
                && invalid_decode_ok
                && invalid_defaults_ok
                && reencoded_pass
        };

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "legacy clip effect defaults: TS preview envelope must match the Rust serde defaults the FFmpeg export uses",
            "model": out_dir.join("model.json").to_string_lossy(),
            "outputs": {
                "reference": reference_mp4.to_string_lossy(),
                "legacy": legacy_mp4.to_string_lossy(),
            },
            "measurement": {
                "steadyGreen": steady_legacy,
                "steadyReferenceGreen": steady_reference,
                "steadyPeakDb": steady_peak,
                "frames": rows,
                "maxVideoMismatch": max_video_mismatch,
                "maxReferenceDelta": max_reference_delta,
                "minExportOpacityRatio": min_export_ratio,
                "maxAudioMismatchDb": max_audio_mismatch_db,
                "audioWindows": audio_windows,
            },
            "nativeDecode": {
                "tsReencodedLegacy": { "ok": legacy_decode_ok, "fields": legacy_decode_fields },
                "tsReencodedInvalid": {
                    "ok": invalid_decode_ok,
                    "error": invalid_decode_error,
                    "fields": invalid_decode_fields,
                },
                "reencodedRenderCases": reencoded_cases,
            },
            "tolerances": {
                "postFixMaxVideoMismatch": 0.03,
                "postFixMaxAudioMismatchDb": 1.5,
                "preFixMinVideoMismatch": 0.25,
                "preFixMinAudioMismatchDb": 5.0,
                "minExportOpacityRatio": 0.97,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "legacy clip defaults evidence failed for phase {phase}: minExportOpacity={min_export_ratio:.3}, maxVideoMismatch={max_video_mismatch:.3}, maxAudioMismatchDb={max_audio_mismatch_db:.2}, legacyDecode={legacy_decode_ok}, invalidDecode={invalid_decode_ok}, reencodedPass={reencoded_pass}\n{}",
            serde_json::to_string_pretty(&rows).unwrap()
        );
    }

    /// Real FFmpeg evidence for the legacy chroma-key default mismatch. A
    /// project that persisted only `{enabled, color}` is decoded by Rust with
    /// `StudioChromaKey::default()` (similarity 0.25, blend 0.12). Pre-fix TS
    /// normalized the same file to 0.28/0.08, so the TS-normalized project
    /// rendered with FFmpeg produced a visibly different keyed alpha than the
    /// raw legacy document/native decoder path. This test renders opaque and
    /// canvas references plus the raw and TS-normalized project through
    /// `render_core()`, derives the measured alpha from the real H.264 frames,
    /// and checks the TS preview prediction against each export.
    #[tokio::test]
    #[ignore = "runs real FFmpeg chroma-key renders and compares TS legacy defaults with native defaults"]
    async fn chroma_key_legacy_defaults_ffmpeg_evidence() {
        let phase = std::env::var("FULLMOON_CHROMA_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_CHROMA_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let evidence = evidence_dir().join("chroma-legacy-defaults");
        let fixture_dir = evidence.join("fixtures");
        let out_dir = evidence.join(&phase);
        for fixture in ["chroma-foreground.png", "chroma-transparent.png"] {
            let path = fixture_dir.join(fixture);
            assert!(path.is_file(), "missing fixture {}", path.display());
        }

        let model: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(out_dir.join("model.json")).unwrap())
                .unwrap();

        let root = scratch_dir("chroma-legacy-defaults-evidence");
        let assets = imported_assets(
            &root,
            &fixture_dir,
            &["chroma-foreground.png", "chroma-transparent.png"],
        )
        .await;

        let read_project = |name: &str| -> StudioProject {
            let path = out_dir.join(name);
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
            serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("could not parse {}: {error}", path.display()))
        };
        let prepare = |source: &StudioProject| -> StudioProject {
            let mut project = source.clone();
            let names: HashMap<String, String> = source
                .assets
                .iter()
                .map(|asset| (asset.id.clone(), asset.name.clone()))
                .collect();
            project.assets = assets.clone();
            for track in &mut project.tracks {
                for clip in &mut track.clips {
                    if let Some(name) = clip.asset_id.as_deref().and_then(|id| names.get(id)) {
                        if let Some(imported) = assets.iter().find(|asset| asset.name == *name) {
                            clip.asset_id = Some(imported.id.clone());
                        }
                    }
                }
            }
            project
        };
        // Native decode must keep Rust's canonical defaults in both phases.
        let raw_bytes = std::fs::read(out_dir.join("raw.project.json")).unwrap();
        let raw_project = decode_project_file(&raw_bytes).expect("native decode raw legacy project");
        let native_key = raw_project
            .tracks
            .iter()
            .flat_map(|track| track.clips.iter())
            .find(|clip| clip.id == "clip-chroma")
            .expect("clip-chroma")
            .chroma_key
            .clone();
        let native_defaults_ok = !native_key.enabled
            || ((native_key.similarity - 0.25).abs() < 1e-9
                && (native_key.blend - 0.12).abs() < 1e-9);
        assert!(
            native_defaults_ok,
            "native decoder did not apply 0.25/0.12, got {}/{}",
            native_key.similarity, native_key.blend
        );

        let ts_project = read_project("ts-normalized.project.json");
        let ts_key = ts_project
            .tracks
            .iter()
            .flat_map(|track| track.clips.iter())
            .find(|clip| clip.id == "clip-chroma")
            .expect("clip-chroma")
            .chroma_key
            .clone();
        let ts_similarity = ts_key.similarity;
        let ts_blend = ts_key.blend;

        let opaque_project = prepare(&read_project("opaque.project.json"));
        let canvas_project = prepare(&read_project("canvas.project.json"));
        let raw_prepared = prepare(&raw_project);
        let ts_prepared = prepare(&ts_project);

        let mut log = Vec::new();
        let (_, opaque_mp4) = render_legacy_evidence_case(
            &root,
            &out_dir,
            "chroma-legacy-defaults-opaque",
            opaque_project,
            &mut log,
        )
        .await;
        let (_, canvas_mp4) = render_legacy_evidence_case(
            &root,
            &out_dir,
            "chroma-legacy-defaults-canvas",
            canvas_project,
            &mut log,
        )
        .await;
        let (_, raw_mp4) = render_legacy_evidence_case(
            &root,
            &out_dir,
            "chroma-legacy-defaults-raw",
            raw_prepared,
            &mut log,
        )
        .await;
        let (_, ts_mp4) = render_legacy_evidence_case(
            &root,
            &out_dir,
            "chroma-legacy-defaults-ts-normalized",
            ts_prepared,
            &mut log,
        )
        .await;

        let raw_filter = std::fs::read_to_string(
            out_dir.join("chroma-legacy-defaults-raw.filter.txt"),
        )
        .expect("raw filter graph");
        let ts_filter = std::fs::read_to_string(
            out_dir.join("chroma-legacy-defaults-ts-normalized.filter.txt"),
        )
        .expect("ts filter graph");
        let raw_key_filter = "chromakey=0x00FF00:0.2500:0.1200";
        let expected_ts_filter = format!("chromakey=0x00FF00:{ts_similarity:.4}:{ts_blend:.4}");
        assert!(
            raw_filter.contains(raw_key_filter),
            "raw legacy filter did not use Rust defaults:\n{raw_filter}"
        );
        assert!(
            ts_filter.contains(&expected_ts_filter),
            "TS-normalized filter {} did not match decoded key {expected_ts_filter}:\n{ts_filter}",
            ts_filter
        );

        let center_rgb = |path: &Path| -> [f64; 3] {
            let frame = rgb_frame_from_mp4(path, 15, 640, 360);
            mean_rgb_in_region(&frame, 640, 360, 0.45, 0.55, 0.45, 0.55)
        };
        let opaque_rgb = center_rgb(&opaque_mp4);
        let canvas_rgb = center_rgb(&canvas_mp4);
        let raw_rgb = center_rgb(&raw_mp4);
        let ts_rgb = center_rgb(&ts_mp4);

        // P = alpha * opaque + (1 - alpha) * canvas; least-squares projection
        // over all three channels removes H.264 RGB quantization noise.
        let alpha_of = |p: [f64; 3]| -> f64 {
            let mut num = 0.0_f64;
            let mut den = 0.0_f64;
            for channel in 0..3 {
                let fg = opaque_rgb[channel] - canvas_rgb[channel];
                num += (p[channel] - canvas_rgb[channel]) * fg;
                den += fg * fg;
            }
            if den > 1e-6 { num / den } else { 0.0 }
        };
        let raw_alpha = alpha_of(raw_rgb);
        let ts_alpha = alpha_of(ts_rgb);
        let alpha_delta = (raw_alpha - ts_alpha).abs();

        let predicted_ts_alpha = model["predictedAlpha"].as_f64().expect("predictedAlpha");
        let canonical_alpha = model["canonicalPreviewAlpha"]
            .as_f64()
            .expect("canonicalPreviewAlpha");
        let ts_preview_mismatch = (ts_alpha - predicted_ts_alpha).abs();
        let rust_default_mismatch = (raw_alpha - canonical_alpha).abs();

        let pass = if phase == "pre-fix" {
            (ts_similarity - 0.28).abs() < 1e-9
                && (ts_blend - 0.08).abs() < 1e-9
                && alpha_delta >= 0.15
                && ts_preview_mismatch <= 0.03
                && rust_default_mismatch <= 0.03
        } else {
            (ts_similarity - 0.25).abs() < 1e-9
                && (ts_blend - 0.12).abs() < 1e-9
                && alpha_delta <= 0.02
                && ts_preview_mismatch <= 0.03
                && rust_default_mismatch <= 0.03
        };

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "legacy chroma-key partial block: TS decode/preview defaults must match Rust StudioChromaKey::default()/FFmpeg",
            "model": out_dir.join("model.json").to_string_lossy(),
            "outputs": {
                "opaque": opaque_mp4.to_string_lossy(),
                "canvas": canvas_mp4.to_string_lossy(),
                "raw": raw_mp4.to_string_lossy(),
                "tsNormalized": ts_mp4.to_string_lossy(),
            },
            "nativeDecode": {
                "similarity": native_key.similarity,
                "blend": native_key.blend,
                "defaultsOk": native_defaults_ok,
            },
            "tsDecode": {
                "similarity": ts_similarity,
                "blend": ts_blend,
                "usesRustDefaults": (ts_similarity - 0.25).abs() < 1e-9
                    && (ts_blend - 0.12).abs() < 1e-9,
            },
            "filterGraph": {
                "rawChroma": raw_key_filter,
                "tsChroma": expected_ts_filter,
                "rawHasRustDefaults": raw_filter.contains(raw_key_filter),
                "tsHasDecodedValues": ts_filter.contains(&expected_ts_filter),
            },
            "measurement": {
                "opaqueCenterRgb": opaque_rgb,
                "canvasCenterRgb": canvas_rgb,
                "rawCenterRgb": raw_rgb,
                "tsCenterRgb": ts_rgb,
                "rawAlpha": raw_alpha,
                "tsAlpha": ts_alpha,
                "alphaDelta": alpha_delta,
                "predictedTsPreviewAlpha": predicted_ts_alpha,
                "canonicalRustDefaultPreviewAlpha": canonical_alpha,
                "tsPreviewMismatch": ts_preview_mismatch,
                "rustDefaultMismatch": rust_default_mismatch,
            },
            "tolerances": {
                "preFixMinAlphaDelta": 0.15,
                "postFixMaxAlphaDelta": 0.02,
                "maxPreviewMismatch": 0.03,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "chroma legacy defaults evidence failed for phase {phase}: ts={ts_similarity}/{ts_blend}, alpha raw={raw_alpha:.4} ts={ts_alpha:.4} delta={alpha_delta:.4}, previewMismatch={ts_preview_mismatch:.4}, rustDefaultMismatch={rust_default_mismatch:.4}\n{}",
            serde_json::to_string_pretty(&summary).unwrap()
        );
    }

    /// Real-FFmpeg evidence for the non-frame-aligned trim in-point preview
    /// mismatch. The TS project trims a 30 fps clip to `sourceStart = 0.05`
    /// (the Inspector step is 0.05, and an off-grid split produces the same
    /// shape). FFmpeg's accurate `-ss` seek keeps the first video frame whose
    /// PTS is at or after the requested time, and Rust
    /// `align_source_start_to_frame()` snaps the input seek to that ceil frame
    /// grid (frame 2 = 0.066667 s) for the video layer and its paired audio.
    /// The pre-fix TS preview sought the raw 0.05 s: Chromium presents the
    /// last frame at or before currentTime (frame 1) and the preview `<audio>`
    /// started one frame before the export. Renders the exact TS project
    /// through `render_core()` over the luma-numbered fixture, measures the
    /// exported first frames and tone onset, and compares them with the
    /// headless-Chromium probe and the TS model targets.
    #[tokio::test]
    #[ignore = "runs a real FFmpeg trim-frame render and compares exported frames/audio with the browser preview evidence"]
    async fn trim_frame_align_ffmpeg_evidence() {
        let phase = std::env::var("FULLMOON_TRIM_FRAME_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_TRIM_FRAME_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let evidence = evidence_dir().join("trim-frame-align");
        let fixture_dir = evidence.join("fixtures");
        let fixture = fixture_dir.join("numbered-30.mp4");
        assert!(fixture.is_file(), "missing fixture {}", fixture.display());
        let out_dir = evidence.join(&phase);
        let read_json = |path: &Path| -> serde_json::Value {
            let text = std::fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
            serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("could not parse {}: {error}", path.display()))
        };
        let model = read_json(&out_dir.join("model.json"));
        let browser = read_json(&out_dir.join("browser.json"));
        let project: StudioProject =
            serde_json::from_str(&std::fs::read_to_string(evidence.join("project.json")).unwrap())
                .expect("project.json must parse as StudioProject");
        assert_eq!((project.width, project.height, project.fps), (640, 360, 30));

        let root = scratch_dir("trim-frame-align-evidence");
        let assets = imported_assets(&root, &fixture_dir, &["numbered-30.mp4"]).await;
        let imported = asset_by_name(&assets, "numbered-30.mp4");
        let mut imported_project = project.clone();
        imported_project.assets = assets.clone();
        for track in &mut imported_project.tracks {
            for clip in &mut track.clips {
                if clip.asset_id.is_some() {
                    clip.asset_id = Some(imported.id.clone());
                }
            }
        }
        let (clip_source_start, clip_source_span, clip_duration) = {
            let clip = imported_project
                .tracks
                .iter()
                .flat_map(|track| track.clips.iter())
                .find(|clip| clip.id == "offgrid")
                .expect("offgrid clip");
            (clip.source_start, clip.source_span, clip.duration)
        };
        // Rust snaps the input seek to frame 2 (2/30 s) minus the 0.1 ms
        // accurate-seek guard; the preview aims inside frame 2 instead.
        let aligned_start = align_source_start_to_frame(clip_source_start, imported.fps);
        let frame_time = 2.0 / 30.0;
        assert!(
            (aligned_start - (frame_time - 0.0001)).abs() < 1e-9,
            "30 fps ceil grid for 0.05 s must be frame 2 minus the -ss guard, got {aligned_start}"
        );

        // The planned input seek is the real `-ss` value FFmpeg receives.
        let settings = clips::load_settings().await;
        let resolved = resolve_project_media(&root, &imported_project, &settings)
            .await
            .expect("numbered fixture must resolve");
        let plan_dir = root.join("plan");
        std::fs::create_dir_all(&plan_dir).unwrap();
        let planned = build_render_plan(&imported_project, &resolved, &plan_dir, 640, 360, 30, 1.0)
            .expect("trim-frame plan");
        let planned_input_seek = planned
            .inputs
            .first()
            .and_then(|input| input.start_sec)
            .expect("video input must carry an -ss seek");
        assert!(
            (planned_input_seek - aligned_start).abs() < 1e-6,
            "planned -ss {} != aligned input seek {}",
            planned_input_seek,
            aligned_start
        );

        let name = format!("trim-frame-align-{phase}");
        let destination = out_dir.join(format!("{name}.mp4"));
        let _ = std::fs::remove_file(&destination);
        let req = StudioRenderRequest {
            project: imported_project,
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3_000,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let mut log = Vec::new();
        let result = run_evidence_render(&root, &out_dir, &name, &req, &mut log).await;
        let graph_path = out_dir.join(format!("{name}.filter.txt"));
        let graph = std::fs::read_to_string(&graph_path).unwrap_or_default();
        assert!(
            graph.contains("trim=start=0:duration=1.0000") && graph.contains("fps=30"),
            "unexpected trim/fps chain:\n{graph}"
        );

        // Frame index from the luma-coded fixture (Y = 16 + 3*N). Every pixel
        // of a frame is identical, so the first Y byte carries the index.
        let frame_index = |index: u32| -> i32 {
            let filter = format!("select=eq(n\\,{index})");
            let output = std::process::Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-i"])
                .arg(&destination)
                .args(["-vf", &filter, "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "yuv420p", "-"])
                .output()
                .expect("ffmpeg frame sample failed to start");
            assert!(output.status.success(), "ffmpeg frame sample failed at {index}");
            assert_eq!(
                output.stdout.len(),
                640usize * 360usize * 3 / 2,
                "unexpected decoded frame size at frame {index}"
            );
            let y = f64::from(output.stdout[(360 / 2) * 640 + 320]);
            ((y - 16.0) / 3.0).round() as i32
        };
        let exported_frames: Vec<i32> = (0..4).map(frame_index).collect();
        assert_eq!(
            exported_frames,
            vec![2, 3, 4, 5],
            "export must start on the ceil source frame 2 and advance one frame per output frame"
        );

        // Tone onset: the fixture's 1 kHz burst starts at source t = 0.5 s, so
        // a clip seeked to the aligned in-point delivers it at ~0.4333 s.
        let audio = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(&destination)
            .args(["-f", "s16le", "-ac", "1", "-ar", "48000", "-"])
            .output()
            .expect("ffmpeg audio decode failed to start");
        assert!(audio.status.success(), "ffmpeg audio decode failed");
        let samples: Vec<i16> = audio
            .stdout
            .chunks_exact(2)
            .map(|chunk| i16::from_le_bytes([chunk[0], chunk[1]]))
            .collect();
        let tone_idx = samples
            .iter()
            .position(|sample| sample.unsigned_abs() > 1500)
            .expect("exported audio lost the 1 kHz tone burst");
        let export_tone_sec = tone_idx as f64 / 48_000.0;
        let expected_tone_sec = 0.5 - aligned_start;
        assert!(
            (export_tone_sec - expected_tone_sec).abs() < 0.005,
            "export tone onset {export_tone_sec:.5} s is not at source 0.5 s minus aligned start ({expected_tone_sec:.5} s)"
        );

        let browser_preview = &browser["preview"];
        let displayed_frame = browser_preview["displayedFrame"].as_i64().unwrap_or(-999);
        let video_current_time = browser_preview["videoCurrentTime"].as_f64().unwrap_or(f64::NAN);
        let audio_current_time = browser_preview["audioCurrentTime"].as_f64().unwrap_or(f64::NAN);
        let preview_errors = browser["errors"].as_array().map(|errors| errors.len()).unwrap_or(0);
        let model_preview_target = model["preview"]["videoTarget"].as_f64().unwrap_or(f64::NAN);
        let model_audio_target = model["preview"]["audioTarget"].as_f64().unwrap_or(f64::NAN);
        let model_aligned = model["preview"]["alignedFrameTime"].as_f64();
        let frame_delta = displayed_frame - i64::from(exported_frames[0]);
        let preview_tone_sec = 0.5 - model_audio_target;
        let audio_phase_delta = preview_tone_sec - export_tone_sec;
        let model_aligned_with_export =
            model_aligned.map(|aligned| (model_preview_target - aligned).abs() < 1e-9).unwrap_or(false);

        let pass = preview_errors == 0
            && displayed_frame > 0
            && (planned_input_seek - aligned_start).abs() < 1e-6
            && exported_frames == vec![2, 3, 4, 5]
            && (export_tone_sec - expected_tone_sec).abs() < 0.005
            && if phase == "pre-fix" {
                displayed_frame == 1
                    && (video_current_time - 0.05).abs() < 1e-6
                    && (audio_current_time - 0.05).abs() < 1e-6
                    && (model_preview_target - 0.05).abs() < 1e-9
                    && !model_aligned_with_export
                    && frame_delta == -1
                    && audio_phase_delta >= 0.01
            } else {
                displayed_frame == 2
                    && video_current_time >= 2.0 / 30.0
                    && video_current_time <= 2.0 / 30.0 + 1e-4
                    && (video_current_time - model_preview_target).abs() < 1e-4
                    && (audio_current_time - 2.0 / 30.0).abs() < 1e-6
                    && (model_preview_target - 2.0 / 30.0).abs() < 1e-9
                    && model_aligned_with_export
                    && frame_delta == 0
                    && audio_phase_delta.abs() <= 0.003
            };

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "non-frame-aligned trim in-point: preview video/audio must start on the same ceil frame grid as the FFmpeg export",
            "fixture": fixture.to_string_lossy(),
            "canvas": [640, 360],
            "fps": 30,
            "clip": {
                "sourceStart": clip_source_start,
                "sourceSpan": clip_source_span,
                "duration": clip_duration,
            },
            "filterGraph": graph_path.to_string_lossy(),
            "output": {
                "path": destination.to_string_lossy(),
                "sizeBytes": result.size_bytes,
                "encoder": result.encoder,
                "videoWidth": result.width,
                "videoHeight": result.height,
            },
            "export": {
                "plannedInputSeekSec": planned_input_seek,
                "firstFrames": exported_frames,
                "firstFrameIndex": exported_frames[0],
                "toneOnsetSec": export_tone_sec,
                "expectedToneOnsetSec": expected_tone_sec,
            },
            "preview": {
                "displayedFrame": displayed_frame,
                "videoCurrentTime": video_current_time,
                "audioCurrentTime": audio_current_time,
                "modelVideoTarget": model_preview_target,
                "modelAudioTarget": model_audio_target,
                "modelAlignedFrameTime": model_aligned,
                "modelAlignedWithExport": model_aligned_with_export,
                "errors": preview_errors,
            },
            "delta": {
                "previewVsExportFrame": frame_delta,
                "previewToneOutputSec": preview_tone_sec,
                "previewVsExportTonePhaseSec": audio_phase_delta,
            },
            "tolerances": {
                "inputSeekSec": 0.000001,
                "exportToneOnsetSec": 0.005,
                "postFixVideoCurrentTimeInsideFrameSec": 0.0001,
                "postFixAudioPhaseSec": 0.003,
                "preFixMinAudioPhaseSec": 0.01,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "trim-frame alignment evidence failed for phase {phase}: {}",
            serde_json::to_string_pretty(&summary).unwrap()
        );
    }

    /// Real FFmpeg evidence for the preview tail source-clamp defect.
    /// The exporter trims media to the full `source_span`
    /// (`trim=start=0:duration=source_span` / `atrim=start=0:duration=...`),
    /// but the pre-fix preview clamped both <video> and embedded <audio> at
    /// `sourceSpan - 0.04`. On a 60 fps clip that froze the last two frames
    /// (118 at 1.9667 s and 119 at 1.9833 s) and the final 40 ms of audio
    /// while FFmpeg exported them. This test renders the exact TS project
    /// through `render_core()`, measures the exported final frames/audio, and
    /// compares them against the phase's model + headless-Chromium evidence.
    #[tokio::test]
    #[ignore = "runs a real FFmpeg tail render and compares exported frames/audio with browser preview evidence"]
    async fn preview_tail_source_clamp_ffmpeg_evidence() {
        let phase = std::env::var("FULLMOON_PREVIEW_TAIL_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_PREVIEW_TAIL_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let evidence = evidence_dir().join("preview-tail-source-clamp");
        let fixture_dir = evidence.join("fixtures");
        let fixture = fixture_dir.join("tail-frame-60.mp4");
        assert!(fixture.is_file(), "missing fixture {}", fixture.display());
        let out_dir = evidence.join(&phase);
        let read_json = |path: &Path| -> serde_json::Value {
            let text = std::fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
            serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("could not parse {}: {error}", path.display()))
        };
        let model = read_json(&out_dir.join("model.json"));
        let browser = read_json(&out_dir.join("browser.json"));
        let project: StudioProject =
            serde_json::from_str(&std::fs::read_to_string(evidence.join("project.json")).unwrap())
                .expect("project.json must parse as StudioProject");
        assert_eq!((project.width, project.height, project.fps), (640, 360, 60));

        let root = scratch_dir("preview-tail-source-clamp-evidence");
        let assets = imported_assets(&root, &fixture_dir, &["tail-frame-60.mp4"]).await;
        let imported = asset_by_name(&assets, "tail-frame-60.mp4");
        let mut imported_project = project.clone();
        imported_project.assets = assets.clone();
        for track in &mut imported_project.tracks {
            for clip in &mut track.clips {
                if clip.asset_id.is_some() {
                    clip.asset_id = Some(imported.id.clone());
                }
            }
        }
        let (clip_source_start, clip_source_span, clip_duration, clip_speed) = {
            let clip = imported_project
                .tracks
                .iter()
                .flat_map(|track| track.clips.iter())
                .find(|clip| clip.id == "tail-clip")
                .expect("tail clip");
            (clip.source_start, clip.source_span, clip.duration, clip.speed)
        };
        assert_eq!((clip_source_start, clip_source_span, clip_duration, clip_speed), (0.0, 2.0, 2.0, 1.0));

        let name = format!("preview-tail-source-clamp-{phase}");
        let destination = out_dir.join(format!("{name}.mp4"));
        let _ = std::fs::remove_file(&destination);
        let req = StudioRenderRequest {
            project: imported_project,
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 60,
            cap_mb: None,
            bitrate_kbps: 4_000,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let mut log = Vec::new();
        let result = run_evidence_render(&root, &out_dir, &name, &req, &mut log).await;
        let graph_path = out_dir.join(format!("{name}.filter.txt"));
        let graph = std::fs::read_to_string(&graph_path).unwrap_or_default();

        // The exporter must keep the full source span for both picture and sound.
        let video_trim = "trim=start=0:duration=2.0000";
        let audio_trim = "atrim=start=0:duration=2.0000";
        assert!(
            graph.contains(video_trim) && graph.contains(audio_trim),
            "export graph lost the full 2 s trim:\n{graph}"
        );

        // The fixture is green through frame 117 and red on frames 118/119.
        // `rgb_frame_from_mp4` indexes output frames directly (60 fps output).
        let dominant = |frame: &[u8]| -> &'static str {
            let rgb = mean_rgb_in_region(frame, 640, 360, 0.35, 0.65, 0.35, 0.65);
            if rgb[0] > rgb[1] + 60.0 {
                "red"
            } else if rgb[1] > rgb[0] + 60.0 {
                "green"
            } else {
                "other"
            }
        };
        let frame_117 = dominant(&rgb_frame_from_mp4(&destination, 117, 640, 360));
        let frame_118 = dominant(&rgb_frame_from_mp4(&destination, 118, 640, 360));
        let frame_119 = dominant(&rgb_frame_from_mp4(&destination, 119, 640, 360));
        // Fixture audio is silent before source t = 1.98 s, then an 880 Hz tone
        // through 2.0 s. In the exported 2 s clip that is output 1.98..2.0 s.
        let samples = ffmpeg_decode_stereo_f32(&destination);
        let export_tail_peak = stereo_window_peak(&samples, 1.99, 0.008);
        let export_early_peak = stereo_window_peak(&samples, 1.5, 0.02);
        let export_audio_tail_audible = export_tail_peak > 0.15;
        let export_audio_early_silent = export_early_peak < 0.01;

        let browser_preview = &browser["preview"];
        let displayed_color = browser_preview["displayedColor"].as_str().unwrap_or("unknown");
        let displayed_rgb = browser_preview["videoRgb"].as_array();
        let displayed_green = displayed_rgb
            .map(|rgb| {
                rgb[1].as_f64().unwrap_or(0.0) > 180.0 && rgb[0].as_f64().unwrap_or(255.0) < 80.0
            })
            .unwrap_or(false);
        let displayed_red = displayed_rgb
            .map(|rgb| {
                rgb[0].as_f64().unwrap_or(0.0) > 180.0 && rgb[1].as_f64().unwrap_or(255.0) < 80.0
            })
            .unwrap_or(false);
        let video_current_time = browser_preview["videoCurrentTime"].as_f64().unwrap_or(f64::NAN);
        let audio_current_time = browser_preview["audioCurrentTime"].as_f64().unwrap_or(f64::NAN);
        let preview_errors = browser["errors"].as_array().map(|errors| errors.len()).unwrap_or(0);
        let model_tail_sample = model["samples"]
            .as_array()
            .and_then(|samples| {
                samples
                    .iter()
                    .find(|sample| (sample["timelineTime"].as_f64().unwrap_or(-1.0) - 119.0 / 60.0).abs() < 1e-6)
            })
            .expect("model.json must include the 119/60 s tail sample");
        let model_preview_target = model_tail_sample["previewTarget"]
            .as_f64()
            .unwrap_or(f64::NAN);
        let model_tail_clamp = model_tail_sample["previewClampsSource"]
            .as_f64()
            .unwrap_or(f64::NAN);
        let model_end_target = model["samples"]
            .as_array()
            .and_then(|samples| {
                samples
                    .iter()
                    .find(|sample| (sample["timelineTime"].as_f64().unwrap_or(-1.0) - 2.0).abs() < 1e-9)
            })
            .and_then(|sample| sample["previewTarget"].as_f64())
            .unwrap_or(f64::NAN);

        let export_keeps_tail = frame_117 == "green"
            && frame_118 == "red"
            && frame_119 == "red"
            && export_audio_tail_audible
            && export_audio_early_silent;

        let phase_behavior_reproduced = if phase == "pre-fix" {
            // Pre-fix: both preview layers stop at 1.96 s (frame 117, green)
            // while FFmpeg exports the red frames 118/119 and the 1.98 s tone.
            (model_tail_clamp - 0.0233333333).abs() < 1e-6
                && (model_preview_target - 1.96).abs() < 1e-6
                && (video_current_time - 1.96).abs() < 1e-4
                && (audio_current_time - 1.96).abs() < 1e-4
                && displayed_color == "green"
                && displayed_green
                && export_keeps_tail
        } else {
            // Post-fix: preview follows the full span, lands on frame 119 (red)
            // and audio reaches 1.9833 s; the model keeps only the 0.1 ms EOF guard.
            model_tail_clamp <= 0.000100001
                && (model_preview_target - 119.0 / 60.0).abs() < 1e-6
                && (video_current_time - model_preview_target).abs() <= 0.0001
                && video_current_time >= 119.0 / 60.0 - 1e-6
                && (audio_current_time - model_preview_target).abs() <= 0.0002
                && displayed_color == "red"
                && displayed_red
                && export_keeps_tail
                && (model_end_target - 1.9999).abs() < 1e-6
        };
        // Honest cross-phase measure: does the preview show the exported red
        // tail frame? Pre-fix this is false (green frame 117 vs red 118/119).
        let preview_agrees_with_export = export_keeps_tail
            && displayed_color == "red"
            && displayed_red
            && video_current_time >= 119.0 / 60.0 - 1e-4;
        let pass = preview_errors == 0 && phase_behavior_reproduced;

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "preview tail source clamp: preview must follow the exporter's full source_span instead of freezing 40 ms early",
            "fixture": fixture.to_string_lossy(),
            "canvas": [640, 360],
            "fps": 60,
            "clip": {
                "sourceStart": clip_source_start,
                "sourceSpan": clip_source_span,
                "duration": clip_duration,
                "speed": clip_speed,
            },
            "filterGraph": graph_path.to_string_lossy(),
            "output": {
                "path": destination.to_string_lossy(),
                "sizeBytes": result.size_bytes,
                "encoder": result.encoder,
                "videoWidth": result.width,
                "videoHeight": result.height,
                "fps": result.fps,
                "durationSec": result.duration_sec,
            },
            "export": {
                "videoTrim": video_trim,
                "audioTrim": audio_trim,
                "frame117": frame_117,
                "frame118": frame_118,
                "frame119": frame_119,
                "tailWindowPeak": export_tail_peak,
                "earlyWindowPeak": export_early_peak,
                "tailAudioAudible": export_audio_tail_audible,
                "earlyAudioSilent": export_audio_early_silent,
                "keepsTail": export_keeps_tail,
            },
            "preview": {
                "displayedColor": displayed_color,
                "videoRgb": displayed_rgb,
                "videoCurrentTime": video_current_time,
                "audioCurrentTime": audio_current_time,
                "modelPreviewTarget": model_preview_target,
                "modelTailClampAt119": model_tail_clamp,
                "modelEndTargetAt2s": model_end_target,
                "errors": preview_errors,
            },
            "comparison": {
                "timelineTimeSec": 119.0 / 60.0,
                "exportTailFrame": "red (frames 118, 119)",
                "previewDisplayedColor": displayed_color,
                "previewAgreesWithExport": preview_agrees_with_export,
                "phaseBehaviorReproduced": phase_behavior_reproduced,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "preview tail source-clamp evidence failed for phase {phase}: {}",
            serde_json::to_string_pretty(&summary).unwrap()
        );
    }

    /// The `local` export preset promises the live project settings. A 9:16
    /// 30 fps project must not silently render as 16:9 60 fps. The TS model
    /// writes its real `StudioRenderRequest`; this test deserializes that exact
    /// request, imports the fixture into the Studio media registry, and runs
    /// the production FFmpeg render path.
    #[tokio::test]
    #[ignore = "runs a real FFmpeg render and writes evidence"]
    async fn local_preset_project_settings_ffmpeg_evidence() {
        let evidence = evidence_dir().join("local-preset-project-settings");
        let phase = std::env::var("FULLMOON_LOCAL_PRESET_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_LOCAL_PRESET_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let out_dir = evidence.join(&phase);
        std::fs::create_dir_all(&out_dir).unwrap();
        let fixtures = evidence.join("fixtures");
        std::fs::create_dir_all(&fixtures).unwrap();
        let fixture = fixtures.join("vertical-1080x1920-30.mp4");
        if !fixture.is_file() {
            let status = std::process::Command::new("ffmpeg")
                .args([
                    "-y", "-hide_banner", "-loglevel", "error", "-threads", "2",
                    "-f", "lavfi", "-i", "testsrc2=s=1080x1920:r=30:d=2",
                    "-f", "lavfi", "-i", "sine=frequency=660:sample_rate=48000:duration=2",
                    "-c:v", "libx264", "-preset", "veryfast", "-crf", "28",
                    "-pix_fmt", "yuv420p", "-threads", "2", "-c:a", "aac",
                    "-b:a", "96k", "-shortest", "-movflags", "+faststart",
                ])
                .arg(&fixture)
                .status()
                .expect("failed to launch fixture ffmpeg");
            assert!(status.success(), "failed to generate vertical fixture");
        }

        let request_path = std::env::var("FULLMOON_LOCAL_PRESET_REQUEST")
            .map(PathBuf::from)
            .unwrap_or_else(|_| out_dir.join("request.json"));
        let raw = std::fs::read(&request_path).unwrap_or_else(|error| {
            panic!(
                "cannot read TS request {}: {error}; run make-request.mjs {phase} first",
                request_path.display()
            )
        });
        let mut req: StudioRenderRequest = serde_json::from_slice(&raw).unwrap_or_else(|error| {
            panic!("invalid TS StudioRenderRequest {}: {error}", request_path.display())
        });

        let root = evidence.join(format!("render-root-{phase}"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let assets = imported_assets(&root, &fixtures, &["vertical-1080x1920-30.mp4"]).await;
        let imported = asset_by_name(&assets, "vertical-1080x1920-30.mp4").clone();
        req.project.assets = assets;
        for track in &mut req.project.tracks {
            for clip in &mut track.clips {
                if clip.asset_id.is_some() {
                    clip.asset_id = Some(imported.id.clone());
                }
            }
        }
        let output_name = format!("local-preset-{phase}");
        let destination = out_dir.join(format!("{output_name}.mp4"));
        let _ = std::fs::remove_file(&destination);
        req.destination = Some(destination.to_string_lossy().into_owned());

        // presetToRenderRequest() rewrites the cloned project inside the
        // request, so the untouched live project geometry must come from the
        // model.json that make-request.mjs wrote next to the request.
        let model_json_path = out_dir.join("model.json");
        let model_json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(&model_json_path).unwrap_or_else(|error| {
                panic!(
                    "cannot read {}: {error}; run make-request.mjs {phase} first",
                    model_json_path.display()
                )
            }),
        )
        .expect("invalid model.json");
        let live = &model_json["liveProject"];
        let project_width = live["width"].as_u64().expect("liveProject.width") as u32;
        let project_height = live["height"].as_u64().expect("liveProject.height") as u32;
        let project_fps = live["fps"].as_u64().expect("liveProject.fps") as u32;
        let project_aspect = live["aspect"]
            .as_str()
            .expect("liveProject.aspect")
            .to_string();
        let request_width = req.width;
        let request_height = req.height;
        let request_fps = req.fps;

        let mut log = Vec::new();
        let result = run_evidence_render(&root, &out_dir, &output_name, &req, &mut log).await;
        let probe = ffprobe_info(&destination);
        std::fs::write(
            out_dir.join(format!("{output_name}.ffprobe.json")),
            serde_json::to_vec_pretty(&probe).unwrap(),
        )
        .unwrap();
        let video = ffprobe_video_stream(&probe);
        let output_width = video["width"].as_u64().unwrap_or(0);
        let output_height = video["height"].as_u64().unwrap_or(0);
        let output_r_frame_rate = video["r_frame_rate"].as_str().unwrap_or("");
        let output_avg_frame_rate = video["avg_frame_rate"].as_str().unwrap_or("");
        let output_dar = video["display_aspect_ratio"].as_str().unwrap_or("");
        let expected_fps = format!("{request_fps}/1");

        let request_matches_project = request_width == project_width
            && request_height == project_height
            && request_fps == project_fps
            && req.project.width == project_width
            && req.project.height == project_height
            && req.project.fps == project_fps
            && req.project.aspect == project_aspect;
        let output_matches_request = output_width == u64::from(request_width)
            && output_height == u64::from(request_height)
            && output_r_frame_rate == expected_fps
            && output_avg_frame_rate == expected_fps;
        let output_matches_project = output_width == u64::from(project_width)
            && output_height == u64::from(project_height)
            && output_r_frame_rate == format!("{project_fps}/1")
            && output_avg_frame_rate == format!("{project_fps}/1")
            && output_dar == if project_height > project_width { "9:16" } else { "16:9" };
        // Pre-fix intentionally reproduces the mismatch; post-fix proves the
        // TS request and the real FFmpeg output inherit the live project.
        let pass = if phase == "pre-fix" {
            !request_matches_project && output_matches_request && !output_matches_project
        } else {
            request_matches_project && output_matches_request && output_matches_project
        };

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "the local export preset must inherit the live project geometry instead of hard-coding 1920x1080@60 16:9",
            "requestJson": request_path.to_string_lossy(),
            "fixture": fixture.to_string_lossy(),
            "liveProject": {
                "width": project_width,
                "height": project_height,
                "fps": project_fps,
                "aspect": project_aspect,
            },
            "tsRequest": {
                "preset": req.preset,
                "width": request_width,
                "height": request_height,
                "fps": request_fps,
                "project": {
                    "width": req.project.width,
                    "height": req.project.height,
                    "fps": req.project.fps,
                    "aspect": req.project.aspect,
                },
            },
            "output": {
                "path": destination.to_string_lossy(),
                "width": output_width,
                "height": output_height,
                "rFrameRate": output_r_frame_rate,
                "avgFrameRate": output_avg_frame_rate,
                "displayAspectRatio": output_dar,
                "sizeBytes": result.size_bytes,
                "encoder": result.encoder,
                "durationSec": result.duration_sec,
            },
            "checks": {
                "requestMatchesLiveProject": request_matches_project,
                "outputMatchesRequest": output_matches_request,
                "outputMatchesLiveProject": output_matches_project,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "local preset evidence failed for phase {phase}: {}",
            serde_json::to_string_pretty(&summary).unwrap()
        );
    }

    /// A clip-library entry carries no stream metadata, so the TS project is
    /// created with `hasAudio: true`. The native exporter re-probes the file
    /// and never ducks for a silent recording, while the preview must wait for
    /// `studio_peaks` to answer `buckets: [], channels: 0` before it removes
    /// the phantom voice. This test runs that exact TS-built project through
    /// `probe_media()`, `peaks_for()` and a real FFmpeg render and compares
    /// the measured music-bed gain with the TS preview contract.
    #[tokio::test]
    #[ignore = "runs a real FFmpeg render and writes evidence"]
    async fn clip_source_silent_ducking_ffmpeg_evidence() {
        let evidence = evidence_dir().join("clip-source-silent-ducking");
        let phase = std::env::var("FULLMOON_SILENT_DUCK_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_SILENT_DUCK_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let out_dir = evidence.join(&phase);
        std::fs::create_dir_all(&out_dir).unwrap();
        let fixtures = evidence.join("fixtures");
        std::fs::create_dir_all(&fixtures).unwrap();
        let silent = fixtures.join("silent-clip.mp4");
        let bed = fixtures.join("tone-bed.wav");
        let make_fixture = |path: &Path, args: &[&str]| {
            let output = std::process::Command::new("ffmpeg")
                .args([
                    "-hide_banner", "-loglevel", "error", "-nostdin", "-y",
                    "-threads", "1", "-filter_threads", "1",
                ])
                .args(args)
                .arg(path)
                .output()
                .expect("fixture ffmpeg failed to start");
            assert!(
                output.status.success(),
                "fixture {} failed: {}",
                path.display(),
                String::from_utf8_lossy(&output.stderr)
            );
        };
        if !silent.is_file() {
            make_fixture(
                &silent,
                &[
                    "-f", "lavfi", "-i", "testsrc2=s=320x320:r=30:d=2",
                    "-c:v", "libx264", "-preset", "ultrafast",
                    "-pix_fmt", "yuv420p", "-an",
                ],
            );
        }
        if !bed.is_file() {
            make_fixture(
                &bed,
                &[
                    "-f", "lavfi",
                    "-i", "aevalsrc=exprs='0.3*sin(2*PI*440*t)|0.3*sin(2*PI*440*t)':s=48000:d=2",
                    "-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2",
                ],
            );
        }

        let request_path = std::env::var("FULLMOON_SILENT_DUCK_REQUEST")
            .map(PathBuf::from)
            .unwrap_or_else(|_| out_dir.join("request.json"));
        let raw = std::fs::read(&request_path).unwrap_or_else(|error| {
            panic!(
                "cannot read TS request {}: {error}; run make-evidence.mjs {phase} first",
                request_path.display()
            )
        });
        let mut req: StudioRenderRequest = serde_json::from_slice(&raw).unwrap_or_else(|error| {
            panic!("invalid TS StudioRenderRequest {}: {error}", request_path.display())
        });
        let model_path = out_dir.join("model.json");
        let model_json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(&model_path).unwrap_or_else(|error| {
                panic!(
                    "cannot read {}: {error}; run make-evidence.mjs {phase} first",
                    model_path.display()
                )
            }),
        )
        .expect("invalid model.json");
        let declared_source_has_audio = model_json["project"]["sourceAsset"]["hasAudio"]
            .as_bool()
            .expect("project.sourceAsset.hasAudio");
        let preview_raw_bed_gain = model_json["preview"]["rawBedGain"]
            .as_f64()
            .expect("preview.rawBedGain");
        let preview_reconciled_bed_gain = model_json["preview"]["reconciledBedGain"].as_f64();
        let reconciled_unducks = model_json["checks"]["reconciledUnducks"].as_bool();

        let root = evidence.join(format!("render-root-{phase}"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let assets = imported_assets(&root, &fixtures, &["silent-clip.mp4", "tone-bed.wav"]).await;
        let silent_asset = asset_by_name(&assets, "silent-clip.mp4").clone();
        let bed_asset = asset_by_name(&assets, "tone-bed.wav").clone();
        assert!(
            !silent_asset.has_audio,
            "ffprobe must report the silent clip as audio-less"
        );
        assert!(bed_asset.has_audio, "the tone bed must keep its audio stream");

        // Replace the hard-coded clip-project asset with the real registry
        // entry, then restore the clip-creation contract the TS model shipped:
        // a clip-library source looks audio-bearing until it is probed.
        let source_asset_id = model_json["project"]["sourceAsset"]["id"]
            .as_str()
            .expect("project.sourceAsset.id")
            .to_string();
        let mut declared_silent = silent_asset.clone();
        declared_silent.has_audio = declared_source_has_audio;
        let mut registry_assets = assets.clone();
        for asset in &mut registry_assets {
            if asset.id == silent_asset.id {
                asset.has_audio = declared_source_has_audio;
            }
        }
        req.project.assets = registry_assets;
        for track in &mut req.project.tracks {
            for clip in &mut track.clips {
                if clip.asset_id.as_deref() == Some(source_asset_id.as_str()) {
                    clip.asset_id = Some(silent_asset.id.clone());
                } else if clip.asset_id.as_deref() == Some("asset-tone-bed") {
                    clip.asset_id = Some(bed_asset.id.clone());
                }
            }
        }

        // The preview probe shape the TS side receives from `studio_peaks`.
        let settings = clips::load_settings().await;
        let probe = probe_media(&settings, &silent, StudioAssetKind::Video).await.unwrap();
        let peaks = peaks_for(&root, &declared_silent).await.unwrap();
        let probe_has_audio = probe.has_audio;
        let peaks_buckets_empty = peaks.buckets.is_empty();
        let peaks_channels = peaks.channels;
        let peaks_peak = peaks.peak.unwrap_or(-1.0);

        let output_name = format!("clip-source-silent-{phase}");
        let destination = out_dir.join(format!("{output_name}.mp4"));
        let _ = std::fs::remove_file(&destination);
        req.destination = Some(destination.to_string_lossy().into_owned());

        let mut log = Vec::new();
        let result = run_evidence_render(&root, &out_dir, &output_name, &req, &mut log).await;
        let graph = std::fs::read_to_string(out_dir.join(format!("{output_name}.filter.txt"))).unwrap();
        let samples = ffmpeg_decode_stereo_f32(&destination);
        let export_peak = stereo_window_peak(&samples, 0.5, 0.05);
        let probe_info = ffprobe_info(&destination);
        let video = ffprobe_video_stream(&probe_info);
        let video_duration = video["duration"]
            .as_str()
            .and_then(|raw| raw.parse::<f64>().ok())
            .unwrap_or(0.0);
        let silent_input_audio_refs = graph.matches("[0:a]").count();
        let bed_input_audio_refs = graph.matches("[1:a]").count();
        let duck_enables = graph
            .matches(&format!("if(gte(n,"))
            .count();

        // The tone bed peaks at 0.3. At unity through the shared limiter the
        // export lands near 0.3; a 0.28 duck would land near 0.084.
        let export_unducked = (export_peak - 0.3).abs() <= 0.02;
        let export_was_not_ducked = export_peak > 0.2;
        let silent_input_skipped = silent_input_audio_refs == 0 && bed_input_audio_refs == 1;
        let duck_graph_absent = duck_enables == 0;
        let probe_reports_silence = !probe_has_audio
            && peaks_buckets_empty
            && peaks_channels == 0
            && peaks_peak.abs() <= 1e-9;
        // Pre-fix the TS preview ducks (0.28) while FFmpeg never does (0.3).
        // Post-fix the probe-backed preview agrees with FFmpeg at unity.
        let preview_agrees_with_export = match preview_reconciled_bed_gain {
            Some(gain) => (gain - 1.0).abs() <= 1e-9 && preview_agrees_with_export_peak(export_peak),
            None => (preview_raw_bed_gain - 0.28).abs() <= 1e-9,
        };
        let pass = if phase == "pre-fix" {
            declared_source_has_audio
                && (preview_raw_bed_gain - 0.28).abs() <= 1e-9
                && reconciled_unducks.is_none()
                && probe_reports_silence
                && export_was_not_ducked
                && silent_input_skipped
                && duck_graph_absent
                && preview_agrees_with_export
        } else {
            declared_source_has_audio
                && reconciled_unducks == Some(true)
                && probe_reports_silence
                && export_unducked
                && silent_input_skipped
                && duck_graph_absent
                && preview_reconciled_bed_gain.is_some_and(|gain| (gain - 1.0).abs() <= 1e-9)
                && preview_agrees_with_export
        };

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "silent clip-library source must not duck the preview music bed when FFmpeg never ducks it",
            "fixture": {
                "silentClip": silent.to_string_lossy(),
                "bed": bed.to_string_lossy(),
            },
            "probe": {
                "hasAudio": probe_has_audio,
                "peaksBucketsEmpty": peaks_buckets_empty,
                "peaksChannels": peaks_channels,
                "peaksPeak": peaks_peak,
                "reportsSilence": probe_reports_silence,
            },
            "tsPreview": {
                "declaredSourceHasAudio": declared_source_has_audio,
                "rawBedGain": preview_raw_bed_gain,
                "reconciledBedGain": preview_reconciled_bed_gain,
            },
            "export": {
                "path": destination.to_string_lossy(),
                "sizeBytes": result.size_bytes,
                "encoder": result.encoder,
                "durationSec": result.duration_sec,
                "videoDurationSec": video_duration,
                "bedWindowPeak": export_peak,
                "bedWindowPeakDb": linear_to_db(export_peak),
                "expectedUnduckedPeak": 0.3,
                "expectedDuckedPeak": 0.084,
                "unduckedMatch": export_unducked,
                "silentInputAudioRefs": silent_input_audio_refs,
                "bedInputAudioRefs": bed_input_audio_refs,
                "duckEnableCount": duck_enables,
                "filterGraph": graph,
            },
            "checks": {
                "probeReportsSilence": probe_reports_silence,
                "exportNotDucked": export_was_not_ducked,
                "exportUnduckedMatch": export_unducked,
                "silentInputSkipped": silent_input_skipped,
                "duckGraphAbsent": duck_graph_absent,
                "previewAgreesWithExport": preview_agrees_with_export,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "clip source silent ducking evidence failed for phase {phase}: {}",
            serde_json::to_string_pretty(&summary).unwrap()
        );
    }

    /// Real FFmpeg evidence for changeClipSpeed() keyframe remapping: changing
    /// a 10s media clip from 1x to 2x halves its timeline duration to 5s, so
    /// keyframes authored on the source timeline must land at 0/2.5/5s. The
    /// pre-fix model left 0/5/10s in place, normalize_project() clamped 10s
    /// onto 5s, and dedupe kept the endpoint 0.3 over the interior peak 0.9:
    /// the exported animation flattened to a constant 0.3 instead of following
    /// 0.3 -> 0.9 -> 0.3. Renders the TS reference project and the TS
    /// speed-changed project through render_core() and compares the green
    /// square bounding box at corresponding source moments.
    #[tokio::test]
    #[ignore = "runs real FFmpeg renders of a keyframed clip before/after a speed change"]
    async fn speed_keyframe_remap_parity_evidence() {
        let phase =
            std::env::var("FULLMOON_SPEED_KF_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_SPEED_KF_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let evidence = evidence_dir().join("speed-keyframe-remap");
        let fixture_dir = evidence.join("fixtures");
        let fixture = fixture_dir.join("green-square-10s.mp4");
        assert!(fixture.is_file(), "missing fixture {}", fixture.display());
        let read_project = |path: &Path| -> StudioProject {
            let text = std::fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
            serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("could not parse {}: {error}", path.display()))
        };
        let reference = read_project(&evidence.join("reference.project.json"));
        let sped = read_project(&evidence.join(&phase).join("speed.project.json"));
        let out_dir = evidence.join(&phase);

        let root = scratch_dir("speed-kf-evidence");
        let assets = imported_assets(&root, &fixture_dir, &["green-square-10s.mp4"]).await;
        let imported_id = assets[0].id.clone();
        let prepare = |source: &StudioProject| -> StudioProject {
            let mut project = source.clone();
            project.assets = assets.clone();
            for track in &mut project.tracks {
                for clip in &mut track.clips {
                    if clip.asset_id.is_some() {
                        clip.asset_id = Some(imported_id.clone());
                    }
                }
            }
            project
        };
        let reference = prepare(&reference);
        let sped = prepare(&sped);

        let mut log = Vec::new();
        let reference_mp4 = out_dir.join("speed-kf-reference.mp4");
        let _ = std::fs::remove_file(&reference_mp4);
        let reference_req = StudioRenderRequest {
            project: reference.clone(),
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3_500,
            destination: Some(reference_mp4.to_string_lossy().into_owned()),
        };
        let reference_result = run_evidence_render(
            &root,
            &out_dir,
            "speed-kf-reference",
            &reference_req,
            &mut log,
        )
        .await;
        assert_eq!((reference_result.width, reference_result.height), (640, 360));

        let sped_name = format!("speed-kf-{phase}");
        let sped_mp4 = out_dir.join(format!("{sped_name}.mp4"));
        let _ = std::fs::remove_file(&sped_mp4);
        let sped_req = StudioRenderRequest {
            project: sped.clone(),
            preset: "youtube-1080p60".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 3_500,
            destination: Some(sped_mp4.to_string_lossy().into_owned()),
        };
        let sped_result = run_evidence_render(
            &root,
            &out_dir,
            &sped_name,
            &sped_req,
            &mut log,
        )
        .await;
        assert_eq!((sped_result.width, sped_result.height), (640, 360));

        // (source time, reference frame, 2x-speed frame) at 30 fps. Source
        // times 1/3/5/7/9s become 0.5/1.5/2.5/3.5/4.5s on the 2x timeline.
        let frames = [
            (1.0_f64, 30u32, 15u32),
            (3.0, 90, 45),
            (5.0, 150, 75),
            (7.0, 210, 105),
            (9.0, 270, 135),
        ];
        let mut rows = Vec::new();
        let mut max_width_delta = 0i64;
        let mut max_height_delta = 0i64;
        let mut min_reference_width = u32::MAX;
        let mut max_reference_width = 0u32;
        let mut min_speed_width = u32::MAX;
        let mut max_speed_width = 0u32;
        for (source_time, reference_frame_index, speed_frame_index) in frames {
            let reference_frame = rgb_frame_from_mp4(&reference_mp4, reference_frame_index, 640, 360);
            let speed_frame = rgb_frame_from_mp4(&sped_mp4, speed_frame_index, 640, 360);
            let reference_box = green_bbox(&reference_frame, 640, 360)
                .unwrap_or_else(|| panic!("reference frame {reference_frame_index} lost the green clip"));
            let speed_box = green_bbox(&speed_frame, 640, 360)
                .unwrap_or_else(|| panic!("speed frame {speed_frame_index} lost the green clip"));
            let width = |b: (u32, u32, u32, u32)| (b.2 - b.0 + 1) as i64;
            let height = |b: (u32, u32, u32, u32)| (b.3 - b.1 + 1) as i64;
            let width_delta = (width(speed_box) - width(reference_box)).abs();
            let height_delta = (height(speed_box) - height(reference_box)).abs();
            max_width_delta = max_width_delta.max(width_delta);
            max_height_delta = max_height_delta.max(height_delta);
            min_reference_width = min_reference_width.min(width(reference_box) as u32);
            max_reference_width = max_reference_width.max(width(reference_box) as u32);
            min_speed_width = min_speed_width.min(width(speed_box) as u32);
            max_speed_width = max_speed_width.max(width(speed_box) as u32);
            rows.push(serde_json::json!({
                "sourceTime": source_time,
                "referenceFrame": reference_frame_index,
                "speedFrame": speed_frame_index,
                "referenceBbox": [reference_box.0, reference_box.1, reference_box.2, reference_box.3],
                "referenceWidth": width(reference_box),
                "speedBbox": [speed_box.0, speed_box.1, speed_box.2, speed_box.3],
                "speedWidth": width(speed_box),
                "widthDelta": width_delta,
                "heightDelta": height_delta,
            }));
        }
        let reference_width_span =
            i64::from(max_reference_width) - i64::from(min_reference_width);
        let speed_span = i64::from(max_speed_width) - i64::from(min_speed_width);

        let reference_probe = ffprobe_info(&reference_mp4);
        let sped_probe = ffprobe_info(&sped_mp4);
        let reference_duration = ffprobe_video_stream(&reference_probe)["duration"]
            .as_str()
            .and_then(|raw| raw.parse::<f64>().ok())
            .unwrap_or(0.0);
        let sped_duration = ffprobe_video_stream(&sped_probe)["duration"]
            .as_str()
            .and_then(|raw| raw.parse::<f64>().ok())
            .unwrap_or(0.0);
        let durations_match = (reference_duration - 10.0).abs() <= 0.05
            && (sped_duration - 5.0).abs() <= 0.05;

        let pass = if phase == "pre-fix" {
            max_width_delta >= 40
                && speed_span <= 6
                && reference_width_span >= 35
                && durations_match
        } else {
            max_width_delta <= 6
                && max_height_delta <= 6
                && (speed_span - reference_width_span).abs() <= 8
                && durations_match
        };

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "changeClipSpeed() remaps keyframes onto the new source timeline instead of clamping future keys onto the shortened end and flattening the curve",
            "fixture": fixture.to_string_lossy(),
            "canvas": [640, 360],
            "fps": 30,
            "referenceProject": evidence.join("reference.project.json").to_string_lossy(),
            "speedProject": evidence.join(&phase).join("speed.project.json").to_string_lossy(),
            "outputs": {
                "reference": reference_mp4.to_string_lossy(),
                "speed": sped_mp4.to_string_lossy(),
                "referenceSizeBytes": reference_result.size_bytes,
                "speedSizeBytes": sped_result.size_bytes,
                "referenceDurationSec": reference_duration,
                "speedDurationSec": sped_duration,
            },
            "measurement": {
                "frames": rows,
                "maxWidthDeltaPx": max_width_delta,
                "maxHeightDeltaPx": max_height_delta,
                "referenceWidthSpanPx": reference_width_span,
                "speedWidthSpanPx": speed_span,
            },
            "tolerances": {
                "postFixMaxWidthDeltaPx": 6,
                "postFixMaxHeightDeltaPx": 6,
                "preFixExpectedMinWidthDeltaPx": 40,
                "durationToleranceSec": 0.05,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "speed keyframe parity failed for phase {phase}: maxWidthDelta={max_width_delta}px, maxHeightDelta={max_height_delta}px, referenceWidthSpan={reference_width_span}, speedWidthSpan={speed_span}, durations=({reference_duration:.3},{sped_duration:.3})\n{}",
            serde_json::to_string_pretty(&rows).unwrap()
        );
    }

    /// Compare real render-plan PCM and render_core AAC against sample values
    /// generated by model.ts/audioMixAt(), using synthetic calibration tones.
    #[tokio::test]
    #[ignore = "runs real FFmpeg renders and writes evidence"]
    async fn audio_short_fade_parity_evidence() {
        let phase =
            std::env::var("FULLMOON_SHORT_FADE_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(phase == "pre-fix" || phase == "post-fix");
        let evidence = evidence_dir().join("audio-short-fade");
        let out = evidence.join(&phase);
        let model: serde_json::Value = serde_json::from_slice(
            &std::fs::read(out.join("model.json")).expect("run make-evidence.mjs first"),
        )
        .unwrap();
        let root = scratch_dir("audio-short-fade-evidence");
        let assets = imported_assets(
            &root,
            &evidence.join("fixtures"),
            &["tone-8000.wav", "tone-48000.wav", "tone-96000.wav"],
        )
        .await;
        let mut rows = Vec::new();
        let mut log = Vec::new();
        for case in model["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let mut req: StudioRenderRequest = serde_json::from_slice(
                &std::fs::read(out.join(format!("{name}.request.json"))).unwrap(),
            )
            .unwrap();
            let filename = format!("tone-{}.wav", case["rate"].as_u64().unwrap());
            let asset = asset_by_name(&assets, &filename).clone();
            req.project.assets = vec![asset.clone()];
            for track in &mut req.project.tracks {
                for clip in &mut track.clips {
                    clip.asset_id = Some(asset.id.clone());
                }
            }
            normalize_project(&mut req.project);
            let total = case["duration"].as_f64().unwrap();
            let resolved = HashMap::from([(
                asset.id.clone(),
                ResolvedMedia {
                    path: evidence.join("fixtures").join(&filename),
                    kind: StudioAssetKind::Audio,
                    fps: 0.0,
                    duration_sec: 1.0,
                    video_duration_sec: 0.0,
                    has_audio: true,
                    peak: 0.2,
                },
            )]);
            let job = root.join(name);
            std::fs::create_dir_all(&job).unwrap();
            let plan = build_render_plan_with_audio(
                &req.project,
                &resolved,
                &job,
                640,
                360,
                30,
                total,
                true,
                1.0,
            )
            .unwrap();
            let filter = out.join(format!("{name}.pcm.filter.txt"));
            std::fs::write(&filter, &plan.script).unwrap();
            let pcm_path = out.join(format!("{name}.f32"));
            let result = std::process::Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-nostdin",
                    "-y",
                    "-threads",
                    "1",
                    "-filter_threads",
                    "1",
                    "-filter_complex_threads",
                    "1",
                ])
                .args(input_args(&plan.inputs, 30))
                .arg("-filter_complex_script")
                .arg(&filter)
                .args([
                    "-map",
                    "[aout]",
                    "-c:a",
                    "pcm_f32le",
                    "-f",
                    "f32le",
                    "-ar",
                    "48000",
                    "-ac",
                    "2",
                    "-t",
                    &format!("{total:.6}"),
                ])
                .arg(&pcm_path)
                .current_dir(&job)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let read_pcm = |path: &Path| -> Vec<f32> {
                std::fs::read(path)
                    .unwrap()
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                    .collect()
            };
            let pcm = read_pcm(&pcm_path);
            let expected = read_pcm(&out.join(format!("{name}.expected.f32")));
            assert_eq!(pcm.len(), expected.len());
            let rendered = run_evidence_render(&root, &out, name, &req, &mut log).await;
            let aac = ffmpeg_decode_stereo_f32(&out.join(format!("{name}.mp4")));
            assert!(aac.len() >= expected.len());
            let mut windows = Vec::new();
            let mut max_pcm_rmse = 0.0_f64;
            let mut max_aac_rmse = 0.0_f64;
            for bounds in case["windows"].as_array().unwrap() {
                let start = (bounds[0].as_f64().unwrap() * 48_000.0).round() as usize;
                let end = (bounds[1].as_f64().unwrap() * 48_000.0).round() as usize;
                let rmse = |actual: &[f32]| -> f64 {
                    ((start * 2..end * 2)
                        .map(|i| (actual[i] as f64 - expected[i] as f64).powi(2))
                        .sum::<f64>()
                        / ((end - start) * 2) as f64)
                        .sqrt()
                };
                let pcm_rmse = rmse(&pcm);
                max_pcm_rmse = max_pcm_rmse.max(pcm_rmse);
                let aac_rmse = rmse(&aac);
                max_aac_rmse = max_aac_rmse.max(aac_rmse);
                windows.push(serde_json::json!({
                    "startSample": start, "endSampleExclusive": end,
                    "pcmRmse": pcm_rmse, "aacRmse": aac_rmse,
                    "expectedFirst": expected[start*2], "pcmFirst": pcm[start*2],
                }));
            }
            // 8 kHz resampling contributes a small boundary interpolation error.
            let pass = if phase == "pre-fix" && name != "control-50ms" {
                max_pcm_rmse > 0.05
            } else {
                max_pcm_rmse < 0.006 && max_aac_rmse < 0.025
            };
            rows.push(serde_json::json!({
                "case": name, "sourceRate": case["rate"], "windows": windows,
                "maxPcmRmse": max_pcm_rmse, "maxAacRmse": max_aac_rmse,
                "audioTrim": rendered.audio_trim,
                "outputSize": rendered.size_bytes, "pass": pass,
            }));
        }
        let pass = rows.iter().all(|row| row["pass"] == true);
        let summary = serde_json::json!({
            "phase": phase, "rows": rows, "renderLog": log, "pass": pass,
            "oracle": "model.ts audioMixAt() sample-by-sample synthetic 1 kHz calibration signal",
            "postFixMaxPcmRmse": 0.006, "postFixMaxAacRmse": 0.025,
            "preFixMinShortFadeRmse": 0.05,
        });
        std::fs::write(
            out.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert!(pass, "{}", serde_json::to_string_pretty(&summary).unwrap());
    }

    /// Real FFmpeg evidence that audio ducking switches on the exact 48 kHz
    /// sample grid the preview's `audioMixAt()` uses. The pre-fix graph applied
    /// `volume=0.28:enable='gte(t,...)*lt(t,...)'`; FFmpeg evaluates that
    /// timeline gate once per audio filter frame (1024-4096 samples here), so
    /// the export stepped late by a whole frame. Post-fix `aeval` compares the
    /// global sample index `n` against integer 48 kHz window bounds, putting
    /// the 0.28 step on the exact sample where the preview switches.
    #[tokio::test]
    #[ignore = "runs real FFmpeg renders and writes evidence"]
    async fn audio_ducking_boundary_parity_evidence() {
        let evidence = evidence_dir().join("audio-ducking-boundary");
        let phase =
            std::env::var("FULLMOON_AUDIO_DUCK_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(
            phase == "pre-fix" || phase == "post-fix",
            "FULLMOON_AUDIO_DUCK_PHASE must be pre-fix or post-fix, got {phase}"
        );
        let out_dir = evidence.join(&phase);
        let fixtures = evidence.join("fixtures");
        let bed_fixture = fixtures.join("bed-440.wav");
        let voice_fixture = fixtures.join("voice-2200.wav");
        assert!(bed_fixture.is_file(), "missing fixture {}", bed_fixture.display());
        assert!(voice_fixture.is_file(), "missing fixture {}", voice_fixture.display());
        let model_json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(out_dir.join("model.json")).unwrap_or_else(|error| {
                panic!(
                    "cannot read {}: {error}; run make-evidence.mjs {phase} first",
                    out_dir.join("model.json").display()
                )
            }),
        )
        .expect("invalid model.json");
        let request_value: serde_json::Value = serde_json::from_slice(
            &std::fs::read(out_dir.join("request.json")).unwrap_or_else(|error| {
                panic!("cannot read request.json: {error}; run make-evidence.mjs {phase} first")
            }),
        )
        .expect("invalid request.json");
        let mut req: StudioRenderRequest =
            serde_json::from_value(request_value).expect("invalid StudioRenderRequest");
        let preview_checks = &model_json["preview"]["checks"];
        let preview_exact = preview_checks["unduckedBeforeStart"].as_bool() == Some(true)
            && preview_checks["duckedAtStart"].as_bool() == Some(true)
            && preview_checks["duckedBeforeEnd"].as_bool() == Some(true)
            && preview_checks["unduckedAtEnd"].as_bool() == Some(true);
        let expected_start = model_json["timeline"]["expectedDuckStartSample"]
            .as_u64()
            .expect("timeline.expectedDuckStartSample") as usize;
        let expected_end_exclusive = model_json["timeline"]["expectedDuckEndExclusiveSample"]
            .as_u64()
            .expect("timeline.expectedDuckEndExclusiveSample") as usize;
        let expected_last = expected_end_exclusive - 1;

        let root = scratch_dir("audio-duck-boundary-evidence");
        let assets = imported_assets(&root, &fixtures, &["bed-440.wav", "voice-2200.wav"]).await;
        let bed_asset = asset_by_name(&assets, "bed-440.wav").clone();
        let voice_asset = asset_by_name(&assets, "voice-2200.wav").clone();
        assert!(bed_asset.has_audio && voice_asset.has_audio);
        req.project.assets = assets.clone();
        for track in &mut req.project.tracks {
            for clip in &mut track.clips {
                match clip.id.as_str() {
                    "bed" => clip.asset_id = Some(bed_asset.id.clone()),
                    "voice" => clip.asset_id = Some(voice_asset.id.clone()),
                    _ => {}
                }
            }
        }

        // The reference is the same project with the bed's ducking flag off.
        // Subtracting it from the ducked render isolates the 0.28 step; the
        // identical voice clip cancels in both the time and frequency domain.
        let mut reference_req = req.clone();
        for track in &mut reference_req.project.tracks {
            for clip in &mut track.clips {
                if clip.id == "bed" {
                    clip.ducking = false;
                }
            }
        }
        let duck_name = format!("audio-duck-{phase}");
        let reference_name = format!("audio-duck-{phase}-reference");
        req.destination = Some(out_dir.join(format!("{duck_name}.mp4")).to_string_lossy().into_owned());
        reference_req.destination =
            Some(out_dir.join(format!("{reference_name}.mp4")).to_string_lossy().into_owned());

        let mut log = Vec::new();
        let duck_result =
            run_evidence_render(&root, &out_dir, &duck_name, &req, &mut log).await;
        let reference_result =
            run_evidence_render(&root, &out_dir, &reference_name, &reference_req, &mut log).await;
        assert_eq!((duck_result.width, duck_result.height), (640, 360));

        let duck_samples = ffmpeg_decode_stereo_f32(&out_dir.join(format!("{duck_name}.mp4")));
        let reference_samples =
            ffmpeg_decode_stereo_f32(&out_dir.join(format!("{reference_name}.mp4")));
        let frames = (duck_samples.len() / 2).min(reference_samples.len() / 2);
        assert!(
            frames >= expected_end_exclusive + 48_000,
            "expected at least 4s of 48 kHz stereo PCM, got {frames} frames"
        );

        let diff_peak = |frame: usize| -> f64 {
            let left = (duck_samples[frame * 2] as f64 - reference_samples[frame * 2] as f64).abs();
            let right = (duck_samples[frame * 2 + 1] as f64
                - reference_samples[frame * 2 + 1] as f64)
                .abs();
            left.max(right)
        };
        let first_ducked = (0..frames).find(|&frame| diff_peak(frame) > 0.05);
        let last_ducked = (0..frames).rev().find(|&frame| diff_peak(frame) > 0.05);

        // Least-squares attenuation of the 440 Hz bed in a window: 0 while
        // unducked, 0.72 while the 0.28 ducking gain is active. The fixture
        // bed is `0.25*cos(2*pi*440*t)`; the 2200 Hz voice is identical in both
        // renders and drops out of the difference.
        let attenuation = |start: f64, end: f64| -> f64 {
            let first = (start * 48_000.0).round() as usize;
            let last = (end * 48_000.0).round() as usize;
            let mut num = 0.0_f64;
            let mut den = 0.0_f64;
            for frame in first.min(frames)..last.min(frames) {
                let t = frame as f64 / 48_000.0;
                let bed = 0.25 * (std::f64::consts::TAU * 440.0 * t).cos();
                let delta = reference_samples[frame * 2] as f64 - duck_samples[frame * 2] as f64;
                num += delta * bed;
                den += bed * bed;
            }
            if den > 1e-9 { num / den } else { 0.0 }
        };

        let filter_graph = std::fs::read_to_string(out_dir.join(format!("{duck_name}.filter.txt")))
            .expect("duck filter graph");
        let has_sample_aeval =
            filter_graph.contains("if(gte(n,48000)*lt(n,96000),0.2800,1)");
        let has_frame_enable = filter_graph.contains("volume=0.2800:enable='");
        let onset_error = first_ducked.map(|frame| frame as i64 - expected_start as i64);
        let end_error = last_ducked.map(|frame| frame as i64 - expected_last as i64);
        let attenuation_before = attenuation(0.95, 1.0);
        let attenuation_after = attenuation(1.0, 1.05);
        let attenuation_mid = attenuation(1.5, 1.6);
        let attenuation_before_end = attenuation(1.95, 2.0);
        let attenuation_after_end = attenuation(2.0, 2.05);
        let expected_attenuation = 1.0 - AUDIO_DUCKING_GAIN;

        let pass = if phase == "pre-fix" {
            // The frame-quantized `enable` gate leaves the first 24 ms of the
            // voice unducked (1.0..1.05s attenuation is only partial) and keeps
            // the bed ducked 48 ms past the voice end (2.0..2.05s is still
            // mostly attenuated). Both boundary errors are many samples wide.
            preview_exact
                && has_frame_enable
                && !has_sample_aeval
                && onset_error.is_some_and(|delta| delta > 64)
                && end_error.is_some_and(|delta| delta > 64)
                && attenuation_before.abs() < 0.05
                && (0.2..0.6).contains(&attenuation_after)
                && (attenuation_mid - expected_attenuation).abs() < 0.05
                && attenuation_after_end > 0.2
        } else {
            preview_exact
                && has_sample_aeval
                && !has_frame_enable
                && onset_error == Some(0)
                && end_error == Some(0)
                && attenuation_before.abs() < 0.05
                && (attenuation_after - expected_attenuation).abs() < 0.05
                && (attenuation_mid - expected_attenuation).abs() < 0.05
                && (attenuation_before_end - expected_attenuation).abs() < 0.05
                && attenuation_after_end.abs() < 0.05
        };

        let summary = serde_json::json!({
            "at": now_iso(),
            "phase": phase,
            "purpose": "audio ducking must start at the first 48 kHz sample of the voice and stop at the first sample after it, matching preview audioMixAt()",
            "fixture": {
                "bed": bed_fixture.to_string_lossy(),
                "voice": voice_fixture.to_string_lossy(),
                "bedAmplitude": 0.25,
                "bedFrequencyHz": 440,
                "voiceAmplitude": 0.02,
                "voiceFrequencyHz": 2200,
            },
            "timeline": {
                "bed": {"start": 0.0, "duration": 4.0, "ducking": true},
                "voice": {"start": 1.0, "duration": 1.0, "ducking": false},
                "sampleRate": 48000,
            },
            "tsPreview": {
                "checks": preview_checks,
                "previewExactBoundaries": preview_exact,
                "expectedFirstDuckedSample": expected_start,
                "expectedLastDuckedSample": expected_last,
            },
            "export": {
                "duck": out_dir.join(format!("{duck_name}.mp4")).to_string_lossy(),
                "reference": out_dir.join(format!("{reference_name}.mp4")).to_string_lossy(),
                "duckSizeBytes": duck_result.size_bytes,
                "referenceSizeBytes": reference_result.size_bytes,
                "decodedFrames": frames,
                "firstDuckedSample": first_ducked,
                "firstDuckedSec": first_ducked.map(|frame| frame as f64 / 48_000.0),
                "lastDuckedSample": last_ducked,
                "lastDuckedSec": last_ducked.map(|frame| frame as f64 / 48_000.0),
                "onsetErrorSamples": onset_error,
                "onsetErrorMs": onset_error.map(|samples| samples as f64 / 48.0),
                "endErrorSamples": end_error,
                "endErrorMs": end_error.map(|samples| samples as f64 / 48.0),
                "attenuationBeforeBoundary": attenuation_before,
                "attenuationAfterBoundary": attenuation_after,
                "attenuationMid": attenuation_mid,
                "attenuationBeforeEnd": attenuation_before_end,
                "attenuationAfterEnd": attenuation_after_end,
                "expectedAttenuation": expected_attenuation,
                "duckGainDb": 20.0 * (1.0 - attenuation_mid).max(1e-9).log10(),
                "hasSampleIndexedAeval": has_sample_aeval,
                "hasFrameQuantizedEnable": has_frame_enable,
                "filterGraph": filter_graph,
            },
            "checks": {
                "previewExactBoundaries": preview_exact,
                "onsetErrorSamples": onset_error,
                "endErrorSamples": end_error,
                "hasSampleIndexedAeval": has_sample_aeval,
                "hasFrameQuantizedEnable": has_frame_enable,
            },
            "renderLog": log,
            "pass": pass,
        });
        std::fs::write(
            out_dir.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            pass,
            "audio ducking boundary evidence failed for phase {phase}: onset={onset_error:?} end={end_error:?} att=({attenuation_before:.3},{attenuation_after:.3},{attenuation_mid:.3}) aeval={has_sample_aeval} enable={has_frame_enable} preview={preview_exact}\n{}",
            serde_json::to_string_pretty(&summary).unwrap()
        );
    }

    fn preview_agrees_with_export_peak(export_peak: f64) -> bool {
        // The preview plays the 0.3 tone bed at gain 1.0 (modulo the shared
        // limiter, which does not engage below the 0.88 knee).
        (export_peak - 0.3).abs() <= 0.02
    }

    /// Replay the actual command file at a frame PTS, including its initial gain.
    fn scheduled_visual_fade_at(suffix: &str, job: &Path, time: f64) -> f64 {
        let mut gain: f64 = suffix.rsplit("=aa=").next().unwrap().parse().unwrap();
        let name = suffix
            .split("sendcmd=f=")
            .nth(1)
            .unwrap()
            .split(',')
            .next()
            .unwrap();
        for line in std::fs::read_to_string(job.join(name)).unwrap().lines() {
            let parts: Vec<&str> = line.trim_end_matches(';').split_whitespace().collect();
            if parts[0].parse::<f64>().unwrap() <= time {
                gain = parts[3].parse().unwrap();
            }
        }
        gain
    }

    #[test]
    fn positive_visual_fades_have_no_two_millisecond_dead_zone() {
        let job = scratch_dir("positive-visual-fades");
        let mut graph = RenderGraph::new(&job, 640, 360, 30, 1.0, false, 1.0);
        for duration in [1e-9_f64, 0.00001, 0.001, 0.002, 0.05, 0.75] {
            let mut clip = video_clip("faded", None, 0.2, 1.0);
            clip.fade_in = duration;
            clip.fade_out = duration;
            let suffix = graph.fade_suffix(&clip, &[]).unwrap();
            assert!(suffix.contains("sendcmd=f=fade"));
            for frame in 6..=36 {
                let time = frame as f64 / 30.0;
                let local = time - clip.start;
                let expected = (local / duration).clamp(0.0, 1.0)
                    * ((clip.duration - local) / duration).clamp(0.0, 1.0);
                let actual = scheduled_visual_fade_at(&suffix, &job, time);
                assert!(
                    (actual - expected).abs() < 0.000002,
                    "duration={duration}, frame={frame}: {actual} != {expected}"
                );
            }
        }
        let mut outgoing = video_clip("a", None, 0.2, 0.301);
        outgoing.crossfade = 0.001;
        let incoming = video_clip("b", None, 0.5, 0.3);
        let siblings = vec![outgoing.clone(), incoming.clone()];
        let out = graph.fade_suffix(&outgoing, &siblings).unwrap();
        let inc = graph.fade_suffix(&incoming, &siblings).unwrap();
        assert!((scheduled_visual_fade_at(&out, &job, 0.5) - 1.0).abs() < 1e-6);
        assert_eq!(scheduled_visual_fade_at(&inc, &job, 0.5), 0.0);
        assert_eq!(scheduled_visual_fade_at(&inc, &job, 16.0 / 30.0), 1.0);
        assert!(
            graph.fade_suffix(&incoming, &[]).unwrap().is_empty(),
            "zero fades stay hard edges"
        );
        std::fs::remove_dir_all(job).unwrap();
    }

    /// Compare real render_core() frames with the TS transformAt() oracle.
    /// In pre-fix mode success means the missing <=2ms fades were reproduced.
    #[tokio::test]
    #[ignore = "runs real FFmpeg renders and writes evidence"]
    async fn video_short_fade_parity_evidence() {
        let phase =
            std::env::var("FULLMOON_VIDEO_SHORT_FADE_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(phase == "pre-fix" || phase == "post-fix");
        let evidence = evidence_dir().join("video-short-fade");
        let out = evidence.join(&phase);
        let model: serde_json::Value = serde_json::from_slice(
            &std::fs::read(out.join("model.json")).expect("run make-evidence.mjs first"),
        )
        .unwrap();
        let root = scratch_dir("video-short-fade-evidence");
        let assets = imported_assets(
            &root,
            &evidence.join("fixtures"),
            &["green.mp4", "red.mp4", "canvas.mp4"],
        )
        .await;
        let mut rows = Vec::new();
        let mut log = Vec::new();
        for case in model["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let mut req: StudioRenderRequest = serde_json::from_slice(
                &std::fs::read(out.join(format!("{name}.request.json"))).unwrap(),
            )
            .unwrap();
            let id_map: HashMap<String, String> = req
                .project
                .assets
                .iter()
                .map(|a| (a.id.clone(), asset_by_name(&assets, &a.name).id.clone()))
                .collect();
            for track in &mut req.project.tracks {
                for clip in &mut track.clips {
                    clip.asset_id = clip.asset_id.as_ref().map(|id| id_map[id].clone());
                }
            }
            req.project.assets = assets.clone();
            let rendered = run_evidence_render(&root, &out, name, &req, &mut log).await;
            let mut samples = Vec::new();
            let mut max_delta = 0.0_f64;
            for sample in case["samples"].as_array().unwrap() {
                let frame = sample["frame"].as_u64().unwrap() as u32;
                let rgb = rgb_frame_from_mp4(&out.join(format!("{name}.mp4")), frame, 640, 360);
                let actual = mean_rgb_in_region(&rgb, 640, 360, 0.4, 0.6, 0.4, 0.6);
                let expected: [f64; 3] =
                    std::array::from_fn(|i| sample["expectedRgb"][i].as_f64().unwrap());
                let delta = (0..3)
                    .map(|i| (actual[i] - expected[i]).abs())
                    .fold(0.0_f64, f64::max);
                max_delta = max_delta.max(delta);
                samples.push(serde_json::json!({"frame": frame, "time": sample["time"],
                    "layers": sample["layers"], "expectedRgb": expected, "actualRgb": actual, "maxChannelDelta": delta}));
            }
            let control = name.starts_with("control-");
            let pass = if phase == "pre-fix" && !control {
                max_delta > 80.0
            } else {
                max_delta <= 5.0
            };
            rows.push(serde_json::json!({"case": name, "samples": samples,
                "maxChannelDelta": max_delta, "outputSize": rendered.size_bytes, "pass": pass}));
        }
        let pass = rows.iter().all(|row| row["pass"] == true);
        let summary = serde_json::json!({"phase": phase, "rows": rows, "renderLog": log,
            "oracle": "TS visualClipsAt() + transformAt() opacity, RGB alpha-over #070B1A", "maxAllowedChannelDelta": 5, "pass": pass});
        std::fs::write(
            out.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert!(pass, "{}", serde_json::to_string_pretty(&summary).unwrap());
    }

    #[test]
    fn visual_fades_sample_continuous_alpha_on_the_output_frame_grid() {
        let job = scratch_dir("visual-fade-frame-grid");
        for fps in [30, 60] {
            for start in [0.2, 0.21] {
                let mut project = base_project("fade-frame-grid", 640, 360, fps);
                let mut clip = text_clip("fade", start, 0.4);
                clip.fade_in = 0.05;
                clip.fade_out = 0.05;
                project.tracks.push(StudioTrack {
                    id: "text".into(),
                    kind: StudioTrackKind::Text,
                    clips: vec![clip],
                    ..StudioTrack::default()
                });
                let plan =
                    build_render_plan(&project, &HashMap::new(), &job, 640, 360, fps, 1.0).unwrap();
                assert!(
                    plan.script.contains("sendcmd=f=fade"),
                    "visual ramps must not round to frame counts: {}",
                    plan.script
                );
                let suffix = plan.script.split("sendcmd=f=fade").nth(1).unwrap();
                let name = format!("fade{}", suffix.split(',').next().unwrap());
                let commands = std::fs::read_to_string(job.join(name)).unwrap();
                let mut events: Vec<(f64, f64)> = commands
                    .lines()
                    .map(|line| {
                        let parts: Vec<&str> =
                            line.trim_end_matches(';').split_whitespace().collect();
                        (parts[0].parse().unwrap(), parts[3].parse().unwrap())
                    })
                    .collect();
                events.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                for frame in
                    (start * fps as f64).ceil() as u32..((start + 0.4) * fps as f64).ceil() as u32
                {
                    let time = frame as f64 / fps as f64;
                    let local = time - start;
                    let expected =
                        (local / 0.05).clamp(0.0, 1.0) * ((0.4 - local) / 0.05).clamp(0.0, 1.0);
                    let actual = events
                        .iter()
                        .filter(|(at, _)| *at <= time)
                        .last()
                        .map(|(_, v)| *v)
                        .unwrap_or(0.0);
                    assert!(
                        (actual - expected).abs() < 0.000002,
                        "fps={fps}, start={start}, frame={frame}: {actual} != {expected}"
                    );
                }
                assert!(
                    events.len() < 20,
                    "only fading ranges need commands, not the whole clip"
                );
            }
        }
        std::fs::remove_dir_all(job).unwrap();
    }

    #[test]
    fn visual_fade_commands_stay_bounded_and_report_write_errors() {
        let job = scratch_dir("visual-fade-command-bounds");
        let mut graph = RenderGraph::new(&job, 640, 360, 60, 36_000.0, false, 1.0);
        let mut clip = video_clip("ten-hours", None, 1000.01, 36_000.0);
        clip.fade_in = 5.0;
        clip.fade_out = 5.0;
        let suffix = graph.fade_suffix(&clip, &[]).unwrap();
        let name = suffix
            .split("sendcmd=f=")
            .nth(1)
            .unwrap()
            .split(',')
            .next()
            .unwrap();
        let commands = std::fs::read_to_string(job.join(name)).unwrap();
        assert!(
            commands.lines().count() <= 604,
            "must not sample the full ten-hour clip"
        );
        assert!((scheduled_visual_fade_at(&suffix, &job, 2000.0) - 1.0).abs() < 1e-6);
        let missing = job.join("missing");
        let mut graph = RenderGraph::new(&missing, 640, 360, 60, 1.0, false, 1.0);
        let err = graph.fade_suffix(&clip, &[]).unwrap_err();
        assert!(err
            .to_string()
            .contains("could not write visual fade curve"));
        std::fs::remove_dir_all(job).unwrap();
    }

    /// Actual TS render requests and continuous-alpha oracle, real render_core()
    /// MP4s. Pre-fix success means a fractional-frame fade mismatch is reproduced.
    #[tokio::test]
    #[ignore = "runs real FFmpeg renders and writes evidence"]
    async fn visual_fade_frame_grid_parity_evidence() {
        let phase =
            std::env::var("FULLMOON_VISUAL_FADE_GRID_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(phase == "pre-fix" || phase == "post-fix");
        let evidence = evidence_dir().join("visual-fade-frame-grid");
        let out = evidence.join(&phase);
        let model: serde_json::Value =
            serde_json::from_slice(&std::fs::read(out.join("model.json")).unwrap()).unwrap();
        let root = scratch_dir("visual-fade-grid-evidence");
        let assets = imported_assets(
            &root,
            &evidence.join("fixtures"),
            &["green.mp4", "red.mp4", "green.png"],
        )
        .await;
        let mut rows = Vec::new();
        let mut log = Vec::new();
        for case in model["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let mut req: StudioRenderRequest = serde_json::from_slice(
                &std::fs::read(out.join(format!("{name}.request.json"))).unwrap(),
            )
            .unwrap();
            let id_map: HashMap<String, String> = req
                .project
                .assets
                .iter()
                .map(|a| (a.id.clone(), asset_by_name(&assets, &a.name).id.clone()))
                .collect();
            for track in &mut req.project.tracks {
                for clip in &mut track.clips {
                    clip.asset_id = clip.asset_id.as_ref().map(|id| id_map[id].clone());
                }
            }
            req.project.assets = assets.clone();
            let rendered = run_evidence_render(&root, &out, name, &req, &mut log).await;
            let command_out = out.join(format!("{name}.commands"));
            std::fs::create_dir_all(&command_out).unwrap();
            for entry in
                std::fs::read_dir(Path::new(&rendered.filter_graph_path).parent().unwrap()).unwrap()
            {
                let path = entry.unwrap().path();
                if path.extension().is_some_and(|e| e == "cmd") {
                    std::fs::copy(&path, command_out.join(path.file_name().unwrap())).unwrap();
                }
            }
            let decoded = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-threads", "1", "-filter_threads", "1", "-i"])
                .arg(out.join(format!("{name}.mp4")))
                .args(["-map", "0:v", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
                .output()
                .unwrap();
            assert!(
                decoded.status.success(),
                "{}",
                String::from_utf8_lossy(&decoded.stderr)
            );
            let frame_bytes = 640 * 360 * 3;
            assert_eq!(decoded.stdout.len() % frame_bytes, 0);
            let mut samples = Vec::new();
            let mut max_delta = 0.0_f64;
            for sample in case["samples"].as_array().unwrap() {
                let frame = sample["frame"].as_u64().unwrap() as usize;
                assert!(
                    (frame + 1) * frame_bytes <= decoded.stdout.len(),
                    "missing frame {frame}: {name}"
                );
                let rgb = mean_rgb_in_region(
                    &decoded.stdout[frame * frame_bytes..(frame + 1) * frame_bytes],
                    640,
                    360,
                    0.48,
                    0.52,
                    0.48,
                    0.52,
                );
                let expected: [f64; 3] =
                    std::array::from_fn(|i| sample["expectedRgb"][i].as_f64().unwrap());
                let delta = (0..3)
                    .map(|i| (rgb[i] - expected[i]).abs())
                    .fold(0.0_f64, f64::max);
                max_delta = max_delta.max(delta);
                samples.push(serde_json::json!({"frame":frame,"time":sample["time"],"layers":sample["layers"],"expectedRgb":expected,"actualRgb":rgb,"maxChannelDelta":delta}));
            }
            let control = case["control"].as_bool().unwrap();
            let pass = if phase == "pre-fix" && !control {
                max_delta > 10.0
            } else {
                max_delta <= 5.0
            };
            rows.push(serde_json::json!({"case":name,"fps":case["fps"],"control":control,"samples":samples,
                "maxChannelDelta":max_delta,"decodedFrames":decoded.stdout.len()/frame_bytes,"outputSize":rendered.size_bytes,"pass":pass}));
        }
        let pass = rows.iter().all(|r| r["pass"] == true);
        let summary = serde_json::json!({"phase":phase,"rows":rows,"renderLog":log,"pass":pass,
            "oracle":"actual TS visualClipsAt()+transformAt()/transitionAlpha() at frame/fps, RGB-over #070B1A","maxAllowedChannelDelta":5});
        std::fs::write(
            out.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert!(pass, "{}", serde_json::to_string_pretty(&summary).unwrap());
    }

    #[test]
    fn source_eof_padding_precedes_fps_and_covers_the_clip() {
        let job = scratch_dir("source-eof-order");
        for fps in [24, 30, 60] {
            for source_fps in [5.0, 30.0, 60.0] {
                for speed in [0.25, 1.0, 2.0, 4.0] {
                    let mut clip = video_clip("held", Some("vid"), 0.2, 0.05 / speed + 0.4);
                    clip.source_span = 0.05;
                    clip.speed = speed;
                    clip.freeze = 0.4;
                    let mut project = base_project("eof", 640, 360, fps);
                    project.tracks.push(StudioTrack {
                        id: "video".into(),
                        kind: StudioTrackKind::Video,
                        clips: vec![clip.clone()],
                        ..StudioTrack::default()
                    });
                    let resolved = HashMap::from([(
                        "vid".into(),
                        ResolvedMedia {
                            path: PathBuf::from("/tmp/eof.mp4"),
                            kind: StudioAssetKind::Video,
                            fps: source_fps,
                            duration_sec: 2.0,
                            video_duration_sec: 2.0,
                            has_audio: false,
                            peak: 0.0,
                        },
                    )]);
                    let plan =
                        build_render_plan(&project, &resolved, &job, 640, 360, fps, 1.0).unwrap();
                    let source = plan
                        .script
                        .split(';')
                        .find(|s| s.contains("[0:v]"))
                        .unwrap();
                    let pad = source
                        .find("tpad=stop_mode=clone:")
                        .expect("EOF must retain a frame");
                    let resample = source.find(&format!("fps={fps}")).unwrap();
                    let retime = source.find("setpts=(PTS-STARTPTS)").unwrap();
                    assert!(pad < retime && retime < resample,
                        "retain frame-rate metadata and a decoded picture before retiming/fps: {source}");
                    assert!(
                        source.contains(&format!("stop_duration={:.4}", clip.duration * speed)),
                        "the downstream trim must bound a full-clip EOF safety pad: {source}"
                    );
                    assert!(source.contains(&format!(",trim=duration={:.4}", clip.duration)));
                }
            }
        }
        std::fs::remove_dir_all(job).unwrap();
    }

    /// Actual TS model requests, production render_core(), and decoded MP4 pixels.
    #[tokio::test]
    #[ignore = "runs real FFmpeg renders and writes evidence"]
    async fn source_eof_frame_parity_evidence() {
        let phase =
            std::env::var("FULLMOON_SOURCE_EOF_PHASE").unwrap_or_else(|_| "post-fix".into());
        assert!(phase == "pre-fix" || phase == "post-fix");
        let evidence = evidence_dir().join("source-eof-frame");
        let out = evidence.join(&phase);
        let model: serde_json::Value =
            serde_json::from_slice(&std::fs::read(out.join("model.json")).unwrap()).unwrap();
        let root = scratch_dir("source-eof-evidence");
        let assets = imported_assets(
            &root,
            &evidence.join("fixtures"),
            &["red-60.mp4", "red-30.mp4", "red-5.mp4"],
        )
        .await;
        let mut rows = Vec::new();
        let mut log = Vec::new();
        for case in model["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let mut req: StudioRenderRequest = serde_json::from_slice(
                &std::fs::read(out.join(format!("{name}.request.json"))).unwrap(),
            )
            .unwrap();
            let id_map: HashMap<String, String> = req
                .project
                .assets
                .iter()
                .map(|a| (a.id.clone(), asset_by_name(&assets, &a.name).id.clone()))
                .collect();
            for track in &mut req.project.tracks {
                for clip in &mut track.clips {
                    clip.asset_id = clip.asset_id.as_ref().map(|id| id_map[id].clone());
                }
            }
            req.project.assets = assets.clone();
            let rendered = run_evidence_render(&root, &out, name, &req, &mut log).await;
            let command_out = out.join(format!("{name}.commands"));
            std::fs::create_dir_all(&command_out).unwrap();
            for entry in
                std::fs::read_dir(Path::new(&rendered.filter_graph_path).parent().unwrap()).unwrap()
            {
                let path = entry.unwrap().path();
                if path.extension().is_some_and(|e| e == "cmd") {
                    std::fs::copy(&path, command_out.join(path.file_name().unwrap())).unwrap();
                }
            }
            let decoded = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-threads", "1", "-filter_threads", "1", "-i"])
                .arg(out.join(format!("{name}.mp4")))
                .args(["-map", "0:v", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
                .output()
                .unwrap();
            assert!(
                decoded.status.success(),
                "{}",
                String::from_utf8_lossy(&decoded.stderr)
            );
            let frame_bytes = 640 * 360 * 3;
            assert_eq!(decoded.stdout.len() % frame_bytes, 0);
            let mut samples = Vec::new();
            let mut max_delta = 0.0_f64;
            for sample in case["samples"].as_array().unwrap() {
                let frame = sample["frame"].as_u64().unwrap() as usize;
                assert!(
                    (frame + 1) * frame_bytes <= decoded.stdout.len(),
                    "missing frame {frame}: {name}"
                );
                let rgb = mean_rgb_in_region(
                    &decoded.stdout[frame * frame_bytes..(frame + 1) * frame_bytes],
                    640,
                    360,
                    0.48,
                    0.52,
                    0.48,
                    0.52,
                );
                let expected: [f64; 3] =
                    std::array::from_fn(|i| sample["expectedRgb"][i].as_f64().unwrap());
                let delta = (0..3)
                    .map(|i| (rgb[i] - expected[i]).abs())
                    .fold(0.0_f64, f64::max);
                max_delta = max_delta.max(delta);
                samples.push(serde_json::json!({"frame":frame,"time":sample["time"],
                    "sourceTargets":sample["targets"],"expectedRgb":expected,"actualRgb":rgb,"maxChannelDelta":delta}));
            }
            rows.push(
                serde_json::json!({"case":name,"control":case["control"] == true,
                "samples":samples,"maxChannelDelta":max_delta,"matchesPreview":max_delta <= 5.0,
                "decodedFrames":decoded.stdout.len()/frame_bytes,"outputSize":rendered.size_bytes}),
            );
        }
        let controls_ok = rows
            .iter()
            .filter(|r| r["control"] == true)
            .all(|r| r["matchesPreview"] == true);
        let mismatch_reproduced = rows
            .iter()
            .any(|r| r["control"] == false && r["maxChannelDelta"].as_f64().unwrap() > 10.0);
        let pass = controls_ok
            && if phase == "pre-fix" {
                mismatch_reproduced
            } else {
                rows.iter().all(|r| r["matchesPreview"] == true)
            };
        let summary = serde_json::json!({"phase":phase,"rows":rows,"renderLog":log,"pass":pass,
            "oracle":"actual TS previewSourceTarget(), visualClipsAt(), transformAt()/transitionAlpha(); source red until 0.4s then green",
            "maxAllowedChannelDelta":5});
        std::fs::write(
            out.join("ffmpeg.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert!(pass, "{}", serde_json::to_string_pretty(&summary).unwrap());
    }



    #[tokio::test]
    async fn r11_studio_image_probe_frame_proxy_and_render_handle_unicode_metacharacter_paths() {
        let root = scratch_dir("r11-studio-paths");
        let tricky = root.join("한글 공백 '어포' [1],:;%&=$#!\\\" (){} @+~ 폴더");
        let fixtures = tricky.join("재료 '폴더' [1],:;%&=$#!\\\"");
        std::fs::create_dir_all(&fixtures).unwrap();
        let image = fixtures.join("이미지 '로고' [1],:;%&=$#!\\\" (1).png");
        let video = fixtures.join("클립 '영상' [1],:;%&=$#!\\\" (1).mp4");
        let destination = tricky.join("출력 '최종' [1],:;%&=$#!\\\" (1).mp4");

        let png_status = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
                "color=c=0x336699:s=640x360,format=rgb24", "-frames:v", "1",
            ])
            .arg(&image)
            .status()
            .expect("ffmpeg tricky image fixture failed to start");
        assert!(png_status.success(), "tricky PNG fixture failed");

        let video_status = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=1.2",
                "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=1.2",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-b:a", "64k", "-shortest", "-movflags", "+faststart",
            ])
            .arg(&video)
            .status()
            .expect("ffmpeg tricky video fixture failed to start");
        assert!(video_status.success(), "tricky MP4 fixture failed");

        let evidence = evidence_dir();
        std::fs::create_dir_all(&evidence).unwrap();
        let phase = std::env::var("FULLMOON_R11_PHASE").unwrap_or_else(|_| "unspecified".into());

        // Snapshot the unmodified ffprobe invocation as well: before the fix,
        // image2 mistakes the literal "[1]" path component for a sequence token.
        let raw_probe = std::process::Command::new("ffprobe")
            .args([
                "-v", "error", "-print_format", "json", "-show_format", "-show_streams",
            ])
            .arg(&image)
            .output()
            .expect("raw image ffprobe failed to start");
        let raw_probe_stderr = String::from_utf8_lossy(&raw_probe.stderr).into_owned();
        std::fs::write(
            evidence.join("image-ffprobe-raw.log"),
            format!(
                "path={}\nexit={:?}\nstdout={}\nstderr={}\n",
                image.display(),
                raw_probe.status.code(),
                String::from_utf8_lossy(&raw_probe.stdout),
                raw_probe_stderr,
            ),
        )
        .unwrap();

        let raw_paths = vec![
            image.to_string_lossy().into_owned(),
            video.to_string_lossy().into_owned(),
        ];
        let import = match import_media_in(&tricky, &raw_paths).await {
            Ok(result) => result,
            Err(error) => {
                let observed = serde_json::json!({
                    "phase": phase,
                    "root": tricky.to_string_lossy(),
                    "image": image.to_string_lossy(),
                    "video": video.to_string_lossy(),
                    "destination": destination.to_string_lossy(),
                    "rawImageFfprobeExit": raw_probe.status.code(),
                    "rawImageFfprobeStderr": raw_probe_stderr,
                    "importError": error.to_string(),
                });
                std::fs::write(
                    evidence.join("r11-studio-path-observed.json"),
                    serde_json::to_vec_pretty(&observed).unwrap(),
                )
                .unwrap();
                let _ = std::fs::remove_dir_all(&root);
                panic!("Studio import failed for tricky paths: {error}");
            }
        };
        let image_asset = import
            .assets
            .iter()
            .find(|asset| asset.kind == StudioAssetKind::Image)
            .cloned();
        let video_asset = import
            .assets
            .iter()
            .find(|asset| asset.kind == StudioAssetKind::Video)
            .cloned();
        let rejected: Vec<String> = import
            .rejected
            .iter()
            .map(|item| format!("{}:{:?}", item.name, item.reason))
            .collect();
        let imported: Vec<String> = import
            .assets
            .iter()
            .map(|asset| format!("{}:{:?}", asset.name, asset.kind))
            .collect();

        let mut observed = serde_json::json!({
            "phase": phase,
            "root": tricky.to_string_lossy(),
            "image": image.to_string_lossy(),
            "video": video.to_string_lossy(),
            "destination": destination.to_string_lossy(),
            "rawImageFfprobeExit": raw_probe.status.code(),
            "rawImageFfprobeStderr": raw_probe_stderr,
            "import": {
                "assets": imported,
                "rejected": rejected,
            },
        });
        let (Some(image_asset), Some(video_asset)) = (image_asset, video_asset) else {
            std::fs::write(
                evidence.join("r11-studio-path-observed.json"),
                serde_json::to_vec_pretty(&observed).unwrap(),
            )
            .unwrap();
            let _ = std::fs::remove_dir_all(&root);
            panic!(
                "tricky Studio image import was rejected: assets={imported:?} rejected={rejected:?} raw_ffprobe={raw_probe_stderr}"
            );
        };

        let frame = match frame_for(&tricky, &image_asset, 0.0, 160).await {
            Ok(Some(url)) => {
                observed["imageFrame"] = serde_json::json!({
                    "ok": true,
                    "dataUrlBytes": url.len(),
                    "prefix": url.chars().take(32).collect::<String>(),
                });
                true
            }
            other => {
                observed["imageFrame"] = serde_json::json!({
                    "ok": false,
                    "result": format!("{other:?}"),
                });
                false
            }
        };

        let (proxy_path, proxy_cached, proxy_probe) = match proxy_for(&tricky, &video_asset, 480).await {
            Ok((path, cached)) => {
                let probe = ffprobe_json(&path);
                observed["proxy"] = serde_json::json!({
                    "path": path.to_string_lossy(),
                    "cached": cached,
                    "probe": probe,
                });
                std::fs::write(
                    evidence.join("r11-proxy.ffprobe.json"),
                    serde_json::to_vec_pretty(&probe).unwrap(),
                )
                .unwrap();
                (Some(path), Some(cached), Some(probe))
            }
            Err(error) => {
                observed["proxy"] = serde_json::json!({
                    "ok": false,
                    "error": error.to_string(),
                });
                (None, None, None)
            }
        };

        let mut image_layers = image_clip("image-base", &image_asset.id, 0.0, 2.0);
        image_layers.fit = StudioFit::Cover;

        let mut video_layer = video_clip("video-pip", Some(&video_asset.id), 0.2, 1.2);
        video_layer.source_span = 1.2;
        video_layer.fit = StudioFit::Cover;
        video_layer.scale = 0.36;
        video_layer.pos_x = 0.60;
        video_layer.pos_y = -0.55;
        video_layer.opacity = 0.95;
        video_layer.keyframes = vec![
            keyframe("video-k1", 0.0, 0.60, -0.55, 0.36, 0.0, 0.95, StudioEasing::EaseInOut),
            keyframe("video-k2", 1.2, 0.55, -0.50, 0.42, 0.0, 0.90, StudioEasing::Linear),
        ];

        let mut caption = text_clip("caption", 0.1, 1.8);
        caption.text.as_mut().unwrap().content =
            "한글 자막 '따옴표' [1],:;%&=$#!\\\nSecond line".into();
        caption.keyframes = vec![
            keyframe("caption-k1", 0.0, 0.0, 0.72, 1.0, 0.0, 0.2, StudioEasing::EaseInOut),
            keyframe("caption-k2", 1.8, 0.0, 0.72, 1.0, 0.0, 1.0, StudioEasing::Linear),
        ];

        let mut project = base_project("r11-studio-paths", 640, 360, 30);
        project.assets = import.assets.clone();
        project.tracks = vec![
            StudioTrack {
                id: "t-overlay".into(),
                kind: StudioTrackKind::Overlay,
                name: "영상 PIP".into(),
                clips: vec![video_layer],
                ..StudioTrack::default()
            },
            StudioTrack {
                id: "t-text".into(),
                kind: StudioTrackKind::Text,
                name: "자막".into(),
                clips: vec![caption],
                ..StudioTrack::default()
            },
            StudioTrack {
                id: "t-image".into(),
                kind: StudioTrackKind::Video,
                name: "이미지".into(),
                clips: vec![image_layers],
                ..StudioTrack::default()
            },
        ];
        normalize_project(&mut project);

        let req = StudioRenderRequest {
            project,
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 2500,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let rendered = match render_core(&req, &tricky, |_| {}).await {
            Ok(result) => result,
            Err(error) => {
                observed["render"] = serde_json::json!({
                    "ok": false,
                    "error": error.to_string(),
                });
                std::fs::write(
                    evidence.join("r11-studio-path-observed.json"),
                    serde_json::to_vec_pretty(&observed).unwrap(),
                )
                .unwrap();
                let _ = std::fs::remove_dir_all(&root);
                panic!("tricky-path Studio render failed: {error}");
            }
        };

        let graph = std::fs::read_to_string(&rendered.filter_graph_path)
            .unwrap_or_else(|error| format!("<filter graph unavailable: {error}>"));
        let _ = std::fs::copy(&rendered.filter_graph_path, evidence.join("r11-studio-path.filter.txt"));
        let _ = std::fs::copy(&destination, evidence.join("r11-studio-path.mp4"));

        let output_probe = std::process::Command::new("ffprobe")
            .args([
                "-v", "error", "-print_format", "json", "-show_format", "-show_streams",
            ])
            .arg(&destination)
            .output()
            .expect("output ffprobe failed to start");
        let output_probe_json: serde_json::Value =
            serde_json::from_slice(&output_probe.stdout).unwrap_or(serde_json::Value::Null);
        std::fs::write(evidence.join("r11-studio-path.ffprobe.json"), &output_probe.stdout).unwrap();
        std::fs::write(
            evidence.join("r11-studio-path.ffprobe.exit"),
            format!("{:?}\n", output_probe.status.code()),
        )
        .unwrap();

        let decode = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(&destination)
            .args(["-f", "null", "-"])
            .output()
            .expect("output full decode failed to start");
        std::fs::write(
            evidence.join("r11-studio-path.decode.log"),
            format!(
                "exit={:?}\nstdout={}\nstderr={}\n",
                decode.status.code(),
                String::from_utf8_lossy(&decode.stdout),
                String::from_utf8_lossy(&decode.stderr),
            ),
        )
        .unwrap();

        let output_sha256 = destination
            .is_file()
            .then(|| sha256_file(&destination))
            .unwrap_or_default();
        observed["render"] = serde_json::json!({
            "ok": true,
            "output": destination.to_string_lossy(),
            "sizeBytes": rendered.size_bytes,
            "durationSec": rendered.duration_sec,
            "encoder": rendered.encoder,
            "passes": rendered.passes,
            "filterGraph": {
                "hasImageScale": graph.contains("scale="),
                "hasOverlay": graph.contains("overlay="),
                "hasDrawtext": graph.contains("drawtext="),
            },
            "ffprobe": output_probe_json,
            "decodeExit": decode.status.code(),
            "sha256": output_sha256,
        });
        let proxy_ready = proxy_path.as_ref().is_some_and(|path| path.is_file());
        let output_ready = destination.is_file();
        observed["imageImport"] = serde_json::json!({
            "id": image_asset.id,
            "path": image_asset.path,
            "kind": image_asset.kind,
        });
        observed["frameGenerated"] = serde_json::Value::Bool(frame);
        observed["proxyReady"] = serde_json::Value::Bool(proxy_ready);
        observed["proxyCachedFirstCall"] = proxy_cached.into();
        observed["proxyProbeOk"] = serde_json::Value::Bool(proxy_probe.is_some());
        observed["outputReady"] = serde_json::Value::Bool(output_ready);

        std::fs::write(
            evidence.join("r11-studio-path-observed.json"),
            serde_json::to_vec_pretty(&observed).unwrap(),
        )
        .unwrap();

        let _ = std::fs::remove_dir_all(&root);

        assert!(frame, "tricky image frame preview did not render");
        let proxy_path = proxy_path.expect("tricky video proxy did not render");
        assert!(proxy_ready, "proxy missing: {}", proxy_path.display());
        let proxy_probe = proxy_probe.expect("proxy ffprobe unavailable");
        let proxy_video = proxy_probe["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stream| stream["codec_type"] == "video")
            .expect("proxy video stream missing");
        assert_eq!(proxy_video["codec_name"], "h264");
        assert!(graph.contains("drawtext="), "filter graph lost drawtext");
        assert!(graph.contains("overlay="), "filter graph lost overlay");
        assert!(graph.contains("scale="), "filter graph lost scale");
        assert!(output_ready, "tricky destination was not written");
        assert!(output_probe.status.success(), "output ffprobe failed");
        let video_stream = output_probe_json["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stream| stream["codec_type"] == "video")
            .expect("output video stream missing");
        assert_eq!(video_stream["codec_name"], "h264");
        assert_eq!(video_stream["width"].as_u64(), Some(640));
        assert_eq!(video_stream["height"].as_u64(), Some(360));
        assert!(decode.status.success(), "full output decode failed");
        assert!(rendered.size_bytes > 0);
    }

    /// R12: a keyframed clip whose smallest scale is above 100% (zoom-in
    /// keyframes) must never ask FFmpeg's `pad` to shrink a pre-fit frame that
    /// is larger than the canvas. Out-of-range keyframe timestamps are clamped
    /// into the clip before the graph is built, so they can produce exactly
    /// this shape (e.g. -1.5 s / 99 s on a 2.5 s clip).
    #[test]
    fn r12_zoom_in_keyframe_prefit_stays_within_canvas() {
        let job = scratch_dir("r12-graph");
        let mut cam = video_clip("cam-3p", Some("cam"), 0.0, 2.5);
        cam.source_span = 2.5;
        cam.fit = StudioFit::Cover;
        cam.keyframes = vec![
            keyframe("kf-before-zero", -1.5, 0.0, 0.0, 1.2, 0.0, 1.0, StudioEasing::Linear),
            keyframe("kf-past-end", 99.0, 0.0, 0.0, 2.0, 0.0, 1.0, StudioEasing::Linear),
        ];
        let mut project = base_project("r12-graph", 640, 360, 30);
        project.tracks = vec![StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "3인칭 캠".into(),
            clips: vec![cam],
            ..StudioTrack::default()
        }];
        normalize_project(&mut project);
        let clip = &project.tracks[0].clips[0];
        assert_eq!(clip.keyframes[0].at, 0.0, "negative keyframe time is clamped to 0");
        assert_eq!(clip.keyframes[1].at, 2.5, "over-length keyframe time is clamped to clip length");
        assert_eq!(clip.keyframes[0].scale, 1.2);
        assert_eq!(clip.keyframes[1].scale, 2.0);

        let mut resolved = HashMap::new();
        resolved.insert(
            "cam".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/cam.mp4"),
                kind: StudioAssetKind::Video,
                duration_sec: 2.5,
                video_duration_sec: 2.5,
                fps: 30.0,
                has_audio: false,
                peak: 0.0,
            },
        );
        let plan = build_render_plan(&project, &resolved, &job, 640, 360, 30, 2.5).unwrap();
        let script = &plan.script;

        // Every pre-fit box must stay inside the canvas; `pad=640:360` cannot
        // accept a larger input. Before R12 the zoom-in keyframes produced
        // scale=w=768:h=432, which FFmpeg rejects with EINVAL.
        let mut saw_prefit = false;
        let mut rest = script.as_str();
        while let Some(index) = rest.find("scale=w=") {
            let tail = &rest[index + "scale=w=".len()..];
            let w: u32 = tail
                .split(':')
                .next()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
            let h: u32 = tail
                .split(":h=")
                .nth(1)
                .and_then(|value| value.split(':').next())
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
            assert!(
                w <= 640 && h <= 360,
                "pre-fit scale {w}x{h} exceeds the 640x360 canvas: {script}"
            );
            saw_prefit = true;
            rest = &tail[1..];
        }
        assert!(saw_prefit, "expected a pre-fit scale filter: {script}");
        assert!(script.contains("pad=640:360"), "zoompan layer must pad to the canvas: {script}");
        // The smallest keyframe scale is 1.2 (> 100%), so the pre-fit stays at
        // the canvas and zoompan zooms from 1.0x up to 2.0/1.0x.
        assert!(
            script.contains("zoompan=z='(") && script.contains(")/1.000000"),
            "zoompan divisor must clamp to 1.0 for all-zoom-in keyframes: {script}"
        );
        let _ = std::fs::remove_dir_all(&job);
    }

    #[tokio::test]
    async fn r12_replay_multicam_keyframe_zoom_render_survives_out_of_range_inputs() {
        let root = scratch_dir("r12-replay-multicam-range-zoom");
        let fixtures = root.join("fixtures");
        std::fs::create_dir_all(&fixtures).unwrap();
        let first = fixtures.join("first-person.mp4");
        let third = fixtures.join("third-person.mp4");
        for (path, source) in [
            (&first, "testsrc2=s=640x360:r=30:d=2.5"),
            (&third, "smptebars=s=640x360:r=30:d=2.5"),
        ] {
            let status = std::process::Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
                .arg(source)
                .args([
                    "-an", "-c:v", "libx264", "-preset", "ultrafast", "-crf", "30",
                    "-pix_fmt", "yuv420p",
                ])
                .arg(path)
                .status()
                .expect("ffmpeg multicam fixture generation failed to start");
            assert!(status.success(), "multicam fixture generation failed");
        }
        let imported = import_media_in(
            &root,
            &[
                first.to_string_lossy().into_owned(),
                third.to_string_lossy().into_owned(),
            ],
        )
        .await
        .unwrap()
        .assets;
        assert_eq!(imported.len(), 2);
        let first_asset = asset_by_name(&imported, "first-person.mp4");
        let third_asset = asset_by_name(&imported, "third-person.mp4");

        let mut first_person = video_clip("cam-1p", Some(&first_asset.id), 0.0, 2.5);
        first_person.name = "1인칭 캠".into();
        first_person.source_span = 2.5;
        first_person.fit = StudioFit::Cover;

        // 3p cam: zoom-in keyframes stamped before 0 s and past the clip end.
        // normalize_project clamps them to 0 and 2.5 s; the smallest scale is
        // 1.2, which used to pre-fit the source at 768x432 and fail pad=640:360.
        let mut third_person = video_clip("cam-3p", Some(&third_asset.id), 0.0, 2.5);
        third_person.name = "3인칭 캠".into();
        third_person.source_span = 2.5;
        third_person.fit = StudioFit::Cover;
        third_person.pos_x = 0.64;
        third_person.pos_y = -0.64;
        third_person.keyframes = vec![
            keyframe("kf-before-zero", -1.5, 0.64, -0.64, 1.2, -360.0, 1.0, StudioEasing::Linear),
            keyframe("kf-past-end", 99.0, 0.64, -0.64, 2.0, 360.0, 1.0, StudioEasing::Linear),
        ];

        // Reversed range: a clip whose start >= end (duration -3 s) collapses
        // to the 0.05 s minimum; its keyframes at -10 s / 100 s clamp into it.
        let mut reversed = video_clip("cam-reversed", Some(&third_asset.id), 2.0, -3.0);
        reversed.name = "역순 구간 캠".into();
        reversed.source_span = -4.0;
        reversed.fit = StudioFit::Cover;
        reversed.keyframes = vec![
            keyframe("kf-rev-before-zero", -10.0, 0.0, 0.0, 1.2, 0.0, 1.0, StudioEasing::Linear),
            keyframe("kf-rev-past-end", 100.0, 0.0, 0.0, 2.0, 0.0, 1.0, StudioEasing::Linear),
        ];

        let mut caption = text_clip("caption", 2.0, -3.0);
        caption.keyframes = vec![
            keyframe("cap-before-zero", -10.0, 0.0, 0.72, 1.0, 0.0, 0.2, StudioEasing::EaseInOut),
            keyframe("cap-past-end", 100.0, 0.0, 0.72, 1.0, 0.0, 1.0, StudioEasing::Linear),
        ];

        let mut project = base_project("r12-replay-multicam", 640, 360, 30);
        project.name = "R12 멀티캠 키프레임 범위".into();
        project.assets = imported.clone();
        project.tracks = vec![
            StudioTrack {
                id: "t-text".into(),
                kind: StudioTrackKind::Text,
                name: "자막".into(),
                clips: vec![caption],
                ..StudioTrack::default()
            },
            StudioTrack {
                id: "t-reversed".into(),
                kind: StudioTrackKind::Overlay,
                name: "역순 구간".into(),
                clips: vec![reversed],
                ..StudioTrack::default()
            },
            StudioTrack {
                id: "t-third".into(),
                kind: StudioTrackKind::Overlay,
                name: "3인칭 캠".into(),
                clips: vec![third_person],
                ..StudioTrack::default()
            },
            StudioTrack {
                id: "t-first".into(),
                kind: StudioTrackKind::Video,
                name: "1인칭 캠".into(),
                clips: vec![first_person],
                ..StudioTrack::default()
            },
        ];
        project.markers = vec![
            StudioMarker { id: "r12-m1".into(), time: 0.8, label: "보스 처치".into(), kind: "kill".into() },
            StudioMarker { id: "r12-m2".into(), time: 1.9, label: "마지막 클러치".into(), kind: "clutch".into() },
        ];
        normalize_project(&mut project);
        // The bad inputs must be normalized before rendering, not crash it.
        let third_clip = project.tracks.iter().flat_map(|t| t.clips.iter()).find(|c| c.id == "cam-3p").unwrap();
        assert_eq!(third_clip.keyframes[0].at, 0.0);
        assert_eq!(third_clip.keyframes[1].at, 2.5);
        let reversed_clip = project.tracks.iter().flat_map(|t| t.clips.iter()).find(|c| c.id == "cam-reversed").unwrap();
        assert_eq!(reversed_clip.start, 2.0);
        assert_eq!(reversed_clip.duration, 0.05);
        assert_eq!(reversed_clip.keyframes[0].at, 0.0);
        assert_eq!(reversed_clip.keyframes[1].at, 0.05);

        let evidence = std::env::var_os("FULLMOON_R12_EVIDENCE").map(PathBuf::from);
        // Keep the render destination out of the evidence directory so the
        // evidence copy below never copies a file onto itself.
        let output_dir = root.join("output");
        std::fs::create_dir_all(&output_dir).unwrap();
        let destination = output_dir.join("r12-multicam-keyframe-zoom.mp4");
        let _ = std::fs::remove_file(&destination);

        let req = StudioRenderRequest {
            project: project.clone(),
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 30,
            cap_mb: None,
            bitrate_kbps: 2000,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let result = match render_core(&req, &root, |_| {}).await {
            Ok(result) => result,
            Err(error) => {
                if let Some(dir) = &evidence {
                    std::fs::write(
                        dir.join("r12-multicam-observed.json"),
                        serde_json::to_vec_pretty(&serde_json::json!({
                            "projectId": project.id,
                            "renderOk": false,
                            "error": error.to_string(),
                            "outputExists": destination.is_file(),
                            "outputSize": std::fs::metadata(&destination).map(|m| m.len()).unwrap_or(0),
                            "keyframes": project.tracks.iter().flat_map(|t| t.clips.iter()).map(|c| serde_json::json!({
                                "id": c.id,
                                "start": c.start,
                                "duration": c.duration,
                                "keyframes": c.keyframes.iter().map(|k| serde_json::json!({
                                    "id": k.id, "at": k.at, "scale": k.scale, "rotation": k.rotation
                                })).collect::<Vec<_>>(),
                            })).collect::<Vec<_>>(),
                        }))
                        .unwrap(),
                    )
                    .unwrap();
                }
                let _ = std::fs::remove_dir_all(&root);
                panic!("R12 multicam keyframe render failed: {error}");
            }
        };
        assert!(destination.is_file(), "R12 output was not written");
        assert!(result.size_bytes > 10_000, "R12 output is empty: {}", result.size_bytes);

        let graph = std::fs::read_to_string(&result.filter_graph_path).unwrap();
        assert!(graph.contains("zoompan=z='("), "zoompan missing: {graph}");
        assert!(
            graph.contains("scale=w=640:h=360"),
            "zoom-in pre-fit must stay at the canvas: {graph}"
        );
        assert!(
            !graph.contains("scale=w=768"),
            "pre-fit grew past the canvas (pad would fail): {graph}"
        );

        let probe = ffprobe_info(&destination);
        let video = probe["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stream| stream["codec_type"] == "video")
            .expect("rendered mp4 has no video stream");
        assert_eq!(video["codec_name"], "h264");
        assert_eq!(video["width"], 640);
        assert_eq!(video["height"], 360);
        let duration: f64 = video["duration"].as_str().unwrap().parse().unwrap();
        assert!((duration - 2.5).abs() < 0.25, "unexpected render duration {duration}");
        let frames: u64 = video["nb_frames"].as_str().unwrap().parse().unwrap();
        assert!(frames >= 70, "expected at least 70 rendered frames, got {frames}");

        let decode = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(&destination)
            .args(["-f", "null", "-"])
            .output()
            .expect("output full decode failed to start");
        assert!(
            decode.status.success(),
            "full decode failed: {}",
            String::from_utf8_lossy(&decode.stderr)
        );

        if let Some(dir) = &evidence {
            std::fs::write(
                dir.join("r12-multicam-project.json"),
                serde_json::to_vec_pretty(&project).unwrap(),
            )
            .unwrap();
            std::fs::write(
                dir.join("r12-multicam-ffprobe.json"),
                serde_json::to_vec_pretty(&probe).unwrap(),
            )
            .unwrap();
            std::fs::write(
                dir.join("r12-multicam-observed.json"),
                serde_json::to_vec_pretty(&serde_json::json!({
                    "projectId": result.project_id,
                    "renderOk": true,
                    "outputPath": result.output_path,
                    "width": result.width,
                    "height": result.height,
                    "fps": result.fps,
                    "sizeBytes": result.size_bytes,
                    "durationSec": result.duration_sec,
                    "encoder": result.encoder,
                    "gpu": result.gpu,
                    "passes": result.passes,
                    "tracks": project.tracks.iter().map(|track| serde_json::json!({
                        "name": track.name,
                        "kind": format!("{:?}", track.kind).to_lowercase(),
                        "clips": track.clips.len(),
                    })).collect::<Vec<_>>(),
                    "markers": project.markers.len(),
                    "ffprobe": probe,
                    "decodeExit": decode.status.code(),
                    "outputSha256": sha256_file(&destination),
                }))
                .unwrap(),
            )
            .unwrap();
            std::fs::copy(
                &result.filter_graph_path,
                dir.join("r12-multicam-filter.txt"),
            )
            .unwrap();
            std::fs::copy(&destination, dir.join("r12-multicam-keyframe-zoom.mp4")).unwrap();
            std::fs::write(
                dir.join("r12-multicam-decode.log"),
                format!(
                    "exit={:?}\nstdout={}\nstderr={}\n",
                    decode.status.code(),
                    String::from_utf8_lossy(&decode.stdout),
                    String::from_utf8_lossy(&decode.stderr),
                ),
            )
            .unwrap();
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// R13: Studio preview holds the final media frame for the whole clip
    /// duration (`baseDuration() = sourceSpan / speed`, then frozen). When a
    /// ReplayMod/Studio clip is extended past its source, `updateClip()` writes
    /// freeze = duration - base and `normalizeProject()` clamps it to 10 s
    /// while leaving `duration` longer. The exporter must still cover the full
    /// clip: before R13 it padded only `freeze` seconds and let the canvas show
    /// through the rest of the clip.
    #[test]
    fn r13_extended_media_clip_tpad_covers_full_duration() {
        let job = scratch_dir("r13-graph");
        let mut clip = video_clip("extended", Some("cam"), 0.0, 15.0);
        clip.source_span = 2.0;
        // Frontend-normalized project: 2 s source, 15 s clip, freeze clamped
        // to 10 s (13 s would have been the unclamped hold).
        clip.freeze = 10.0;
        clip.fit = StudioFit::Cover;
        let mut project = base_project("r13-graph", 640, 360, 30);
        project.tracks = vec![StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "1인칭 캠".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        }];
        normalize_project(&mut project);
        let clip = &project.tracks[0].clips[0];
        assert_eq!(clip.duration, 15.0);
        assert_eq!(clip.freeze, 10.0, "frontend freeze clamp is preserved");
        assert_eq!(clip.source_span, 2.0);

        let mut resolved = HashMap::new();
        resolved.insert(
            "cam".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/cam.mp4"),
                kind: StudioAssetKind::Video,
                duration_sec: 2.0,
                video_duration_sec: 2.0,
                fps: 30.0,
                has_audio: false,
                peak: 0.0,
            },
        );
        let plan = build_render_plan(&project, &resolved, &job, 640, 360, 30, 15.0).unwrap();
        let script = &plan.script;
        assert!(
            script.contains("tpad=stop_mode=clone:stop_duration=13.0000"),
            "tail hold must cover 15 s - 2 s source, not only the clamped 10 s freeze: {script}"
        );
        assert!(
            script.contains("trim=duration=15.0000"),
            "clip duration trim missing: {script}"
        );
        let _ = std::fs::remove_dir_all(&job);
    }

    #[tokio::test]
    async fn r13_extended_replay_clip_holds_frozen_frame_through_export() {
        let root = scratch_dir("r13-extended-freeze");
        let fixtures = root.join("fixtures");
        std::fs::create_dir_all(&fixtures).unwrap();
        let red = fixtures.join("red.mp4");
        let status = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("color=c=0xFF0000:s=640x360:r=30:d=2")
            .args([
                "-an", "-c:v", "libx264", "-preset", "ultrafast", "-crf", "18",
                "-pix_fmt", "yuv420p",
            ])
            .arg(&red)
            .status()
            .expect("ffmpeg fixture generation failed to start");
        assert!(status.success(), "red fixture generation failed");
        let imported = import_media_in(&root, &[red.to_string_lossy().into_owned()])
            .await
            .unwrap()
            .assets;
        let asset = asset_by_name(&imported, "red.mp4");

        // Frontend `updateClip(duration: 15)` on a 2 s ReplayMod capture:
        // syncClipSpanToDuration writes freeze=13, normalizeProject clamps
        // freeze to 10 while duration stays 15. Preview holds the final frame
        // for the whole 15 s clip; before R13 the render stopped after
        // 2 s source + 10 s tpad = 12 s and painted the canvas background.
        let mut clip = video_clip("extended-cam", Some(&asset.id), 0.0, 15.0);
        clip.name = "확장 클립".into();
        clip.source_span = 2.0;
        clip.freeze = 10.0;
        clip.fit = StudioFit::Cover;
        let mut project = base_project("r13-extended-freeze", 640, 360, 15);
        project.name = "R13 확장 클립 프리즈".into();
        project.assets = imported.clone();
        project.tracks = vec![StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "1인칭 캠".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        }];
        normalize_project(&mut project);
        let clip = &project.tracks[0].clips[0];
        assert_eq!(clip.duration, 15.0);
        assert_eq!(clip.freeze, 10.0);
        assert_eq!(clip.source_span, 2.0);

        let evidence = std::env::var_os("FULLMOON_R13_EVIDENCE").map(PathBuf::from);
        let output_dir = root.join("output");
        std::fs::create_dir_all(&output_dir).unwrap();
        let destination = output_dir.join("r13-extended-freeze.mp4");
        let req = StudioRenderRequest {
            project: project.clone(),
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 15,
            cap_mb: None,
            bitrate_kbps: 2000,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let result = match render_core(&req, &root, |_| {}).await {
            Ok(result) => result,
            Err(error) => {
                if let Some(dir) = &evidence {
                    std::fs::write(
                        dir.join("r13-extended-observed.json"),
                        serde_json::to_vec_pretty(&serde_json::json!({
                            "renderOk": false,
                            "error": error.to_string(),
                            "outputExists": destination.is_file(),
                            "outputSize": std::fs::metadata(&destination).map(|m| m.len()).unwrap_or(0),
                        }))
                        .unwrap(),
                    )
                    .unwrap();
                }
                let _ = std::fs::remove_dir_all(&root);
                panic!("R13 extended clip render failed: {error}");
            }
        };
        assert!(destination.is_file(), "R13 output was not written");
        assert!(result.size_bytes > 10_000, "R13 output is empty: {}", result.size_bytes);
        assert!(
            (result.duration_sec - 15.0).abs() < 0.35,
            "unexpected duration {}",
            result.duration_sec
        );

        let probe = ffprobe_info(&destination);
        let video = probe["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stream| stream["codec_type"] == "video")
            .expect("rendered mp4 has no video stream");
        assert_eq!(video["codec_name"], "h264");
        assert_eq!(video["width"], 640);
        assert_eq!(video["height"], 360);
        let duration: f64 = video["duration"].as_str().unwrap().parse().unwrap();
        assert!((duration - 15.0).abs() < 0.35, "ffprobe duration {duration}");

        // Sample before and after the old 12 s layer cutoff (2 s source +
        // 10 s clamped freeze). Preview freezes at the last frame for all of
        // them; the pre-R13 export turned the 12-15 s range into canvas blue.
        let mut samples = Vec::new();
        for at in ["0.5", "11.5", "12.5", "14.5"] {
            let rgb = rgb_at_from_mp4(&destination, at, 320, 180);
            samples.push((at.to_string(), rgb));
        }
        let observed = serde_json::json!({
            "durationSec": result.duration_sec,
            "ffprobeDuration": duration,
            "samples": samples.iter().map(|(at, rgb)| serde_json::json!({
                "at": at,
                "rgb": rgb,
                "red": rgb[0] > 200 && rgb[1] < 80 && rgb[2] < 80,
            })).collect::<Vec<_>>(),
        });
        println!("R13 OBSERVED {}", observed);
        for (at, rgb) in &samples {
            assert!(
                rgb[0] > 200 && rgb[1] < 80 && rgb[2] < 80,
                "expected frozen red frame at t={at}s, got {rgb:?} (clamped-freeze tail dropped)"
            );
        }

        let graph = std::fs::read_to_string(&result.filter_graph_path).unwrap();
        assert!(
            graph.contains("tpad=stop_mode=clone:stop_duration=13.0000"),
            "exporter dropped part of the clamped-freeze tail: {graph}"
        );

        let decode = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(&destination)
            .args(["-f", "null", "-"])
            .output()
            .expect("output full decode failed to start");
        assert!(
            decode.status.success(),
            "full decode failed: {}",
            String::from_utf8_lossy(&decode.stderr)
        );

        if let Some(dir) = &evidence {
            std::fs::write(
                dir.join("r13-extended-project.json"),
                serde_json::to_vec_pretty(&project).unwrap(),
            )
            .unwrap();
            std::fs::write(
                dir.join("r13-extended-observed.json"),
                serde_json::to_vec_pretty(&observed).unwrap(),
            )
            .unwrap();
            std::fs::write(
                dir.join("r13-extended-ffprobe.json"),
                serde_json::to_vec_pretty(&probe).unwrap(),
            )
            .unwrap();
            std::fs::copy(&result.filter_graph_path, dir.join("r13-extended-filter.txt")).unwrap();
            std::fs::write(
                dir.join("r13-extended-decode.log"),
                format!(
                    "exit={:?}\nstdout={}\nstderr={}\n",
                    decode.status.code(),
                    String::from_utf8_lossy(&decode.stdout),
                    String::from_utf8_lossy(&decode.stderr),
                ),
            )
            .unwrap();
            std::fs::copy(&destination, dir.join("r13-extended-freeze.mp4")).unwrap();
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Inspect the emitted frame-grid commands, not the retired FFmpeg fade
    /// spelling: verify both directions at their 2 s ramp midpoint and plateau.
    fn r14_frame_grid_fades_match_preview(script: &str, job: &Path) -> bool {
        let fades: Vec<&str> = script.split(';')
            .filter(|part| part.contains("sendcmd=f=fade"))
            .map(|part| part.split("sendcmd=f=").nth(1).unwrap().split('[').next().unwrap())
            .collect();
        if fades.len() != 2 { return false; }
        [3.0, 5.0].iter().all(|time| {
            let mut values: Vec<f64> = fades.iter()
                .map(|tail| scheduled_visual_fade_at(&format!("sendcmd=f={tail}"), job, *time))
                .collect();
            values.sort_by(|a, b| a.partial_cmp(b).unwrap());
            (values[0] - 0.5).abs() < 1e-6 && (values[1] - 1.0).abs() < 1e-6
        })
    }

    #[test]
    fn r14_auto_crossfade_cap_matches_preview_normalization() {
        let job = scratch_dir("r14-plan");
        let mut first = video_clip("first", Some("cam"), 0.0, 6.0);
        first.crossfade = 99.0;
        let mut second = video_clip("second", Some("cam"), 2.0, 6.0);
        second.crossfade = 99.0;
        let mut trailing = video_clip("trailing", Some("cam"), 20.0, 2.0);
        trailing.crossfade = 3.0;
        let mut project = base_project("r14-plan", 640, 360, 30);
        project.auto_crossfade = true;
        project.tracks = vec![StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "Video 1".into(),
            clips: vec![trailing, second, first],
            ..StudioTrack::default()
        }];
        normalize_project(&mut project);
        let clips = &project.tracks[0].clips;
        assert_eq!(clips[0].id, "first");
        assert_eq!(clips[1].id, "second");
        assert_eq!(clips[2].id, "trailing");
        let crossfades: Vec<f64> = clips.iter().map(|clip| clip.crossfade).collect();
        assert_eq!(
            crossfades,
            vec![2.0, 0.0, 0.0],
            "4 s overlap must cap at the preview's 2 s auto-crossfade ceiling; a stale trailing crossfade must be reset"
        );

        let mut resolved = HashMap::new();
        resolved.insert(
            "cam".into(),
            ResolvedMedia {
                path: PathBuf::from("/tmp/cam.mp4"),
                kind: StudioAssetKind::Video,
                duration_sec: 6.0,
                video_duration_sec: 6.0,
                fps: 30.0,
                has_audio: false,
                peak: 0.0,
            },
        );
        let plan = build_render_plan(&project, &resolved, &job, 640, 360, 30, 22.0).unwrap();
        let script = &plan.script;
        assert!(r14_frame_grid_fades_match_preview(script, &job),
            "emitted alpha commands must match both preview 2 s ramps: {script}");

        let mut off = project.clone();
        off.auto_crossfade = false;
        normalize_project(&mut off);
        assert!(
            off.tracks[0].clips.iter().all(|clip| clip.crossfade == 0.0),
            "auto crossfade off must clear every crossfade"
        );
        let _ = std::fs::remove_dir_all(&job);
    }

    #[tokio::test]
    async fn r14_auto_crossfade_long_overlap_matches_preview_alpha() {
        let root = scratch_dir("r14-crossfade");
        let fixtures = root.join("fixtures");
        std::fs::create_dir_all(&fixtures).unwrap();
        for (name, color) in [("red.mp4", "0xFF0000"), ("blue.mp4", "0x0000FF")] {
            let path = fixtures.join(name);
            let status = std::process::Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
                .arg(format!("color=c={color}:s=640x360:r=30:d=6"))
                .args([
                    "-an",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast",
                    "-crf",
                    "18",
                    "-pix_fmt",
                    "yuv420p",
                ])
                .arg(&path)
                .status()
                .expect("ffmpeg fixture generation failed to start");
            assert!(status.success(), "fixture generation failed for {name}");
        }
        let imported = import_media_in(
            &root,
            &[
                fixtures.join("red.mp4").to_string_lossy().into_owned(),
                fixtures.join("blue.mp4").to_string_lossy().into_owned(),
            ],
        )
        .await
        .unwrap()
        .assets;
        let red = asset_by_name(&imported, "red.mp4");
        let blue = asset_by_name(&imported, "blue.mp4");

        // Two 6 s shots on one track with 4 s of overlap and auto-crossfade on:
        // the exact state normalizeProject() produces when a clip is dragged to
        // overlap by more than the editor's 2 s transition ceiling.
        let mut first = video_clip("r14-red", Some(&red.id), 0.0, 6.0);
        first.fit = StudioFit::Cover;
        let mut second = video_clip("r14-blue", Some(&blue.id), 2.0, 6.0);
        second.fit = StudioFit::Cover;
        let mut project = base_project("r14-crossfade", 640, 360, 15);
        project.name = "R14 자동 크로스페이드".into();
        project.auto_crossfade = true;
        project.assets = imported.clone();
        project.tracks = vec![StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "Video 1".into(),
            clips: vec![first, second],
            ..StudioTrack::default()
        }];
        normalize_project(&mut project);
        let crossfade = project.tracks[0].clips[0].crossfade;

        let evidence = std::env::var_os("FULLMOON_R14_EVIDENCE").map(PathBuf::from);
        let output_dir = root.join("output");
        std::fs::create_dir_all(&output_dir).unwrap();
        let destination = output_dir.join("r14-crossfade.mp4");
        let req = StudioRenderRequest {
            project: project.clone(),
            preset: "local".into(),
            codec: StudioCodec::H264,
            width: 640,
            height: 360,
            fps: 15,
            cap_mb: None,
            bitrate_kbps: 2000,
            destination: Some(destination.to_string_lossy().into_owned()),
        };
        let result = match render_core(&req, &root, |_| {}).await {
            Ok(result) => result,
            Err(error) => {
                if let Some(dir) = &evidence {
                    std::fs::create_dir_all(dir).unwrap();
                    std::fs::write(
                        dir.join("r14-crossfade-observed.json"),
                        serde_json::to_vec_pretty(&serde_json::json!({
                            "renderOk": false,
                            "error": error.to_string(),
                            "outputExists": destination.is_file(),
                        }))
                        .unwrap(),
                    )
                    .unwrap();
                }
                let _ = std::fs::remove_dir_all(&root);
                panic!("R14 crossfade render failed: {error}");
            }
        };
        assert!(destination.is_file(), "R14 output was not written");
        assert!(
            result.size_bytes > 10_000,
            "R14 output is empty: {}",
            result.size_bytes
        );
        let probe = ffprobe_info(&destination);
        let duration: f64 = probe["format"]["duration"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let sample = |at: &str| rgb_at_from_mp4(&destination, at, 320, 180);
        let red_only = sample("1.0");
        let mid = sample("3.0");
        let late = sample("5.0");
        let blue_only = sample("7.0");
        let expected_mid = [
            ((u16::from(red_only[0]) + u16::from(blue_only[0])) / 2) as i32,
            ((u16::from(red_only[1]) + u16::from(blue_only[1])) / 2) as i32,
            ((u16::from(red_only[2]) + u16::from(blue_only[2])) / 2) as i32,
        ];
        let decode_ok = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(&destination)
            .args(["-f", "null", "-"])
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
        let graph = std::fs::read_to_string(&result.filter_graph_path).unwrap_or_default();
        let command_dir = Path::new(&result.filter_graph_path).parent().unwrap();
        let frame_grid_fades_match = r14_frame_grid_fades_match_preview(&graph, command_dir);
        let observed = serde_json::json!({
            "renderOk": true,
            "crossfade": crossfade,
            "durationSec": result.duration_sec,
            "ffprobeDuration": duration,
            "frameGridFadesMatchPreview": frame_grid_fades_match,
            "previewAlpha": {
                "redAt3": 1.0,
                "blueAt3": 0.5,
                "redAt5": 0.5,
                "blueAt5": 1.0
            },
            "samples": [
                {"at": "1.0", "role": "red-only", "rgb": red_only},
                {"at": "3.0", "role": "mid-overlap", "rgb": mid},
                {"at": "5.0", "role": "late-overlap", "rgb": late},
                {"at": "7.0", "role": "blue-only", "rgb": blue_only}
            ],
            "expectedMid": expected_mid,
            "decodeOk": decode_ok
        });
        println!("R14 OBSERVED {observed}");
        if let Some(dir) = &evidence {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(
                dir.join("r14-crossfade-project.json"),
                serde_json::to_vec_pretty(&project).unwrap(),
            )
            .unwrap();
            std::fs::write(
                dir.join("r14-crossfade-observed.json"),
                serde_json::to_vec_pretty(&observed).unwrap(),
            )
            .unwrap();
            std::fs::write(
                dir.join("r14-crossfade-ffprobe.json"),
                serde_json::to_vec_pretty(&probe).unwrap(),
            )
            .unwrap();
            std::fs::write(dir.join("r14-crossfade-filter.txt"), &graph).unwrap();
            let _ = std::fs::copy(&destination, dir.join("r14-crossfade.mp4"));
            std::fs::write(
                dir.join("r14-crossfade-decode.log"),
                format!("decodeOk={decode_ok}\n"),
            )
            .unwrap();
        }

        assert_eq!(
            crossfade, 2.0,
            "export normalization must cap the 4 s overlap at the preview's 2 s crossfade"
        );
        assert!(frame_grid_fades_match,
            "export alpha command files do not match the preview's 2 s ramps:\n{graph}");
        assert!(
            red_only[0] > 200 && red_only[2] < 60,
            "t=1.0 should be the red shot only, got {red_only:?}"
        );
        assert!(
            blue_only[2] > 200 && blue_only[0] < 60,
            "t=7.0 should be the blue shot only, got {blue_only:?}"
        );
        for (channel, expected) in expected_mid.iter().enumerate() {
            assert!(
                (i32::from(mid[channel]) - expected).abs() <= 30,
                "t=3.0 must be the preview's 50/50 mix {expected_mid:?}, got {mid:?}"
            );
        }
        for (channel, expected) in blue_only.iter().enumerate() {
            assert!(
                (i32::from(late[channel]) - i32::from(*expected)).abs() <= 25,
                "t=5.0 must show the fully opaque second shot {blue_only:?}, got {late:?}"
            );
        }
        assert!(decode_ok, "full decode of the R14 output failed");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn r15_wide_background_blur_export_evidence() {
        let root = scratch_dir("r15-wide-blur");
        let fixtures = root.join("fixtures");
        std::fs::create_dir_all(&fixtures).unwrap();
        let red_png = fixtures.join("r15-red.png");
        ensure_solid_png(&red_png, "0xFF0000", 640, 360);
        let imported = import_media_in(
            &root,
            &[red_png.to_string_lossy().into_owned()],
        )
        .await
        .unwrap()
        .assets;
        let red = asset_by_name(&imported, "r15-red.png");

        // R15: a 16:9 project with the per-clip blur toggle enabled and a
        // half-scale foreground. The editor preview must show the 0.82-alpha
        // blurred backdrop here, exactly as the exporter does; the control with
        // the flag off exposes the dark canvas instead.
        let mut blurred_project = base_project("r15-wide-blur", 640, 360, 15);
        blurred_project.assets = imported.clone();
        let mut clip = image_clip("r15-wide", &red.id, 0.0, 2.0);
        clip.scale = 0.5;
        clip.fit = StudioFit::Contain;
        clip.background_blur = true;
        blurred_project.tracks = vec![StudioTrack {
            id: "t-video".into(),
            kind: StudioTrackKind::Video,
            name: "Video 1".into(),
            clips: vec![clip],
            ..StudioTrack::default()
        }];
        normalize_project(&mut blurred_project);
        let mut control_project = blurred_project.clone();
        control_project.tracks[0].clips[0].background_blur = false;

        let evidence = std::env::var_os("FULLMOON_R15_EVIDENCE").map(PathBuf::from);
        let output_dir = root.join("output");
        std::fs::create_dir_all(&output_dir).unwrap();

        let render_one = |project: &StudioProject, name: &str| {
            let destination = output_dir.join(format!("r15-{name}.mp4"));
            let _ = std::fs::remove_file(&destination);
            let req = StudioRenderRequest {
                project: project.clone(),
                preset: "local".into(),
                codec: StudioCodec::H264,
                width: 640,
                height: 360,
                fps: 15,
                cap_mb: None,
                bitrate_kbps: 2000,
                destination: Some(destination.to_string_lossy().into_owned()),
            };
            (req, destination)
        };

        let (blur_req, blur_destination) = render_one(&blurred_project, "wide-blur");
        let blurred = match render_core(&blur_req, &root, |_| {}).await {
            Ok(result) => result,
            Err(error) => {
                if let Some(dir) = &evidence {
                    std::fs::create_dir_all(dir).unwrap();
                    std::fs::write(
                        dir.join("r15-export-observed.json"),
                        serde_json::to_vec_pretty(&serde_json::json!({
                            "renderOk": false,
                            "error": error.to_string(),
                            "outputExists": blur_destination.is_file(),
                        }))
                        .unwrap(),
                    )
                    .unwrap();
                }
                let _ = std::fs::remove_dir_all(&root);
                panic!("R15 wide blur render failed: {error}");
            }
        };
        assert!(blur_destination.is_file(), "R15 wide blur output was not written");
        assert!(blurred.size_bytes > 1_000, "R15 wide blur output is empty");

        let (control_req, control_destination) = render_one(&control_project, "wide-control");
        let control = render_core(&control_req, &root, |_| {})
            .await
            .expect("R15 wide control render failed");
        assert!(control_destination.is_file(), "R15 wide control output was not written");

        let blur_probe = ffprobe_info(&blur_destination);
        let control_probe = ffprobe_info(&control_destination);
        let blur_video = blur_probe["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stream| stream["codec_type"] == "video")
            .expect("blur output has no video stream");
        assert_eq!(blur_video["codec_name"], "h264");
        assert_eq!(blur_video["width"], 640);
        assert_eq!(blur_video["height"], 360);
        let blur_duration: f64 = blur_probe["format"]["duration"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            (blur_duration - 2.0).abs() < 0.3,
            "unexpected R15 blur duration {blur_duration}"
        );
        assert_eq!(control_probe["streams"][0]["width"], 640);

        let blur_graph = std::fs::read_to_string(&blurred.filter_graph_path).unwrap_or_default();
        let control_graph = std::fs::read_to_string(&control.filter_graph_path).unwrap_or_default();
        let blur_chain = "scale=742:418:force_original_aspect_ratio=increase,crop=640:360,boxblur=8:2,eq=saturation=1.15,format=rgba,colorchannelmixer=aa=0.8200";
        assert!(
            blur_graph.contains(blur_chain),
            "16:9 export must use the same blurred backdrop as preview:\n{blur_graph}"
        );
        assert!(
            !control_graph.contains("boxblur="),
            "backgroundBlur=false control must not emit a blur layer:\n{control_graph}"
        );

        let sample = |path: &Path, x: u32, y: u32| rgb_at_from_mp4(path, "0.8", x, y);
        let blur_corner = sample(&blur_destination, 8, 8);
        let blur_center = sample(&blur_destination, 320, 180);
        let control_corner = sample(&control_destination, 8, 8);
        let control_center = sample(&control_destination, 320, 180);

        let blur_decode = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(&blur_destination)
            .args(["-f", "null", "-"])
            .output()
            .expect("R15 blur full decode failed to start");
        let control_decode = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(&control_destination)
            .args(["-f", "null", "-"])
            .output()
            .expect("R15 control full decode failed to start");

        let observed = serde_json::json!({
            "test": "R15 16:9 widget background blur export evidence",
            "aspect": blurred_project.aspect,
            "canvas": "640x360",
            "backgroundBlur": blurred_project.tracks[0].clips[0].background_blur,
            "controlBackgroundBlur": control_project.tracks[0].clips[0].background_blur,
            "blurGraphHasBoxblur": blur_graph.contains("boxblur=8:2"),
            "blurGraphHasFullChain": blur_graph.contains(blur_chain),
            "controlGraphHasBoxblur": control_graph.contains("boxblur="),
            "blurCornerRgb": blur_corner,
            "blurCenterRgb": blur_center,
            "controlCornerRgb": control_corner,
            "controlCenterRgb": control_center,
            "blurDecodeOk": blur_decode.status.success(),
            "controlDecodeOk": control_decode.status.success(),
            "durationSec": blurred.duration_sec,
            "ffprobeDuration": blur_duration,
            "blurOutputSha256": sha256_file(&blur_destination),
            "controlOutputSha256": sha256_file(&control_destination),
        });
        println!("R15 OBSERVED {observed}");

        if let Some(dir) = &evidence {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(
                dir.join("r15-wide-blur-project.json"),
                serde_json::to_vec_pretty(&blurred_project).unwrap(),
            )
            .unwrap();
            std::fs::write(
                dir.join("r15-wide-control-project.json"),
                serde_json::to_vec_pretty(&control_project).unwrap(),
            )
            .unwrap();
            std::fs::write(
                dir.join("r15-export-observed.json"),
                serde_json::to_vec_pretty(&observed).unwrap(),
            )
            .unwrap();
            std::fs::write(
                dir.join("r15-wide-blur-ffprobe.json"),
                serde_json::to_vec_pretty(&blur_probe).unwrap(),
            )
            .unwrap();
            std::fs::write(dir.join("r15-wide-blur-filter.txt"), &blur_graph).unwrap();
            std::fs::write(dir.join("r15-wide-control-filter.txt"), &control_graph).unwrap();
            let _ = std::fs::copy(&blur_destination, dir.join("r15-wide-blur.mp4"));
            let _ = std::fs::copy(&control_destination, dir.join("r15-wide-control.mp4"));
            std::fs::write(
                dir.join("r15-wide-blur-decode.log"),
                format!(
                    "exit={:?}\nstderr={}\n",
                    blur_decode.status.code(),
                    String::from_utf8_lossy(&blur_decode.stderr),
                ),
            )
            .unwrap();
            std::fs::write(
                dir.join("r15-wide-control-decode.log"),
                format!(
                    "exit={:?}\nstderr={}\n",
                    control_decode.status.code(),
                    String::from_utf8_lossy(&control_decode.stderr),
                ),
            )
            .unwrap();
        }

        assert!(
            blur_decode.status.success(),
            "full decode of the R15 blur output failed: {}",
            String::from_utf8_lossy(&blur_decode.stderr)
        );
        assert!(
            control_decode.status.success(),
            "full decode of the R15 control output failed: {}",
            String::from_utf8_lossy(&control_decode.stderr)
        );
        assert!(
            blur_corner[0] > 180 && blur_corner[1] < 50 && blur_corner[2] < 50,
            "wide blur export must paint the red 0.82-alpha backdrop at the corner, got {blur_corner:?}"
        );
        assert!(
            blur_center[0] > 220,
            "foreground red must remain opaque at center, got {blur_center:?}"
        );
        assert!(
            control_corner.iter().all(|channel| *channel < 50),
            "backgroundBlur=false control must expose the dark canvas at the corner, got {control_corner:?}"
        );
        assert!(
            control_center[0] > 220,
            "control foreground red must remain opaque at center, got {control_center:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

}
