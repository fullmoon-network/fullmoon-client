/** Fullmoon Clip Studio — scene/project contract shared by the editor,
 *  persistence layer, pure model and the native render request. */

export type StudioTrackKind = "video" | "overlay" | "text" | "sticker" | "audio";
export type StudioAspect = "16:9" | "9:16";
export type StudioAssetKind = "video" | "image" | "audio";
export type StudioClipKind = "media" | "image" | "audio" | "text" | "sticker";
export type StudioEasing = "linear" | "ease-in-out";
export type StudioBlend = "normal" | "screen" | "multiply" | "overlay" | "lighten";
export type StudioFit = "contain" | "cover";
export type StudioColorPreset = "none" | "warm" | "cool" | "vivid" | "mono" | "cinematic";
export type StudioTransition = "none" | "fade" | "dissolve" | "slide" | "zoom" | "wipe";
export type StudioCodec = "h264" | "hevc" | "av1";
export type StudioEffect =
  | { type: "speed"; speed: number }
  | { type: "freeze"; seconds: number }
  | { type: "color"; preset: StudioColorPreset }
  | { type: "transition"; preset: StudioTransition }
  | { type: "pip" }
  | { type: "shorts-blur"; enabled: boolean }
  | { type: "blend"; blend: StudioBlend }
  | { type: "chroma"; enabled: boolean }
  | { type: "normalize"; enabled: boolean }
  | { type: "ducking"; enabled: boolean };

export type StudioExportPresetId =
  | "local"
  | "youtube-1080p60"
  | "youtube-4k60"
  | "shorts-9x16"
  | "discord-8mb"
  | "discord-25mb"
  | "clip-sns";

export interface StudioAsset {
  id: string;
  name: string;
  kind: StudioAssetKind;
  /** Absolute local path for imported media, or a stable pseudo path for a clip. */
  path: string;
  /** Clip-library id when the asset came from the saved-clip index. */
  sourceClipId?: string | null;
  /** Transient browser preview URL (blob: in mock mode). Never required for render. */
  url?: string;
  durationSec: number;
  width: number;
  height: number;
  fps: number;
  hasAudio: boolean;
  /** Channels of the first audio stream (ffprobe `channels`); 0/undefined when unknown. */
  channels?: number;
  sizeBytes: number;
  missing?: boolean;
}

/** Per-file reason a media-bin path was skipped instead of failing the batch. */
export type StudioMediaRejectReason = "missing" | "not-a-file" | "unsupported" | "empty" | "unreadable";

export interface StudioMediaRejection {
  name: string;
  path: string;
  reason: StudioMediaRejectReason;
}

/** Result of importing a batch of files: valid assets plus per-file rejects. */
export interface StudioMediaImportResult {
  assets: StudioAsset[];
  rejected: StudioMediaRejection[];
}

export interface StudioChromaKey {
  enabled: boolean;
  color: string;
  similarity: number;
  blend: number;
}

export interface StudioText {
  content: string;
  fontSize: number;
  color: string;
  background: string;
  bold: boolean;
  align: "left" | "center" | "right";
}

export interface StudioSticker {
  glyph: string;
  size: number;
  color: string;
  background: string;
}

export interface StudioKeyframe {
  id: string;
  /** Seconds from the beginning of the clip. */
  at: number;
  posX: number;
  posY: number;
  scale: number;
  rotation: number;
  opacity: number;
  /** Easing used from this keyframe to the next one. */
  easing: StudioEasing;
}

export interface StudioClip {
  id: string;
  kind: StudioClipKind;
  assetId: string | null;
  name: string;
  start: number;
  duration: number;
  sourceStart: number;
  sourceSpan: number;
  speed: number;
  /** Seconds of the final frame held after the active source span. */
  freeze: number;
  volume: number;
  fadeIn: number;
  fadeOut: number;
  normalize: boolean;
  ducking: boolean;
  scale: number;
  rotation: number;
  posX: number;
  posY: number;
  opacity: number;
  keyframes: StudioKeyframe[];
  chromaKey: StudioChromaKey;
  blend: StudioBlend;
  fit: StudioFit;
  colorPreset: StudioColorPreset;
  transition: StudioTransition;
  transitionDuration: number;
  /** Derived overlap with the next clip on the same track (auto crossfade). */
  crossfade: number;
  backgroundBlur: boolean;
  text?: StudioText;
  sticker?: StudioSticker;
}

export interface StudioTrack {
  id: string;
  kind: StudioTrackKind;
  name: string;
  locked: boolean;
  muted: boolean;
  solo: boolean;
  clips: StudioClip[];
}

export interface StudioMarker {
  id: string;
  time: number;
  label: string;
  kind: string;
}

export interface StudioProject {
  version: number;
  id: string;
  name: string;
  sourceClipId: string | null;
  createdAt: string;
  updatedAt: string;
  width: number;
  height: number;
  fps: number;
  aspect: StudioAspect;
  lowSpec: boolean;
  snap: boolean;
  autoCrossfade: boolean;
  assets: StudioAsset[];
  tracks: StudioTrack[];
  markers: StudioMarker[];
}

export interface StudioProjectSummary {
  id: string;
  name: string;
  updatedAt: string;
  sourceClipId: string | null;
  trackCount: number;
  clipCount: number;
  sizeBytes: number;
}

export interface StudioProxy {
  path: string;
  url?: string;
  height: 480 | 720;
  cached: boolean;
}

export interface StudioPeaks {
  assetId: string;
  durationSec: number;
  sampleRate: number;
  buckets: number[];
  /** Full-bandwidth mono peak shared by preview normalize and FFmpeg export. */
  peak?: number;
  /** Audio stream channel count; backfills legacy assets saved before the field. */
  channels?: number;
  cached: boolean;
}

export interface StudioExportPreset {
  id: StudioExportPresetId;
  width: number;
  height: number;
  fps: number;
  aspect: StudioAspect;
  codec: StudioCodec;
  /** 0 means no file-size ceiling (bitrate/CRF driven). */
  capMb: 0 | 8 | 25 | 300;
  bitrateKbps: number;
  backgroundBlur: boolean;
  target: "local" | "library" | "sns";
}

export interface StudioRenderRequest {
  project: StudioProject;
  preset: StudioExportPresetId;
  codec: StudioCodec;
  width: number;
  height: number;
  fps: number;
  capMb: number | null;
  bitrateKbps: number;
  /** Absolute .mp4 destination from the native save dialog, or null for the clip library. */
  destination: string | null;
}

export interface StudioRenderedClip {
  events?: { kind: string; offsetS: number }[];
  /** which game the library row names — a Studio render is filed under Minecraft */
  game: "minecraft" | "pubg";
  clipStartUtc?: string | null;
  replay?: {
    map: string | null;
    gameMode: string | null;
    kills: number | null;
    rank: number | null;
    totalPlayers: number | null;
    matchId: string | null;
    startedAtUtc: string | null;
  } | null;
  id: string;
  path: string;
  thumbnailPath: string | null;
  createdAt: string;
  durationSec: number | null;
  sizeBytes: number;
}

export interface StudioRenderResult {
  projectId: string;
  clip: StudioRenderedClip | null;
  outputPath: string | null;
  sizeBytes: number;
  durationSec: number;
  width: number;
  height: number;
  fps: number;
  codec: StudioCodec;
  encoder: string;
  gpu: boolean;
  passes: number;
  filterGraphPath: string;
  audioTrim: number;
  simulated?: boolean;
}

export interface StudioPreviewTrimRequest {
  project: StudioProject;
  capped: boolean;
}

/** Post-limiter delivery trim the preview should apply to match the AAC master. */
export interface StudioPreviewTrimResult {
  audioTrim: number;
  capped: boolean;
  hasAudio: boolean;
  probed: boolean;
  simulated?: boolean;
}

export interface StudioTransform {
  posX: number;
  posY: number;
  scale: number;
  rotation: number;
  opacity: number;
}

export interface StudioHistory<T> {
  past: T[];
  present: T;
  future: T[];
}

export interface StudioVirtualRows {
  start: number;
  end: number;
  rendered: number;
  total: number;
}
