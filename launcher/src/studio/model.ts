/* Pure, deterministic editor model. Every mutation returns a fresh project so
 * the UI can keep a bounded undo/redo history and the core can persist plain JSON. */
import type {
  StudioAsset,
  StudioBlend,
  StudioClip,
  StudioChromaKey,
  StudioClipKind,
  StudioCodec,
  StudioColorPreset,
  StudioEasing,
  StudioEffect,
  StudioExportPreset,
  StudioExportPresetId,
  StudioFit,
  StudioHistory,
  StudioKeyframe,
  StudioMarker,
  StudioPeaks,
  StudioProject,
  StudioRenderRequest,
  StudioSticker,
  StudioText,
  StudioTrack,
  StudioTrackKind,
  StudioTransform,
  StudioTransition,
} from "./types.ts";
import {
  CHROMA_KEY_DEFAULT_BLEND,
  CHROMA_KEY_DEFAULT_SIMILARITY,
  normalizeChromaColor,
} from "./chroma.ts";

export const MIN_CLIP_SEC = 0.1;
export const MIN_SPEED = 0.25;
export const MAX_SPEED = 4;
/** Inspector and normalized-project contract: tail freeze holds never exceed this. */
export const MAX_FREEZE = 10;
export const HISTORY_LIMIT = 80;
export const PROJECT_VERSION = 1 as const;
/** Keyframes closer than 1 ms are the same edit point. Keeping two would make
 *  the preview pick one and the FFmpeg expression builder collapse the span. */
export const KEYFRAME_TIME_EPSILON = 0.001;
/** Shared with Rust `MAX_KEYFRAMES_PER_CLIP`. Both the editor preview and the
 *  FFmpeg exporter keep the same first 256 chronological keyframes after
 *  sorting and dedupe; the Inspector disables adding a 257th keyframe. */
export const MAX_KEYFRAMES_PER_CLIP = 256;
/** Shared with Rust `MAX_AUTO_CROSSFADE`: overlap crossfades never exceed this. */
export const MAX_AUTO_CROSSFADE = 2;

export const TRACK_KINDS: StudioTrackKind[] = [
  "video",
  "overlay",
  "text",
  "sticker",
  "audio",
];

export const SPEED_PRESETS = [0.25, 0.5, 1, 1.5, 2, 4] as const;

/** Enum vocabulary mirrored by Rust `StudioBlend` / `StudioTransition` (serde
 *  `lowercase`) and the Inspector dropdowns. `normalizeProject()` clamps legacy
 *  or hand-edited values onto these lists so preview and FFmpeg never disagree. */
export const STUDIO_BLENDS: StudioBlend[] = ["normal", "screen", "multiply", "overlay", "lighten"];
export const STUDIO_TRANSITIONS: StudioTransition[] = ["none", "fade", "dissolve", "slide", "zoom", "wipe"];

export const COLOR_PRESETS: Array<{
  id: StudioColorPreset;
  filter: string;
  contrast: number;
  saturation: number;
  brightness: number;
}> = [
  { id: "none", filter: "none", contrast: 1, saturation: 1, brightness: 0 },
  { id: "warm", filter: "sepia(.18) saturate(1.16) contrast(1.04)", contrast: 1.04, saturation: 1.16, brightness: 0.025 },
  { id: "cool", filter: "saturate(.92) hue-rotate(8deg) contrast(1.06)", contrast: 1.06, saturation: 0.92, brightness: -0.01 },
  { id: "vivid", filter: "saturate(1.45) contrast(1.12)", contrast: 1.12, saturation: 1.45, brightness: 0.01 },
  { id: "mono", filter: "grayscale(1) contrast(1.12)", contrast: 1.12, saturation: 0, brightness: 0 },
  { id: "cinematic", filter: "contrast(1.16) saturate(.84) sepia(.10)", contrast: 1.16, saturation: 0.84, brightness: -0.018 },
];

export const CAPTION_PRESETS = [
  { id: "caption-bottom", fontSize: 42, color: "#FFFFFF", background: "#0B101FE0", bold: true, align: "center" as const },
  { id: "caption-pop", fontSize: 54, color: "#F5D06E", background: "#0B101FCC", bold: true, align: "center" as const },
  { id: "caption-minimal", fontSize: 34, color: "#FFFFFF", background: "#00000000", bold: false, align: "center" as const },
  { id: "caption-ticker", fontSize: 30, color: "#0B101F", background: "#F5D06EF2", bold: true, align: "left" as const },
];

export const STICKER_PRESETS = ["★", "♥", "⚡", "✦", "✓", "!"];
export const STICKER_COLORS = ["#F5D06E", "#FF6B7A", "#65D6C4", "#FFFFFF", "#7DA7FF"];

export const EXPORT_PRESETS: StudioExportPreset[] = [
  {
    id: "local",
    width: 1920,
    height: 1080,
    fps: 60,
    aspect: "16:9",
    codec: "h264",
    capMb: 0,
    bitrateKbps: 12_000,
    backgroundBlur: false,
    target: "local",
  },
  {
    id: "youtube-1080p60",
    width: 1920,
    height: 1080,
    fps: 60,
    aspect: "16:9",
    codec: "h264",
    capMb: 0,
    bitrateKbps: 12_000,
    backgroundBlur: false,
    target: "local",
  },
  {
    id: "youtube-4k60",
    width: 3840,
    height: 2160,
    fps: 60,
    aspect: "16:9",
    codec: "h264",
    capMb: 0,
    bitrateKbps: 40_000,
    backgroundBlur: false,
    target: "local",
  },
  {
    id: "shorts-9x16",
    width: 1080,
    height: 1920,
    fps: 60,
    aspect: "9:16",
    codec: "h264",
    capMb: 0,
    bitrateKbps: 10_000,
    backgroundBlur: true,
    target: "local",
  },
  {
    id: "discord-8mb",
    width: 1280,
    height: 720,
    fps: 30,
    aspect: "16:9",
    codec: "h264",
    capMb: 8,
    bitrateKbps: 4_000,
    backgroundBlur: false,
    target: "local",
  },
  {
    id: "discord-25mb",
    width: 1920,
    height: 1080,
    fps: 30,
    aspect: "16:9",
    codec: "h264",
    capMb: 25,
    bitrateKbps: 10_000,
    backgroundBlur: false,
    target: "local",
  },
  {
    id: "clip-sns",
    width: 1280,
    height: 720,
    fps: 60,
    aspect: "16:9",
    codec: "h264",
    capMb: 300,
    bitrateKbps: 12_000,
    backgroundBlur: false,
    target: "sns",
  },
];

export function uid(prefix: string): string {
  const raw =
    typeof globalThis.crypto?.randomUUID === "function"
      ? globalThis.crypto.randomUUID().replaceAll("-", "").slice(0, 16)
      : `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 10)}`;
  return `${prefix}-${raw}`;
}

export function nowIso(): string {
  return new Date().toISOString();
}

export function clamp(value: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, value));
}

/** Caption/sticker colors are CSS hex (6-digit solid or 8-digit alpha) from
 *  color inputs, presets and imported project JSON. Missing or malformed
 *  strings would crash baseHex() in the inspector or paint an invalid style. */
function normalizeClipHex(value: unknown, fallback: string): string {
  const raw = (typeof value === "string" ? value : "").trim().replace(/^#/, "");
  const expanded = /^[0-9a-fA-F]{3,4}$/.test(raw)
    ? raw.split("").map((ch) => ch + ch).join("")
    : raw;
  return /^[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$/.test(expanded)
    ? `#${expanded.toUpperCase()}`
    : fallback;
}

export function cloneProject<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

/** True when a mutator produced the same document as it was given, apart from
 *  the `updatedAt` stamp. Effect/keyframe edits call this so that a value that
 *  did not actually change (re-clicking the active speed preset, sending the
 *  current chroma/ducking setting, re-applying the same keyframe value or
 *  removing a keyframe id that is not there) hands the original project back.
 *  Otherwise the screen would push a duplicate snapshot: the first Undo would
 *  restore an identical document (and wipe the Redo future) for no reason. */
function documentUnchanged(before: StudioProject, after: StudioProject): boolean {
  if (after === before) return true;
  return JSON.stringify({ ...after, updatedAt: before.updatedAt }) === JSON.stringify(before);
}

export function blankClip(patch: Partial<StudioClip> = {}): StudioClip {
  return {
    id: uid("clip"),
    kind: "media",
    assetId: null,
    name: "Clip",
    start: 0,
    duration: 5,
    sourceStart: 0,
    sourceSpan: 5,
    speed: 1,
    freeze: 0,
    volume: 1,
    fadeIn: 0,
    fadeOut: 0,
    normalize: false,
    ducking: false,
    scale: 1,
    rotation: 0,
    posX: 0,
    posY: 0,
    opacity: 1,
    keyframes: [],
    chromaKey: {
      enabled: false,
      color: "#00FF00",
      similarity: CHROMA_KEY_DEFAULT_SIMILARITY,
      blend: CHROMA_KEY_DEFAULT_BLEND,
    },
    blend: "normal",
    fit: "contain",
    colorPreset: "none",
    transition: "none",
    transitionDuration: 0.35,
    crossfade: 0,
    backgroundBlur: false,
    ...patch,
  };
}

/* Captions are pre-wrapped with the same deterministic widths in the preview
 * and the Rust/FFmpeg text file. Counting em-widths in thousandths keeps the
 * line breaks independent of whether the browser uses Pretendard or the
 * exporter falls back to Noto Sans CJK. Each bucket is measured against the
 * widest advance across Pretendard Regular/SemiBold/ExtraBold (CSS weight 700
 * resolves to ExtraBold) and Noto Sans CJK so every line stays inside the
 * 82% * 1920 safe-area budget after 0.24em box padding. */
export const CAPTION_MAX_WIDTH_RATIO = 0.82;
export const CAPTION_HORIZONTAL_PADDING_MILLI = 480;
const CAPTION_LINE_BUDGET_MILLI = 1_574_400; // 0.82 * 1920 * 1000

function isCjkOrEmoji(ch: string): boolean {
  const cp = ch.codePointAt(0) ?? 0;
  return (
    (cp >= 0x1100 && cp <= 0x11ff) ||
    (cp >= 0x2e80 && cp <= 0xa4cf) ||
    (cp >= 0xac00 && cp <= 0xd7af) ||
    (cp >= 0xf900 && cp <= 0xfaff) ||
    (cp >= 0xfe30 && cp <= 0xfe4f) ||
    (cp >= 0xff00 && cp <= 0xffef) ||
    (cp >= 0x20000 && cp <= 0x3fffd) ||
    (cp >= 0x2600 && cp <= 0x27bf) ||
    (cp >= 0x1f000 && cp <= 0x1faff)
  );
}

function captionCharWidthMilli(ch: string): number {
  const cp = ch.codePointAt(0) ?? 0;
  if (/\p{White_Space}/u.test(ch)) return 350;
  if (isCjkOrEmoji(ch)) {
    return cp >= 0x2600 && cp <= 0x27bf || cp >= 0x1f000 && cp <= 0x1faff ? 1200 : 1040;
  }
  // Measured maxima: W 1.027em, % 0.992em, M/m/@/& <= 0.895em,
  // A-Z <= 0.763em, a-z/0-9 <= 0.682em, narrow <= 0.403em, other ASCII
  // <= 0.662em (Noto "1" is 0.521em and "J" 0.558em, so they belong to the
  // digit/uppercase buckets rather than the narrow bucket).
  if (ch === "W" || ch === "%") return 1060;
  if ("Mmw@#&".includes(ch)) return 920;
  if ("iIljtfr|.,:;'!".includes(ch)) return 440;
  if (ch >= "A" && ch <= "Z") return 800;
  if (/[a-z0-9]/.test(ch)) return 720;
  if (cp < 128) return 700;
  return 920;
}

function captionMaxLineMilli(fontSize: number): number {
  const size = Number.isFinite(fontSize) ? Math.max(1, fontSize) : 42;
  return Math.max(2000, Math.floor(CAPTION_LINE_BUDGET_MILLI / size) - CAPTION_HORIZONTAL_PADDING_MILLI);
}

/** Emoji grapheme clusters: ZWJ families, skin-tone modifiers, variation
 *  selectors, tag sequences, keycaps and regional-indicator flags must be
 *  measured and wrapped as one unit so a break never splits a glyph and a
 *  family emoji counts as one emoji instead of 4 emoji + 3 ZWJ widths. */
function captionIsEmojiCp(cp: number): boolean {
  return (cp >= 0x2600 && cp <= 0x27bf) || (cp >= 0x1f000 && cp <= 0x1faff);
}

function captionIsRegionalIndicator(cp: number): boolean {
  return cp >= 0x1f1e6 && cp <= 0x1f1ff;
}

function captionIsKeycapBase(cp: number): boolean {
  return (cp >= 0x30 && cp <= 0x39) || cp === 0x23 || cp === 0x2a;
}

function captionIsClusterStart(ch: string): boolean {
  const cp = ch.codePointAt(0) ?? 0;
  return captionIsEmojiCp(cp) || captionIsKeycapBase(cp);
}

/** Exclusive end index of the cluster starting at `start` in code points. */
function captionClusterEnd(chars: string[], start: number): number {
  const cp = chars[start].codePointAt(0) ?? 0;
  if (
    captionIsKeycapBase(cp) &&
    start + 2 < chars.length &&
    (chars[start + 1].codePointAt(0) ?? 0) === 0xfe0f &&
    (chars[start + 2].codePointAt(0) ?? 0) === 0x20e3
  ) {
    return start + 3;
  }
  if (!captionIsEmojiCp(cp)) return start + 1;
  let i = start + 1;
  if (
    captionIsRegionalIndicator(cp) &&
    i < chars.length &&
    captionIsRegionalIndicator(chars[i].codePointAt(0) ?? 0)
  ) {
    return i + 1;
  }
  while (i < chars.length) {
    const next = chars[i].codePointAt(0) ?? 0;
    if (
      next === 0xfe0e ||
      next === 0xfe0f ||
      (next >= 0x1f3fb && next <= 0x1f3ff) ||
      next === 0x20e3 ||
      (next >= 0xe0020 && next <= 0xe007f)
    ) {
      i++;
      continue;
    }
    if (next === 0x200d && i + 1 < chars.length && captionIsEmojiCp(chars[i + 1].codePointAt(0) ?? 0)) {
      i += 2;
      continue;
    }
    break;
  }
  return i;
}

function captionClusterWidthMilli(chars: string[], start: number, end: number): number {
  return end - start === 1 ? captionCharWidthMilli(chars[start]) : 1200;
}

function captionRangeWidthMilli(chars: string[]): number {
  let width = 0;
  for (let i = 0; i < chars.length; ) {
    const end = captionClusterEnd(chars, i);
    width += captionClusterWidthMilli(chars, i, end);
    i = end;
  }
  return width;
}

export function wrapCaptionText(content: string, fontSize: number): string {
  const maxWidth = captionMaxLineMilli(fontSize);
  const paragraphs = content.replace(/\r\n?/g, "\n").split("\n");
  const wrapped: string[] = [];

  const appendLiteral = (atom: string, line: { text: string; width: number }) => {
    const atomChars = Array.from(atom);
    for (let k = 0; k < atomChars.length; ) {
      const end = captionClusterEnd(atomChars, k);
      const segment = atomChars.slice(k, end).join("");
      const width = captionClusterWidthMilli(atomChars, k, end);
      if (line.text.length > 0 && line.width + width > maxWidth) {
        wrapped.push(line.text);
        line.text = "";
        line.width = 0;
      }
      line.text += segment;
      line.width += width;
      k = end;
    }
  };

  for (const paragraph of paragraphs) {
    const chars = Array.from(paragraph);
    const line = { text: "", width: 0 };
    let pending = "";
    let pendingWidth = 0;
    let i = 0;
    while (i < chars.length) {
      const ch = chars[i];
      if (/\p{White_Space}/u.test(ch)) {
        pending += ch;
        pendingWidth += captionCharWidthMilli(ch);
        i++;
        continue;
      }
      let atom = "";
      if (captionIsClusterStart(ch)) {
        const end = captionClusterEnd(chars, i);
        atom = chars.slice(i, end).join("");
        i = end;
      } else if (isCjkOrEmoji(ch)) {
        atom = ch;
        i++;
      } else {
        while (i < chars.length && !/\p{White_Space}/u.test(chars[i]) && !isCjkOrEmoji(chars[i])) {
          atom += chars[i++];
        }
      }
      const atomWidth = captionRangeWidthMilli(Array.from(atom));

      if (line.text.length === 0) {
        if (pendingWidth > 0) {
          if (pendingWidth + atomWidth <= maxWidth) {
            line.text += pending;
            line.width = pendingWidth;
          }
          pending = "";
          pendingWidth = 0;
        }
        if (line.width + atomWidth <= maxWidth) {
          line.text += atom;
          line.width += atomWidth;
        } else {
          appendLiteral(atom, line);
        }
      } else if (line.width + pendingWidth + atomWidth <= maxWidth) {
        line.text += pending + atom;
        line.width += pendingWidth + atomWidth;
        pending = "";
        pendingWidth = 0;
      } else {
        wrapped.push(line.text);
        line.text = "";
        line.width = 0;
        pending = "";
        pendingWidth = 0;
        if (atomWidth <= maxWidth) {
          line.text = atom;
          line.width = atomWidth;
        } else {
          appendLiteral(atom, line);
        }
      }
    }
    if (pendingWidth > 0 && line.width + pendingWidth <= maxWidth) {
      line.text += pending;
    }
    wrapped.push(line.text);
  }
  return wrapped.join("\n");
}

export function makeTrack(kind: StudioTrackKind, name?: string): StudioTrack {
  const defaults: Record<StudioTrackKind, string> = {
    video: "Video",
    overlay: "Overlay",
    text: "Text",
    sticker: "Stickers",
    audio: "Audio",
  };
  return {
    id: uid("track"),
    kind,
    name: name ?? defaults[kind],
    locked: false,
    muted: false,
    solo: false,
    clips: [],
  };
}

export function assetKindForMime(name: string, mime = ""): StudioAsset["kind"] | null {
  const ext = name.toLowerCase().split(".").pop() ?? "";
  if (["mp4", "mov", "mkv", "webm", "m4v"].includes(ext) || mime.startsWith("video/")) return "video";
  if (["png", "jpg", "jpeg", "webp", "gif", "bmp"].includes(ext) || mime.startsWith("image/")) return "image";
  if (["mp3", "wav", "ogg", "oga", "m4a", "aac", "flac"].includes(ext) || mime.startsWith("audio/")) return "audio";
  return null;
}

export function mediaClipFromAsset(
  asset: StudioAsset,
  trackKind: StudioTrackKind,
  start: number,
  id?: string,
): StudioClip {
  const visualKind: StudioClipKind =
    asset.kind === "audio" || trackKind === "audio"
      ? "audio"
      : asset.kind === "image"
        ? "image"
        : "media";
  const sourceDuration =
    asset.kind === "image"
      ? 5
      : Math.max(MIN_CLIP_SEC, Number.isFinite(asset.durationSec) ? asset.durationSec : 5);
  const span = visualKind === "audio" || visualKind === "media" ? sourceDuration : 0;
  return blankClip({
    id: id ?? uid("clip"),
    kind: visualKind,
    assetId: asset.id,
    name: asset.name,
    start: Math.max(0, start),
    duration: asset.kind === "image" ? 5 : sourceDuration,
    sourceStart: 0,
    sourceSpan: span,
    volume: visualKind === "audio" || asset.hasAudio ? 1 : 0,
    fit: visualKind === "image" || asset.kind === "video" ? "contain" : "contain",
    keyframes:
      visualKind === "image"
        ? [
            makeKeyframe(0, { scale: 1, posX: 0, posY: 0 }),
            makeKeyframe(5, { scale: 1.06, posX: 0, posY: 0 }),
          ]
        : [],
  });
}

export function makeTextClip(start: number, content = "새 자막을 입력하세요", preset = 0): StudioClip {
  const p = CAPTION_PRESETS[clamp(preset, 0, CAPTION_PRESETS.length - 1)];
  return blankClip({
    kind: "text",
    name: content.slice(0, 28) || "Text",
    start: Math.max(0, start),
    duration: 3,
    sourceSpan: 0,
    volume: 0,
    posY: preset === 0 ? 0.74 : preset === 1 ? 0.5 : preset === 2 ? 0.82 : 0.88,
    text: {
      content,
      fontSize: p.fontSize,
      color: p.color,
      background: p.background,
      bold: p.bold,
      align: p.align,
    },
  });
}

export function makeStickerClip(start: number, glyph = "★", color = "#F5D06E"): StudioClip {
  return blankClip({
    kind: "sticker",
    name: `Sticker ${glyph}`,
    start: Math.max(0, start),
    duration: 2.5,
    sourceSpan: 0,
    volume: 0,
    posX: 0.56,
    posY: -0.5,
    sticker: {
      glyph,
      size: 148,
      color,
      background: "#0B101F99",
    },
  });
}

export function makeKeyframe(at: number, transform: Partial<StudioTransform> = {}): StudioKeyframe {
  return {
    id: uid("kf"),
    at: Math.max(0, at),
    posX: transform.posX ?? 0,
    posY: transform.posY ?? 0,
    scale: transform.scale ?? 1,
    rotation: transform.rotation ?? 0,
    opacity: transform.opacity ?? 1,
    easing: "ease-in-out",
  };
}

export function createBlankProject(name = "Untitled project"): StudioProject {
  const stamp = nowIso();
  return {
    version: PROJECT_VERSION,
    id: uid("project"),
    name,
    sourceClipId: null,
    createdAt: stamp,
    updatedAt: stamp,
    width: 1920,
    height: 1080,
    fps: 60,
    aspect: "16:9",
    lowSpec: false,
    snap: true,
    autoCrossfade: true,
    assets: [],
    tracks: [makeTrack("video", "Video 1"), makeTrack("audio")],
    markers: [],
  };
}

export function createProjectFromClip(
  clip: {
    id: string;
    path: string;
    durationSec: number | null;
    sizeBytes?: number;
    events?: { kind: string; offsetS: number }[];
    createdAt?: string;
  },
  name?: string,
): StudioProject {
  const base = createBlankProject(name ?? "Studio project");
  const sourceDuration = clip.durationSec;
  const duration = Math.max(
    0.5,
    typeof sourceDuration === "number" && Number.isFinite(sourceDuration) ? sourceDuration : 30,
  );
  const asset: StudioAsset = {
    id: `asset-${clip.id}`,
    name: `${clip.id.length > 18 ? `${clip.id.slice(0, 18)}…` : clip.id}.mp4`,
    kind: "video",
    path: clip.path,
    sourceClipId: clip.id,
    durationSec: duration,
    width: 1920,
    height: 1080,
    fps: 60,
    hasAudio: true,
    sizeBytes: clip.sizeBytes ?? 0,
  };
  base.sourceClipId = clip.id;
  base.assets = [asset];
  const videoTrack = makeTrack("video", "Video 1");
  const media = mediaClipFromAsset(asset, "video", 0, `clip-${clip.id}`);
  media.name = clip.id.length > 18 ? `${clip.id.slice(0, 18)}…` : clip.id;
  videoTrack.clips = [media];
  base.tracks = [
    videoTrack,
    makeTrack("overlay", "Overlay 1"),
    makeTrack("text", "Captions"),
    makeTrack("sticker", "Stickers"),
    makeTrack("audio", "Music / SFX"),
  ];
  base.markers = (clip.events ?? []).map((m, i) => ({
    id: `marker-${clip.id}-${i}`,
    time: m.offsetS,
    label: m.kind,
    kind: m.kind,
  }));
  return normalizeProject(base);
}

/** Build a ready-to-edit Studio project from the one-click replay handoff.
 *  A rendered replay video joins both the media bin and the first video lane;
 *  a recording reserves aligned first-/third-person camera lanes and contributes
 *  its highlight markers to the shared timeline until native rendering lands. */
export function createProjectFromReplayHandoff(
  handoff: {
    item: { id: string; name: string; durationMs: number | null; kind?: string };
    mediaBin: { assets: StudioAsset[] };
    markers: StudioMarker[];
  },
  labels?: { firstPerson?: string; thirdPerson?: string },
): StudioProject {
  const project = createBlankProject(handoff.item.name.trim() || "Replay");
  project.sourceClipId = `replay:${handoff.item.id}`;
  project.assets = handoff.mediaBin.assets.map((asset) => ({
    ...asset,
    sourceClipId: asset.sourceClipId ?? handoff.item.id,
  }));
  const isRecording = handoff.item.kind === "recording";
  const firstVideo = project.assets.find((asset) => asset.kind === "video");
  const videoTrack = makeTrack("video", isRecording ? labels?.firstPerson ?? "1인칭 캠" : "Video 1");
  if (firstVideo) {
    const media = mediaClipFromAsset(firstVideo, "video", 0, `clip-${handoff.item.id}`);
    media.name = handoff.item.name.trim() || media.name;
    videoTrack.clips = [media];
  }
  project.tracks = [
    videoTrack,
    makeTrack("overlay", isRecording ? labels?.thirdPerson ?? "3인칭 캠" : "Overlay 1"),
    makeTrack("text", "Captions"),
    makeTrack("sticker", "Stickers"),
    makeTrack("audio", "Music / SFX"),
  ];
  project.markers = handoff.markers
    .map((marker, index) => ({
      id: marker.id || `replay-marker-${index}`,
      time: Math.max(0, Number.isFinite(marker.time) ? marker.time : 0),
      label: marker.label.trim() || "Highlight",
      kind: marker.kind.trim() || "replay",
    }))
    .sort((a, b) => a.time - b.time);
  return normalizeProject(project);
}

export function createBlankProjectForSource(builtInAsset: StudioAsset, name = "New project"): StudioProject {
  const project = createBlankProject(name);
  project.assets = [builtInAsset];
  project.sourceClipId = builtInAsset.sourceClipId ?? null;
  return project;
}

/** 64 tracks × 4 clips = 256 clips — deterministic benchmark fixture. */
export function createStressProject(trackCount = 64, clipsPerTrack = 4): StudioProject {
  const project = createBlankProject(`Stress ${trackCount}×${clipsPerTrack}`);
  project.lowSpec = true;
  const videoAsset: StudioAsset = {
    id: "asset-stress-video",
    name: "stress-master.mp4",
    kind: "video",
    path: "/mock/stress-master.mp4",
    durationSec: 60,
    width: 1920,
    height: 1080,
    fps: 60,
    hasAudio: true,
    sizeBytes: 120_000_000,
  };
  const audioAsset: StudioAsset = {
    id: "asset-stress-audio",
    name: "stress-beat.wav",
    kind: "audio",
    path: "/mock/stress-beat.wav",
    durationSec: 48,
    width: 0,
    height: 0,
    fps: 0,
    hasAudio: true,
    sizeBytes: 8_000_000,
  };
  project.assets = [videoAsset, audioAsset];
  const lanes: StudioTrackKind[] = ["video", "video", "overlay", "video", "audio", "overlay", "video", "audio"];
  project.tracks = Array.from({ length: trackCount }, (_, index) => {
    const kind = lanes[index % lanes.length];
    const track = makeTrack(kind, `${kind === "audio" ? "Audio" : kind === "overlay" ? "Overlay" : "Video"} ${index + 1}`);
    track.solo = false;
    track.muted = index > 0 && index % 23 === 0;
    for (let n = 0; n < clipsPerTrack; n++) {
      const start = n * 11.2 + (index % 5) * 0.15;
      const base = mediaClipFromAsset(kind === "audio" ? audioAsset : videoAsset, kind, start, `stress-c-${index}-${n}`);
      base.duration = kind === "audio" ? 8.4 : 7.8 + (n % 3) * 0.35;
      base.sourceStart = n * 4.2;
      base.sourceSpan = base.duration;
      base.volume = kind === "audio" ? 0.72 : index % 4 === 0 ? 0 : 0.9;
      base.ducking = kind === "audio" && index % 4 === 0;
      base.scale = kind === "overlay" ? 0.34 : 1;
      base.posX = kind === "overlay" ? (n % 2 ? 0.55 : -0.55) : 0;
      base.colorPreset = index % 6 === 0 ? "cinematic" : index % 5 === 0 ? "warm" : "none";
      base.transition = n === 0 ? "fade" : "none";
      track.clips.push(base);
    }
    return track;
  });
  project.markers = [
    { id: "stress-m1", time: 6.5, label: "Kill", kind: "kill" },
    { id: "stress-m2", time: 17.2, label: "Clutch", kind: "clutch" },
    { id: "stress-m3", time: 31.8, label: "Boss", kind: "boss" },
  ];
  return normalizeProject(project);
}

export function cloneTrack(track: StudioTrack): StudioTrack {
  return JSON.parse(JSON.stringify(track)) as StudioTrack;
}

function insertTrack(project: StudioProject, track: StudioTrack) {
  if (track.kind === "audio") {
    project.tracks.push(track);
  } else if (track.kind === "video") {
    const audioAt = project.tracks.findIndex((t) => t.kind === "audio");
    project.tracks.splice(audioAt < 0 ? project.tracks.length : audioAt, 0, track);
  } else {
    project.tracks.unshift(track);
  }
}

export function addTrack(project: StudioProject, kind: StudioTrackKind, name?: string): StudioProject {
  const next = cloneProject(project);
  const count = next.tracks.filter((t) => t.kind === kind).length + 1;
  const label =
    name ??
    `${kind === "video" ? "Video" : kind === "overlay" ? "Overlay" : kind === "text" ? "Text" : kind === "sticker" ? "Stickers" : "Audio"} ${count}`;
  insertTrack(next, makeTrack(kind, label));
  next.updatedAt = nowIso();
  return normalizeProject(next);
}

export function removeTrack(project: StudioProject, trackId: string): StudioProject {
  const next = cloneProject(project);
  next.tracks = next.tracks.filter((t) => t.id !== trackId);
  next.updatedAt = nowIso();
  return normalizeProject(next);
}

export function moveTrack(project: StudioProject, trackId: string, direction: -1 | 1): StudioProject {
  const next = cloneProject(project);
  const at = next.tracks.findIndex((t) => t.id === trackId);
  const to = at + direction;
  if (at < 0 || to < 0 || to >= next.tracks.length) return project;
  [next.tracks[at], next.tracks[to]] = [next.tracks[to], next.tracks[at]];
  next.updatedAt = nowIso();
  return next;
}

export function updateTrack(
  project: StudioProject,
  trackId: string,
  patch: Partial<Pick<StudioTrack, "name" | "locked" | "muted" | "solo">>,
): StudioProject {
  const next = cloneProject(project);
  const track = next.tracks.find((t) => t.id === trackId);
  if (!track) return project;
  Object.assign(track, patch);
  next.updatedAt = nowIso();
  return next;
}

export function locateClip(project: StudioProject, clipId: string) {
  for (let trackIndex = 0; trackIndex < project.tracks.length; trackIndex++) {
    const track = project.tracks[trackIndex];
    const clipIndex = track.clips.findIndex((c) => c.id === clipId);
    if (clipIndex >= 0) return { track, clip: track.clips[clipIndex], trackIndex, clipIndex };
  }
  return null;
}

/** Tracks the inspector may offer as destinations for a clip. The clip's
 * current track is always kept even when locked, so its select value stays
 * valid and can be rendered read-only instead of falling back to another row. */
export function trackMoveOptions(project: StudioProject, clipId: string): StudioTrack[] {
  const found = locateClip(project, clipId);
  if (!found) return [];
  const { clip, track } = found;
  return project.tracks.filter((candidate) => {
    if (candidate.id === track.id) return true;
    if (candidate.locked) return false;
    if (clip.kind === "audio") return candidate.kind === "audio";
    if (clip.kind === "text") return candidate.kind === "text";
    if (clip.kind === "sticker") return candidate.kind === "sticker";
    return candidate.kind === "video" || candidate.kind === "overlay";
  });
}

export function addClip(project: StudioProject, trackId: string, clip: StudioClip): StudioProject {
  const next = cloneProject(project);
  const track = next.tracks.find((t) => t.id === trackId);
  if (!track || track.locked) return project;
  track.clips.push(clip);
  next.updatedAt = nowIso();
  return normalizeProject(next);
}

export function updateClip(
  project: StudioProject,
  clipId: string,
  patch: Partial<StudioClip> | ((clip: StudioClip) => Partial<StudioClip>),
): StudioProject {
  const next = cloneProject(project);
  const found = locateClip(next, clipId);
  if (!found || found.track.locked) return project;
  const delta = typeof patch === "function" ? patch(found.clip) : patch;
  const previousDuration = found.clip.duration;
  const previousKeyframes = found.clip.keyframes;
  Object.assign(found.clip, delta);
  // The inspector edits `duration` directly. Apply the same source-span/freeze
  // reconciliation as an out-point trim so shortening a clip cannot leave a
  // longer source span behind (and clearing freeze cannot jump its duration
  // back out to that stale span).
  if (delta && typeof delta === "object" && Object.prototype.hasOwnProperty.call(delta, "duration")) {
    const keyframesPatched = Object.prototype.hasOwnProperty.call(delta, "keyframes");
    found.clip.duration = Math.max(
      MIN_CLIP_SEC,
      Number.isFinite(found.clip.duration) ? found.clip.duration : MIN_CLIP_SEC,
    );
    syncClipSpanToDuration(found.clip);
    // The inspector duration box is the same non-destructive out-point edit as
    // trimClip(). Patch callers that also replace keyframes explicitly keep
    // ownership of the new list; otherwise preserve the cut curve. A patch
    // that leaves the effective duration unchanged (including a sync clamp)
    // must not rewrite the curve.
    if (!keyframesPatched && Math.abs(found.clip.duration - previousDuration) > 1e-12) {
      found.clip.keyframes = remapEndKeyframes(previousKeyframes, found.clip.duration);
    }
  }
  next.updatedAt = nowIso();
  const normalized = normalizeProject(next);
  return documentUnchanged(project, normalized) ? project : normalized;
}

export function moveClip(
  project: StudioProject,
  clipId: string,
  start: number,
  toTrackId?: string,
): StudioProject {
  const next = cloneProject(project);
  const found = locateClip(next, clipId);
  if (!found || found.track.locked) return project;
  if (!Number.isFinite(start)) return project;
  const targetTrack = toTrackId
    ? next.tracks.find((t) => t.id === toTrackId)
    : found.track;
  if (!targetTrack || targetTrack.locked) return project;
  // A plain click on a clip (pointer-down/up without movement) calls moveClip
  // with the unchanged start and track. Returning the original project keeps
  // that from pushing a no-op undo step, bumping updatedAt and autosaving.
  if (targetTrack === found.track && Math.max(0, start) === found.clip.start) return project;
  const [clip] = found.track.clips.splice(found.clipIndex, 1);
  clip.start = Math.max(0, start);
  targetTrack.clips.push(clip);
  next.updatedAt = nowIso();
  return normalizeProject(next);
}

export function removeClip(project: StudioProject, clipId: string): StudioProject {
  const next = cloneProject(project);
  const found = locateClip(next, clipId);
  if (!found || found.track.locked) return project;
  found.track.clips.splice(found.clipIndex, 1);
  next.updatedAt = nowIso();
  return normalizeProject(next);
}

/** Vegas-style ripple delete: remove the clip and close the same-track gap. */
export function rippleDeleteClip(project: StudioProject, clipId: string): StudioProject {
  const next = cloneProject(project);
  const found = locateClip(next, clipId);
  if (!found || found.track.locked) return project;
  const removedAt = found.clip.start;
  const removedLength = found.clip.duration;
  found.track.clips.splice(found.clipIndex, 1);
  for (const clip of found.track.clips) {
    if (clip.start >= removedAt - 1e-6) {
      clip.start = Math.max(0, clip.start - removedLength);
    }
  }
  next.updatedAt = nowIso();
  return normalizeProject(next);
}

/** Longest timeline length a media/audio clip can reach without exceeding
 *  the shared tail-freeze cap. */
export function maxMediaClipDuration(clip: StudioClip): number {
  return clip.sourceSpan / clamp(clip.speed, MIN_SPEED, MAX_SPEED) + MAX_FREEZE;
}

/** Keep a media/audio clip's source span and freeze hold consistent with its
 *  timeline length: shortening through the source consumes the tail, while
 *  anything past the source becomes a freeze hold. Shared by out-point trims,
 *  inspector duration edits and persisted-project normalization. */
function syncClipSpanToDuration(clip: StudioClip): void {
  if (clip.kind !== "media" && clip.kind !== "audio") return;
  const speed = clamp(clip.speed, MIN_SPEED, MAX_SPEED);
  const base = clip.sourceSpan / speed;
  if (clip.duration >= base) {
    // A duration past the source is a tail freeze. Clamp it together with the
    // duration so the timeline length equals sourceSpan/speed + freeze.
    clip.freeze = Math.min(MAX_FREEZE, clip.duration - base);
    clip.duration = base + clip.freeze;
  } else {
    clip.sourceSpan = clip.duration * speed;
    clip.freeze = 0;
  }
}

function baseDuration(clip: StudioClip): number {
  if (clip.kind === "media" || clip.kind === "audio") {
    return Math.max(0, clip.sourceSpan / clamp(clip.speed, MIN_SPEED, MAX_SPEED));
  }
  return Math.max(0, clip.duration - clip.freeze);
}

/** Last decodable frame timestamp for a constant-frame-rate asset. Mirrors
 *  Rust `last_video_frame_time()` so preview and export hold the same frame
 *  after a head trim has consumed the whole source (freeze-only clip). */
export function lastFrameTimestamp(durationSec: number, fps: number): number {
  if (!Number.isFinite(durationSec) || durationSec <= 0) return 0;
  if (Number.isFinite(fps) && fps > 0) {
    const frames = Math.max(1, Math.floor(durationSec * fps + 1e-3));
    return Math.max(0, (frames - 1) / fps);
  }
  return Math.max(0, durationSec - 0.1);
}

/** Mirror of Rust `align_source_start_to_frame()` without its 0.1 ms FFmpeg
 *  `-ss` guard: FFmpeg's accurate input seek keeps the first video frame whose
 *  PTS is at or after the requested time, so Rust snaps a video media clip's
 *  in-point up to the next frame boundary before export. A non-frame-aligned
 *  `sourceStart` (an Inspector "원본 시작" step of 0.05 s, or a split on an
 *  off-grid playhead) therefore exports from that ceil frame, while the
 *  preview `<video>` shows the last frame at or before `currentTime` and the
 *  paired `<audio>` started at the raw in-point. Snap the preview to the same
 *  grid so both renderers start on the same frame and audio instant. */
export function alignSourceStartToFrame(start: number, fps: number): number {
  if (!Number.isFinite(start) || start <= 0 || !Number.isFinite(fps) || fps <= 0) {
    return Number.isFinite(start) ? Math.max(0, start) : 0;
  }
  return Math.max(0, Math.ceil(start * fps - 1e-6)) / fps;
}

/** Preview in-point for a clip: the same video-frame-grid snap Rust applies
 *  to media clips backed by a video stream with a known frame rate. Audio
 *  clips, image clips and non-video assets keep their exact sourceStart. */
export function previewClipSourceStart(
  clip: StudioClip,
  asset?: Pick<StudioAsset, "kind" | "fps">,
): number {
  const start = Math.max(0, Number.isFinite(clip.sourceStart) ? clip.sourceStart : 0);
  if (clip.kind === "media" && asset?.kind === "video" && Number.isFinite(asset.fps) && asset.fps > 0) {
    return alignSourceStartToFrame(start, asset.fps);
  }
  return start;
}

/** Chromium truncates a media element's `currentTime` to whole microseconds
 *  and presents the last video frame whose PTS is at or before it. Seeking to
 *  an exact frame timestamp (2/30 s = 66666.67 us) therefore lands on 66666 us
 *  and shows frame 1. Aim a hair inside the requested frame so paused scrubs
 *  and frame steps present the frame the timeline time names; 1.5 us is four
 *  orders of magnitude below one frame at 60 fps. */
export const PREVIEW_SEEK_AIM_EPSILON = 1.5e-6;
export function previewSeekTime(target: number): number {
  if (!Number.isFinite(target)) return 0;
  return Math.max(0, target) + PREVIEW_SEEK_AIM_EPSILON;
}

/** Guard against seeking a media element at exact EOF. 0.1 ms is far below
 *  one video frame at every supported rate and inaudible at 48 kHz, so it
 *  keeps the preview on the exporter's final frame/samples without shortening
 *  the clip by a visible amount. Mirrors Rust's 0.1 ms accurate-seek guard. */
export const PREVIEW_SOURCE_END_EPSILON = 0.0001;

/** Source seek target for preview media elements. A freeze-only clip whose
 *  in-point was trimmed through the source end must stay on the last decodable
 *  frame instead of seeking at/past EOF, matching Rust `clip_source_timing()`.
 *  Media clips backed by a timed video stream start on the same ceil frame
 *  grid the exporter uses (`previewClipSourceStart`). */
export function previewSourceTarget(
  clip: StudioClip,
  localTime: number,
  asset?: Pick<StudioAsset, "kind" | "durationSec" | "fps">,
): number {
  const base = baseDuration(clip);
  // Preview follows the exporter's full source span. The old 40 ms tail
  // guard froze preview picture AND audio at sourceSpan - 0.04 even though
  // Rust/FFmpeg trims `start=0:duration=source_span`, so the final 40 ms
  // visibly diverged (e.g. a 60 fps clip's last two frames never previewed).
  // Keep only a sub-frame EOF guard; `previewSeekTime()` lands inside the
  // last frame and the freeze-only EOF case is handled explicitly below.
  const sourceAt = Math.min(
    Math.max(0, clip.sourceSpan - PREVIEW_SOURCE_END_EPSILON),
    Math.max(0, Math.min(localTime, base) * clip.speed),
  );
  let start = previewClipSourceStart(clip, asset);
  if (clip.sourceSpan <= 0.0001 && clip.freeze > 0.002 && asset && asset.durationSec > 0) {
    start = Math.min(start, lastFrameTimestamp(asset.durationSec, asset.fps));
  }
  return start + sourceAt;
}

type KeyframeSample = StudioTransform & { easing: StudioEasing };

/** Exact keyframe match at `at`, using the same 1 ms edit-point tolerance as
 *  normalizeProject() so remapped keyframes cannot collide with a sampled one. */
function findKeyframeAt(keyframes: StudioKeyframe[], at: number): StudioKeyframe | null {
  let match: StudioKeyframe | null = null;
  let best = Infinity;
  for (const keyframe of keyframes) {
    const distance = Math.abs(keyframe.at - at);
    if (distance <= KEYFRAME_TIME_EPSILON && distance < best) {
      match = keyframe;
      best = distance;
    }
  }
  return match;
}

/** Transform + outgoing easing of the keyframe curve at `at`, without the
 *  clip-level fades/transitions that transformAt() multiplies in. */
function sampleKeyframeAt(keyframes: StudioKeyframe[], at: number): KeyframeSample | null {
  if (keyframes.length === 0) return null;
  const sorted = [...keyframes].sort((a, b) => a.at - b.at);
  const first = sorted[0];
  const last = sorted[sorted.length - 1];
  if (sorted.length === 1 || at <= first.at) {
    return {
      posX: first.posX,
      posY: first.posY,
      scale: first.scale,
      rotation: first.rotation,
      opacity: first.opacity,
      easing: first.easing,
    };
  }
  if (at >= last.at) {
    return {
      posX: last.posX,
      posY: last.posY,
      scale: last.scale,
      rotation: last.rotation,
      opacity: last.opacity,
      easing: last.easing,
    };
  }
  let i = 0;
  while (i + 1 < sorted.length && sorted[i + 1].at < at) i++;
  const a = sorted[i];
  const b = sorted[i + 1];
  const span = Math.max(1e-6, b.at - a.at);
  const eased = easingValue(clamp((at - a.at) / span, 0, 1), a.easing);
  const mix = (x: number, y: number) => x + (y - x) * eased;
  return {
    posX: mix(a.posX, b.posX),
    posY: mix(a.posY, b.posY),
    scale: mix(a.scale, b.scale),
    rotation: mix(a.rotation, b.rotation),
    opacity: mix(a.opacity, b.opacity),
    easing: a.easing,
  };
}

/** Re-anchor clip-local keyframes after a start trim. `delta` is the signed
 *  local shift (positive trims in, negative reveals/pads the head). Surviving
 *  keyframes keep their ids; a cut between keyframes gets a fresh sampled
 *  boundary keyframe at local 0 so the animation never jumps or flattens. */
function remapHeadKeyframes(
  keyframes: StudioKeyframe[],
  delta: number,
  duration: number,
): StudioKeyframe[] {
  if (keyframes.length === 0 || Math.abs(delta) <= 1e-12) return keyframes;
  if (delta < 0) {
    const shift = -delta;
    return keyframes
      .map((keyframe) => ({ ...keyframe, at: clamp(keyframe.at + shift, 0, duration) }))
      .sort((a, b) => a.at - b.at);
  }
  const boundary = findKeyframeAt(keyframes, delta);
  const sample = boundary ?? sampleKeyframeAt(keyframes, delta);
  const remapped: StudioKeyframe[] = [];
  if (boundary) {
    remapped.push({ ...boundary, at: 0 });
  } else if (sample) {
    remapped.push({ id: uid("kf"), at: 0, ...sample });
  }
  for (const keyframe of keyframes) {
    if (keyframe.at > delta + KEYFRAME_TIME_EPSILON) {
      remapped.push({ ...keyframe, at: clamp(keyframe.at - delta, 0, duration) });
    }
  }
  return remapped.sort((a, b) => a.at - b.at);
}

/** Re-anchor clip-local keyframes after an out-point trim. Everything up to
 *  the new end keeps its exact timestamps and ids. A cut between keyframes
 *  samples the curve at the new end (preserving that segment's outgoing
 *  easing) and drops the future keyframes; without the sampled boundary
 *  normalizeProject clamped the old tail onto the new end, compressing the
 *  surviving span and changing every frame before the cut. Widening the clip
 *  leaves the curve untouched instead of resurrecting keyframes that were
 *  already discarded. */
function remapEndKeyframes(keyframes: StudioKeyframe[], duration: number): StudioKeyframe[] {
  if (keyframes.length === 0) return keyframes;
  const boundary = findKeyframeAt(keyframes, duration);
  if (boundary) {
    const kept = keyframes
      .filter((keyframe) => keyframe.at < duration - KEYFRAME_TIME_EPSILON)
      .map((keyframe) => ({ ...keyframe, at: clamp(keyframe.at, 0, duration) }));
    kept.push({ ...boundary, at: duration });
    return kept.sort((a, b) => a.at - b.at);
  }
  const lastAt = keyframes.reduce((latest, keyframe) => Math.max(latest, keyframe.at), 0);
  // Widening an out-point reveals no hidden keyframes: the curve already holds
  // its last value, so leave the list alone instead of appending a dead key.
  if (duration >= lastAt) return keyframes;
  const sample = sampleKeyframeAt(keyframes, duration);
  const kept = keyframes
    .filter((keyframe) => keyframe.at < duration - KEYFRAME_TIME_EPSILON)
    .map((keyframe) => ({ ...keyframe, at: clamp(keyframe.at, 0, duration) }));
  if (sample) kept.push({ id: uid("kf"), at: duration, ...sample });
  return kept.sort((a, b) => a.at - b.at);
}

export function splitClipAt(
  project: StudioProject,
  clipId: string,
  at: number,
): { project: StudioProject; rightId: string | null } {
  const next = cloneProject(project);
  const found = locateClip(next, clipId);
  if (!found || found.track.locked) return { project, rightId: null };
  const { clip } = found;
  if (!Number.isFinite(at)) return { project, rightId: null };
  const local = at - clip.start;
  const eps = 1e-9;
  // MIN_CLIP_SEC is an inclusive floor everywhere else (normalizeProject,
  // trimClip), so a split leaving exactly MIN_CLIP_SEC on either side is legal.
  if (local < MIN_CLIP_SEC - eps || local > clip.duration - MIN_CLIP_SEC + eps) {
    return { project, rightId: null };
  }
  if ((clip.kind === "media" || clip.kind === "audio") && local >= baseDuration(clip) - 1e-4) {
    // Splitting inside the held final frame is intentionally ignored rather than
    // inventing a second zero-length source range.
    return { project, rightId: null };
  }
  // The cut is an animation boundary for BOTH halves. A keyframe sitting on
  // the cut is duplicated with a fresh id on the right; a cut between
  // keyframes samples the exact transform that was on screen there. Without
  // the sampled boundary the right half held the *next* keyframe's value from
  // frame 0 and the left half held the previous one at its final frame.
  const boundaryKey = findKeyframeAt(clip.keyframes, local);
  const cutter = boundaryKey ?? sampleKeyframeAt(clip.keyframes, local);
  const right = JSON.parse(JSON.stringify(clip)) as StudioClip;
  right.id = uid("clip");
  right.start = at;
  right.duration = clip.duration - local;
  right.crossfade = 0;
  // Fades are anchored to the clip's outer edges: fade-in belongs to the
  // original start (left) and fade-out/one-click transition belong to the
  // original end (right). Copying fade-in or a clamped fade-out onto the new
  // seam introduced a dip to zero opacity/gain at every split.
  right.fadeIn = 0;
  right.keyframes = clip.keyframes
    .filter((k) => k.at > local + KEYFRAME_TIME_EPSILON)
    .map((k) => ({ ...k, id: uid("kf"), at: clamp(k.at - local, 0, right.duration) }));
  if (cutter) {
    right.keyframes.push(
      boundaryKey
        ? { ...boundaryKey, id: uid("kf"), at: 0 }
        : { ...cutter, id: uid("kf"), at: 0 },
    );
  }
  right.keyframes.sort((a, b) => a.at - b.at);

  clip.duration = local;
  clip.crossfade = 0;
  clip.fadeOut = 0;
  clip.transition = "none";
  clip.keyframes = clip.keyframes
    .filter((k) => k.at < local - KEYFRAME_TIME_EPSILON)
    .map((k) => ({ ...k, at: clamp(k.at, 0, local) }));
  if (cutter) {
    clip.keyframes.push(
      boundaryKey
        ? { ...boundaryKey, at: local }
        : { id: uid("kf"), at: local, ...cutter },
    );
  }
  clip.keyframes.sort((a, b) => a.at - b.at);

  if (clip.kind === "media" || clip.kind === "audio") {
    const movedSource = local * clamp(clip.speed, MIN_SPEED, MAX_SPEED);
    clip.sourceSpan = Math.max(0, Math.min(clip.sourceSpan, movedSource));
    right.sourceStart = clip.sourceStart + movedSource;
    right.sourceSpan = Math.max(0, right.sourceSpan - movedSource);
    clip.freeze = 0;
  }

  found.track.clips.push(right);
  next.updatedAt = nowIso();
  return { project: normalizeProject(next), rightId: right.id };
}

export function trimClip(
  project: StudioProject,
  clipId: string,
  edge: "start" | "end",
  time: number,
): StudioProject {
  const next = cloneProject(project);
  const found = locateClip(next, clipId);
  if (!found || found.track.locked) return project;
  const { clip } = found;
  if (!Number.isFinite(time)) return project;
  const end = clip.start + clip.duration;
  // Releasing a trim handle exactly where it started is not an edit either.
  if (time === (edge === "start" ? clip.start : end)) return project;
  if (edge === "start") {
    let start = clamp(time, 0, end - MIN_CLIP_SEC);
    const prevStart = clip.start;
    if ((clip.kind === "media" || clip.kind === "audio") && start < prevStart) {
      // Dragging the in-point back out reveals source hidden by an earlier
      // trim instead of padding the clip: `freeze` holds the final frame, so
      // extending the head into it shifted the content and added a tail hold.
      // Stop where the source starts (sourceStart = 0) or the timeline starts.
      const speed = clamp(clip.speed, MIN_SPEED, MAX_SPEED);
      const requested = (prevStart - start) * speed;
      const reveal = Math.min(clip.sourceStart, requested, prevStart * speed);
      start = Math.max(0, prevStart - reveal / speed);
      clip.sourceStart = Math.max(0, clip.sourceStart - reveal);
      clip.sourceSpan = Math.max(0, clip.sourceSpan + reveal);
    }
    const delta = start - clip.start;
    const nextDuration = end - start;
    if (clip.kind === "media" || clip.kind === "audio") {
      const speed = clamp(clip.speed, MIN_SPEED, MAX_SPEED);
      if (delta >= 0) {
        const nextBase = Math.max(0, nextDuration - clip.freeze);
        const consumed = delta * speed;
        // Trimming through the tail freeze must stop at the real source end;
        // overshooting sourceStart lets a later head extension reveal phantom source.
        const sourceEnd = clip.sourceStart + clip.sourceSpan;
        clip.sourceStart = Math.min(sourceEnd, Math.max(0, clip.sourceStart + consumed));
        clip.sourceSpan = Math.min(clip.sourceSpan, nextBase * speed);
      }
      clip.freeze = Math.max(0, nextDuration - clip.sourceSpan / speed);
    }
    clip.start = start;
    clip.duration = nextDuration;
    // Keyframe times are clip-local, so trimming the head must remap the
    // animation instead of leaving every keyframe on its old local time.
    // Without this, normalizeProject clamped the old tail onto the new end
    // and flattened the curve, while the frame on screen at the cut changed.
    clip.keyframes = remapHeadKeyframes(clip.keyframes, delta, nextDuration);
  } else {
    const maxDuration =
      clip.kind === "media" || clip.kind === "audio"
        ? maxMediaClipDuration(clip)
        : clip.duration + 3600;
    const nextEnd = clamp(time, clip.start + MIN_CLIP_SEC, clip.start + maxDuration);
    clip.duration = nextEnd - clip.start;
    // Trimming the out-point inside the tail freeze shortens the hold without
    // discarding source frames; shortening through the source removes the
    // tail freeze entirely.
    syncClipSpanToDuration(clip);
    // Keyframes are clip-local too: sample the cut frame and drop the tail so
    // normalizeProject() below cannot clamp future keyframes onto the end.
    clip.keyframes = remapEndKeyframes(clip.keyframes, clip.duration);
  }
  next.updatedAt = nowIso();
  return normalizeProject(next);
}

/** Re-anchor clip-local keyframes when playback speed changes. Keyframes
 *  inside the source span keep the same source moment (`at * newBase / oldBase`)
 *  and keyframes inside the freeze hold keep their offset from the source end,
 *  because speed changes the source timeline while `freeze` stays real-time.
 *  Without this, normalizeProject() clamped future keyframes onto the shorter
 *  duration and dedupe let the endpoint overwrite the interior curve: 1x -> 2x
 *  flattened a 10s 0.3/0.9/0.3 animation to a constant 0.3. */
function remapKeyframesForSpeed(
  keyframes: StudioKeyframe[],
  oldBase: number,
  newBase: number,
  newDuration: number,
): StudioKeyframe[] {
  if (!keyframes.length) return keyframes;
  if (!(oldBase > 1e-6) || !(newBase > 1e-6) || Math.abs(newBase - oldBase) <= 1e-12) {
    return keyframes;
  }
  const ratio = newBase / oldBase;
  return keyframes
    .map((keyframe) => ({
      ...keyframe,
      at: clamp(
        keyframe.at <= oldBase
          ? keyframe.at * ratio
          : newBase + (keyframe.at - oldBase),
        0,
        newDuration,
      ),
    }))
    .sort((a, b) => a.at - b.at);
}

export function changeClipSpeed(project: StudioProject, clipId: string, speed: number): StudioProject {
  const next = cloneProject(project);
  const found = locateClip(next, clipId);
  if (!found || found.track.locked) return project;
  const { clip } = found;
  if (clip.kind !== "media" && clip.kind !== "audio") return project;
  if (!Number.isFinite(speed)) return project;
  const nextSpeed = clamp(speed, MIN_SPEED, MAX_SPEED);
  // Re-selecting the active preset is not an edit: returning the same project
  // keeps a dead undo step (and the wiped Redo future) out of the history.
  if (nextSpeed === clip.speed) return project;
  const oldBase = clip.sourceSpan / clamp(clip.speed, MIN_SPEED, MAX_SPEED);
  // Keep the same source range on screen: timeline length is
  // sourceSpan / speed + freeze (same base as setClipFreeze and
  // syncClipSpanToDuration). Dividing by the old and the new speed compounded
  // the change, so 2x -> 4x halved the clip twice and 4x -> 1x never came back.
  clip.speed = nextSpeed;
  const newBase = clip.sourceSpan / clip.speed;
  clip.duration = Math.max(MIN_CLIP_SEC, newBase + clip.freeze);
  clip.keyframes = remapKeyframesForSpeed(clip.keyframes, oldBase, newBase, clip.duration);
  next.updatedAt = nowIso();
  return normalizeProject(next);
}

export function setClipFreeze(project: StudioProject, clipId: string, freeze: number): StudioProject {
  const next = cloneProject(project);
  const found = locateClip(next, clipId);
  if (!found || found.track.locked) return project;
  const { clip } = found;
  if (clip.kind !== "media" && clip.kind !== "audio") return project;
  if (!Number.isFinite(freeze)) return project;
  const nextFreeze = clamp(freeze, 0, MAX_FREEZE);
  if (nextFreeze === clip.freeze) return project;
  clip.freeze = nextFreeze;
  const base = clip.sourceSpan / clamp(clip.speed, MIN_SPEED, MAX_SPEED);
  clip.duration = Math.max(MIN_CLIP_SEC, base + clip.freeze);
  next.updatedAt = nowIso();
  return normalizeProject(next);
}

export function addMarker(project: StudioProject, time: number, label: string, kind = "marker"): StudioProject {
  const next = cloneProject(project);
  next.markers.push({
    id: uid("marker"),
    time: Math.max(0, Number.isFinite(time) ? time : 0),
    label: label.trim() || "Marker",
    kind,
  });
  next.markers.sort((a, b) => a.time - b.time);
  next.updatedAt = nowIso();
  return next;
}

export function removeMarker(project: StudioProject, markerId: string): StudioProject {
  const next = cloneProject(project);
  next.markers = next.markers.filter((m) => m.id !== markerId);
  next.updatedAt = nowIso();
  return next;
}

export function snapCandidates(
  project: StudioProject,
  playhead: number,
  excludeClipId?: string,
): Array<{ time: number; kind: "edge" | "playhead" | "marker" | "zero" }> {
  const out: Array<{ time: number; kind: "edge" | "playhead" | "marker" | "zero" }> = [
    { time: 0, kind: "zero" },
  ];
  // A NaN playhead or an un-normalized NaN edge would become a snap target that
  // no finite distance can match, and Infinity would win every comparison.
  if (Number.isFinite(playhead)) out.push({ time: Math.max(0, playhead), kind: "playhead" });
  for (const track of project.tracks) {
    for (const clip of track.clips) {
      if (clip.id === excludeClipId) continue;
      if (Number.isFinite(clip.start)) out.push({ time: clip.start, kind: "edge" });
      const clipEnd = clip.start + clip.duration;
      if (Number.isFinite(clipEnd)) out.push({ time: clipEnd, kind: "edge" });
    }
  }
  for (const marker of project.markers) {
    if (Number.isFinite(marker.time)) out.push({ time: marker.time, kind: "marker" });
  }
  return out;
}

export function snapTime(
  project: StudioProject,
  candidate: number,
  thresholdSec: number,
  playhead = 0,
  excludeClipId?: string,
): { time: number; snapped: boolean; guide: number | null } {
  // Pointer/zoom arithmetic can hand back NaN or Infinity; propagating it made
  // the returned time NaN, which then leaked into clip starts. A non-finite
  // candidate lands at the timeline origin unsnapped, and a non-finite
  // threshold (e.g. 8 / pps when pps reads 0) disables snapping instead of
  // matching every edge on the timeline.
  if (!Number.isFinite(candidate)) return { time: 0, snapped: false, guide: null };
  const clamped = Math.max(0, candidate);
  if (!project.snap || !Number.isFinite(thresholdSec) || thresholdSec <= 0) {
    return { time: clamped, snapped: false, guide: null };
  }
  let best = { time: clamped, snapped: false, guide: null as number | null, dist: thresholdSec + 1 };
  for (const target of snapCandidates(project, playhead, excludeClipId)) {
    const dist = Math.abs(target.time - candidate);
    if (dist <= thresholdSec && dist < best.dist) {
      best = { time: Math.max(0, target.time), snapped: true, guide: target.time, dist };
    }
  }
  return best;
}

export function projectDuration(project: StudioProject): number {
  let end = 0;
  for (const track of project.tracks) {
    for (const clip of track.clips) {
      const clipEnd = clip.start + clip.duration;
      if (Number.isFinite(clipEnd)) end = Math.max(end, clipEnd);
    }
  }
  for (const marker of project.markers) {
    if (Number.isFinite(marker.time)) end = Math.max(end, marker.time);
  }
  return end;
}

export function timelineLength(project: StudioProject, minimum = 12): number {
  return Math.max(minimum, projectDuration(project) + 2);
}

/** Scrubbable playhead range: the whole visible timeline lane (at least 12 s,
 *  plus two seconds past the content), not just the content end. Playback still
 *  stops at `projectDuration()`, but the playhead has to be able to sit past
 *  the last clip so captions, stickers, markers and split targets can be placed
 *  there — and so an empty project can scrub at all. */
export function clampPlayhead(project: StudioProject, time: number): number {
  return clamp(Number.isFinite(time) ? time : 0, 0, timelineLength(project));
}

export interface StudioPlaybackStep {
  time: number;
  playing: boolean;
}

/** One transport tick. Forward playback stops exactly at the content end, but
 *  a playhead parked past that end (scrubbing the visible lane) has to stop in
 *  place instead of rewinding to the last clip; reverse playback is bounded at
 *  0. Frame gaps are capped at 0.1 s like the rAF loop's dt guard. */
export function advancePlayhead(
  playhead: number,
  dt: number,
  rate: number,
  contentEnd: number,
): StudioPlaybackStep {
  const from = Number.isFinite(playhead) ? Math.max(0, playhead) : 0;
  const step = Math.min(0.1, Math.max(0, Number.isFinite(dt) ? dt : 0));
  const speed = Number.isFinite(rate) ? rate : 0;
  const end = Number.isFinite(contentEnd) ? Math.max(0.1, contentEnd) : 0.1;
  const next = from + step * speed;
  if (speed > 0 && next >= end) return { time: Math.max(end, from), playing: false };
  if (speed < 0 && next <= 0) return { time: 0, playing: false };
  return { time: next, playing: true };
}

export function normalizeProject(project: StudioProject): StudioProject {
  const next = project;
  // Legacy/imported projects may predate the version field or carry 0.
  // Future versions are rejected by projectFile.decodeProjectValue before
  // reaching the editor, so this only migrates older files forward.
  if (!Number.isFinite(next.version) || next.version < PROJECT_VERSION) {
    next.version = PROJECT_VERSION;
  }
  if (!Array.isArray(next.tracks)) next.tracks = [];
  if (!Array.isArray(next.markers)) next.markers = [];
  // Persisted assets can be hand-edited or written by an older build. Keep
  // transient preview URLs for the live session, but guarantee every field
  // consumed by the media bin/timeline is finite and typed.
  next.assets = (Array.isArray(next.assets) ? next.assets : [])
    .filter((asset): asset is StudioAsset => Boolean(asset) && typeof asset === "object")
    .map((asset): StudioAsset => {
      const kind: StudioAsset["kind"] =
        asset.kind === "image" || asset.kind === "audio" ? asset.kind : "video";
      const normalized: StudioAsset = {
        ...asset,
        id: typeof asset.id === "string" && asset.id.trim() ? asset.id.trim() : uid("asset"),
        name: typeof asset.name === "string" ? asset.name.trim().slice(0, 200) || "Asset" : "Asset",
        kind,
        path: typeof asset.path === "string" ? asset.path : "",
        sourceClipId: typeof asset.sourceClipId === "string" ? asset.sourceClipId : null,
        durationSec: clamp(Number.isFinite(asset.durationSec) ? asset.durationSec : 0, 0, 86_400),
        width: Math.max(0, Math.round(Number.isFinite(asset.width) ? asset.width : 0)),
        height: Math.max(0, Math.round(Number.isFinite(asset.height) ? asset.height : 0)),
        // Keep fractional frame rates (29.97/23.976) so the preview frame
        // grid mirrors the probe fps Rust `clip_source_timing()` aligns to.
        fps: Math.max(0, Number.isFinite(asset.fps) ? asset.fps : 0),
        hasAudio: asset.hasAudio === true,
        sizeBytes: Math.max(0, Math.round(Number.isFinite(asset.sizeBytes) ? asset.sizeBytes : 0)),
      };
      if (typeof asset.channels === "number" && Number.isFinite(asset.channels) && asset.channels > 0) {
        normalized.channels = Math.round(asset.channels);
      } else {
        delete normalized.channels;
      }
      if (asset.missing === true) normalized.missing = true;
      else delete normalized.missing;
      if (typeof asset.url === "string" && asset.url) normalized.url = asset.url;
      else delete normalized.url;
      return normalized;
    });
  for (const track of next.tracks) {
    for (const clip of track.clips) {
      clip.start = Math.max(0, Number.isFinite(clip.start) ? clip.start : 0);
      clip.duration = Math.max(MIN_CLIP_SEC, Number.isFinite(clip.duration) ? clip.duration : MIN_CLIP_SEC);
      clip.speed = clamp(Number.isFinite(clip.speed) ? clip.speed : 1, MIN_SPEED, MAX_SPEED);
      clip.freeze = clamp(Number.isFinite(clip.freeze) ? clip.freeze : 0, 0, MAX_FREEZE);
      const sourceFallback =
        clip.kind === "media" || clip.kind === "audio"
          ? Math.max(0, clip.duration - clip.freeze) * clip.speed
          : 0;
      clip.sourceStart = Math.max(0, Number.isFinite(clip.sourceStart) ? clip.sourceStart : 0);
      clip.sourceSpan = Math.max(0, Number.isFinite(clip.sourceSpan) ? clip.sourceSpan : sourceFallback);
      // Persisted/imported durations can outlive sourceSpan + freeze. Reconcile
      // both sides here so FFmpeg's tpad hold and the timeline length agree.
      if (clip.kind === "media" || clip.kind === "audio") {
        syncClipSpanToDuration(clip);
      }
      clip.volume = clamp(Number.isFinite(clip.volume) ? clip.volume : 1, 0, 2);
      clip.opacity = clamp(Number.isFinite(clip.opacity) ? clip.opacity : 1, 0, 1);
      clip.scale = clamp(Number.isFinite(clip.scale) ? clip.scale : 1, 0.05, 4);
      clip.rotation = clamp(Number.isFinite(clip.rotation) ? clip.rotation : 0, -180, 180);
      clip.posX = clamp(Number.isFinite(clip.posX) ? clip.posX : 0, -2, 2);
      clip.posY = clamp(Number.isFinite(clip.posY) ? clip.posY : 0, -2, 2);
      clip.transitionDuration = clamp(
        Number.isFinite(clip.transitionDuration) ? clip.transitionDuration : 0.35,
        0,
        2,
      );
      clip.fadeIn = clamp(Number.isFinite(clip.fadeIn) ? clip.fadeIn : 0, 0, 5);
      clip.fadeOut = clamp(Number.isFinite(clip.fadeOut) ? clip.fadeOut : 0, 0, 5);
      // Legacy/imported clips predate the universal effect fields (or carry
      // hand-edited strings). Rust serde fills absent keys with
      // Normal/Contain/None/false, and `transitionAlpha()` treats anything
      // other than "none" as an active transition, so an absent legacy
      // `transition` added a ghost 0.35 s fade-out to preview opacity and
      // audio gain that the FFmpeg export never applied. Clamp every
      // enum/boolean to the same defaults the renderer uses (and so a
      // save/recovery round-trip writes values the native decoder accepts).
      clip.blend = STUDIO_BLENDS.includes(clip.blend) ? clip.blend : "normal";
      clip.fit = clip.fit === "cover" ? "cover" : "contain";
      clip.colorPreset = COLOR_PRESETS.some((preset) => preset.id === clip.colorPreset)
        ? clip.colorPreset
        : "none";
      clip.transition = STUDIO_TRANSITIONS.includes(clip.transition) ? clip.transition : "none";
      clip.backgroundBlur = clip.backgroundBlur === true;
      clip.normalize = clip.normalize === true;
      clip.ducking = clip.ducking === true;
      // Chroma-key settings are persisted too: a missing block crashed the
      // preview (`clip.chromaKey.enabled`), and null/NaN reads from imported
      // JSON wrote "NaN" into the SVG filter ramp and keyed the wrong hue.
      // Missing similarity/blend fall back to Rust `StudioChromaKey::default()`
      // (0.25/0.12) so the same legacy file keys identically in both decoders.
      const rawChroma = (clip.chromaKey && typeof clip.chromaKey === "object"
        ? clip.chromaKey
        : {}) as Partial<StudioChromaKey>;
      clip.chromaKey = {
        enabled: rawChroma.enabled === true,
        color: normalizeChromaColor(rawChroma.color),
        similarity: clamp(
          typeof rawChroma.similarity === "number" && !Number.isNaN(rawChroma.similarity)
            ? rawChroma.similarity
            : CHROMA_KEY_DEFAULT_SIMILARITY,
          0.01,
          0.8,
        ),
        blend: clamp(
          typeof rawChroma.blend === "number" && !Number.isNaN(rawChroma.blend)
            ? rawChroma.blend
            : CHROMA_KEY_DEFAULT_BLEND,
          0,
          1,
        ),
      };
      clip.crossfade = 0;
      // Persisted/imported keyframes need the same finite/range guarantees as
      // clip transforms; a single NaN `at` otherwise poisons transformAt().
      const sortedKeyframes = (Array.isArray(clip.keyframes) ? clip.keyframes : [])
        .filter((k) => Boolean(k) && typeof k === "object" && Number.isFinite(k.at))
        .map((k): StudioKeyframe => ({
          ...k,
          id: typeof k.id === "string" && k.id ? k.id : uid("kf"),
          at: clamp(k.at, 0, clip.duration),
          posX: clamp(Number.isFinite(k.posX) ? k.posX : clip.posX, -2, 2),
          posY: clamp(Number.isFinite(k.posY) ? k.posY : clip.posY, -2, 2),
          scale: clamp(Number.isFinite(k.scale) ? k.scale : clip.scale, 0.05, 4),
          rotation: clamp(Number.isFinite(k.rotation) ? k.rotation : clip.rotation, -180, 180),
          opacity: clamp(Number.isFinite(k.opacity) ? k.opacity : clip.opacity, 0, 1),
          easing: k.easing === "linear" ? "linear" : "ease-in-out",
        }))
        .sort((a, b) => a.at - b.at);
      const dedupedKeyframes: StudioKeyframe[] = [];
      for (const keyframe of sortedKeyframes) {
        const previous = dedupedKeyframes[dedupedKeyframes.length - 1];
        if (previous && Math.abs(keyframe.at - previous.at) <= KEYFRAME_TIME_EPSILON) {
          // Interpolation uses the later keyframe at a shared timestamp, so
          // canonicalize the same way instead of leaving an unreachable chip.
          dedupedKeyframes[dedupedKeyframes.length - 1] = keyframe;
        } else {
          dedupedKeyframes.push(keyframe);
        }
      }
      clip.keyframes = dedupedKeyframes.slice(0, MAX_KEYFRAMES_PER_CLIP);
      // Caption/sticker metadata also round-trips through saved JSON. A
      // missing block or non-string content used to reach wrapCaptionText()
      // and `.slice()` during preview/timeline render and throw.
      if (clip.kind === "text") {
        const rawText = (clip.text && typeof clip.text === "object" ? clip.text : {}) as Partial<StudioText>;
        clip.text = {
          content: typeof rawText.content === "string" ? rawText.content : "Text",
          fontSize: clamp(typeof rawText.fontSize === "number" && Number.isFinite(rawText.fontSize) ? rawText.fontSize : 42, 8, 512),
          color: normalizeClipHex(rawText.color, "#FFFFFF"),
          background: normalizeClipHex(rawText.background, "#0B101FE0"),
          bold: typeof rawText.bold === "boolean" ? rawText.bold : true,
          align: rawText.align === "left" || rawText.align === "right" ? rawText.align : "center",
        };
      } else if (clip.kind === "sticker") {
        const rawSticker = (clip.sticker && typeof clip.sticker === "object" ? clip.sticker : {}) as Partial<StudioSticker>;
        clip.sticker = {
          glyph: typeof rawSticker.glyph === "string" && rawSticker.glyph.trim() ? rawSticker.glyph : STICKER_PRESETS[0],
          size: clamp(typeof rawSticker.size === "number" && Number.isFinite(rawSticker.size) ? rawSticker.size : 148, 16, 512),
          color: normalizeClipHex(rawSticker.color, STICKER_COLORS[0]),
          background: normalizeClipHex(rawSticker.background, "#0B101F99"),
        };
      }
    }
    track.clips.sort((a, b) => a.start - b.start || a.id.localeCompare(b.id));
    for (let i = 0; i + 1 < track.clips.length; i++) {
      const a = track.clips[i];
      const b = track.clips[i + 1];
      const overlap = Math.max(0, a.start + a.duration - b.start);
      a.crossfade = next.autoCrossfade
        ? Math.min(overlap, a.duration, b.duration, MAX_AUTO_CROSSFADE)
        : 0;
    }
  }
  // Marker times are timeline boundaries too: sanitize non-finite/negative
  // values (e.g. imported source events without an offset) so they cannot
  // poison projectDuration/timelineLength with NaN or mount at NaN coordinates.
  next.markers = next.markers
    .filter((marker) => marker && typeof marker === "object")
    .map((marker) => ({
      ...marker,
      time: Math.max(0, Number.isFinite(marker.time) ? marker.time : 0),
      label: (typeof marker.label === "string" ? marker.label.trim() : "") || "Marker",
    }))
    .sort((a, b) => a.time - b.time);
  return next;
}

/** Chromium accepts 0.0625x..16x; clip speed and J/K/L shuttle multiply. */
export const PREVIEW_MAX_MEDIA_RATE = 16;
export function previewMediaRate(clipSpeed: number, playbackRate: number): number {
  return Math.min(PREVIEW_MAX_MEDIA_RATE, Math.max(0.25, clipSpeed * Math.abs(playbackRate)));
}

export function transformAt(clip: StudioClip, localTime: number, siblingClips: StudioClip[] = []): StudioTransform {
  let base: StudioTransform = {
    posX: clip.posX,
    posY: clip.posY,
    scale: clip.scale,
    rotation: clip.rotation,
    opacity: clip.opacity,
  };
  const kfs = [...clip.keyframes].sort((a, b) => a.at - b.at);
  if (kfs.length === 1) {
    const k = kfs[0];
    base = { posX: k.posX, posY: k.posY, scale: k.scale, rotation: k.rotation, opacity: k.opacity };
  } else if (kfs.length > 1) {
    const t = clamp(localTime, 0, clip.duration);
    if (t <= kfs[0].at) {
      const k = kfs[0];
      base = { posX: k.posX, posY: k.posY, scale: k.scale, rotation: k.rotation, opacity: k.opacity };
    } else if (t >= kfs[kfs.length - 1].at) {
      const k = kfs[kfs.length - 1];
      base = { posX: k.posX, posY: k.posY, scale: k.scale, rotation: k.rotation, opacity: k.opacity };
    } else {
      let i = 0;
      while (i + 1 < kfs.length && kfs[i + 1].at < t) i++;
      const a = kfs[i];
      const b = kfs[i + 1];
      const span = Math.max(1e-6, b.at - a.at);
      const raw = clamp((t - a.at) / span, 0, 1);
      const eased = easingValue(raw, a.easing);
      const mix = (x: number, y: number) => x + (y - x) * eased;
      base = {
        posX: mix(a.posX, b.posX),
        posY: mix(a.posY, b.posY),
        scale: mix(a.scale, b.scale),
        rotation: mix(a.rotation, b.rotation),
        opacity: mix(a.opacity, b.opacity),
      };
    }
  }
  return {
    ...base,
    opacity: base.opacity * transitionAlpha(clip, siblingClips, localTime),
  };
}

export function easingValue(t: number, easing: StudioEasing): number {
  const x = clamp(t, 0, 1);
  return easing === "ease-in-out" ? x * x * (3 - 2 * x) : x;
}

/** Clip-local fade envelope for explicit fades, auto-crossfades and one-click
 *  transitions. Drives visual opacity and audio gain identically. */
export function transitionAlpha(clip: StudioClip, siblings: StudioClip[], localTime: number): number {
  const overlapPrev = siblings.reduce((best, other) => {
    if (other.id === clip.id || other.crossfade <= 0) return best;
    const startsInside = other.start < clip.start && other.start + other.duration > clip.start;
    if (!startsInside) return best;
    return Math.max(best, Math.min(other.crossfade, other.start + other.duration - clip.start));
  }, 0);
  // Keep the preview ramp identical to Rust clip_fades(): explicit fades are
  // maxed with overlap/transition lengths and clamped to the clip duration.
  const fadeIn = Math.min(clip.duration, Math.max(clip.fadeIn, overlapPrev));
  let fadeOut = Math.max(clip.fadeOut, clip.crossfade);
  if (clip.transition !== "none" && siblings.length >= 2) {
    fadeOut = Math.max(fadeOut, clip.transitionDuration);
  }
  fadeOut = clamp(fadeOut, 0, clip.duration);
  let alpha = 1;
  if (fadeIn > 0) alpha *= clamp(localTime / fadeIn, 0, 1);
  if (fadeOut > 0) alpha *= clamp((clip.duration - localTime) / fadeOut, 0, 1);
  return clamp(alpha, 0, 1);
}

export interface ActiveVisual {
  track: StudioTrack;
  clip: StudioClip;
  localTime: number;
  siblings: StudioClip[];
}

export function visualClipsAt(project: StudioProject, time: number): ActiveVisual[] {
  const soloAny = project.tracks.some((t) => t.solo);
  const active: ActiveVisual[] = [];
  // Array order is top-to-bottom; render bottom-to-top so higher tracks draw last.
  for (let trackIndex = project.tracks.length - 1; trackIndex >= 0; trackIndex--) {
    const track = project.tracks[trackIndex];
    if (!["video", "overlay", "text", "sticker"].includes(track.kind)) continue;
    if (track.muted) continue;
    if (soloAny && !track.solo) continue;
    for (const clip of track.clips) {
      if (time >= clip.start && time < clip.start + clip.duration) {
        active.push({ track, clip, localTime: time - clip.start, siblings: track.clips });
      }
    }
  }
  return active;
}

/** True when a normal-blend visual layer is guaranteed to hide everything
 * below it for the whole viewport at this instant. Preview rendering uses this
 * conservative test to avoid mounting/decoding fully occluded tracks. Images
 * and non-MP4 video containers (for example alpha WebM/MOV overlays) with a
 * live preview URL are never treated as opaque; unresolved placeholders and
 * MP4 video frames are opaque. Cover-fitted video fills the stage even when
 * its source aspect differs; contain-fitted video only occludes when the
 * source and stage aspect ratios match. */
function coversPreviewStage(
  project: StudioProject,
  item: ActiveVisual,
  assets: Record<string, StudioAsset>,
  previewUrls: Record<string, string>,
): boolean {
  const { clip, localTime, siblings } = item;
  if (clip.kind !== "media" && clip.kind !== "image") return false;
  if (clip.blend !== "normal" || clip.chromaKey.enabled) return false;
  const asset = clip.assetId ? assets[clip.assetId] : undefined;
  const hasPreviewUrl = Boolean(asset?.url || (clip.assetId && previewUrls[clip.assetId]));
  if (hasPreviewUrl) {
    if (clip.kind === "image" || !asset) return false;
    // Unknown dimensions cannot prove a full-frame cover: `NaN <= 0` is false
    // and `Math.abs(NaN - aspect) > 0.01` is false, so a NaN asset was read as
    // aspect-matched and culled every track below it.
    if (!Number.isFinite(asset.width) || !Number.isFinite(asset.height)) return false;
    if (asset.width <= 0 || asset.height <= 0) return false;
    // Older/browser asset records can omit `path`; keep the layer instead of
    // throwing while deciding whether the container can carry alpha.
    if (typeof asset.path !== "string" || !asset.path.toLowerCase().endsWith(".mp4")) return false;
    if (clip.fit === "contain") {
      const stageAspect = project.aspect === "9:16" ? 9 / 16 : 16 / 9;
      if (Math.abs(asset.width / asset.height - stageAspect) > 0.01) return false;
    }
  }
  const tr = transformAt(clip, localTime, siblings);
  return (
    tr.opacity >= 0.999 &&
    Math.abs(tr.posX) < 1e-4 &&
    Math.abs(tr.posY) < 1e-4 &&
    Math.abs(tr.scale - 1) < 1e-4 &&
    Math.abs(tr.rotation) < 1e-4
  );
}

/** Active visual layers after conservative opaque-occlusion culling, still in
 * bottom-to-top draw order. A full-frame opaque normal-blend layer makes every
 * lower track invisible, so a 64-track project only mounts the layers that can
 * actually contribute pixels. */
export function visiblePreviewClipsAt(
  project: StudioProject,
  time: number,
  assets: Record<string, StudioAsset>,
  previewUrls: Record<string, string> = {},
): ActiveVisual[] {
  const active = visualClipsAt(project, time);
  const visible: ActiveVisual[] = [];
  for (let i = active.length - 1; i >= 0; i--) {
    const item = active[i];
    visible.push(item);
    if (coversPreviewStage(project, item, assets, previewUrls)) break;
  }
  return visible.reverse();
}

export function audioClipsAt(project: StudioProject, time: number): ActiveVisual[] {
  const soloAny = project.tracks.some((t) => t.solo);
  const active: ActiveVisual[] = [];
  for (const track of project.tracks) {
    if (track.muted) continue;
    if (soloAny && !track.solo) continue;
    for (const clip of track.clips) {
      if (clip.kind !== "audio" && clip.kind !== "media") continue;
      if (time >= clip.start && time < clip.start + clip.duration) {
        active.push({ track, clip, localTime: time - clip.start, siblings: track.clips });
      }
    }
  }
  return active;
}

/** Deterministic audio-mix contract shared with Rust `studio.rs`
 *  (`AUDIO_DUCKING_GAIN` / `AUDIO_NORMALIZE_*` / `AUDIO_MIX_CEILING`).
 *  Ducking drops to 0.28 while any audible non-ducking clip is active.
 *  Normalize is a real peak leveler: the clip is raised or lowered toward
 *  `STUDIO_NORMALIZE_TARGET_PEAK`, bounded to ±12 dB, using the shared
 *  `studio_peaks` cache. The master soft-knee limiter is applied identically
 *  to the WebAudio preview and the FFmpeg render, so stacked clips cannot
 *  diverge above the previewed ceiling. Both engines run the limiter at 4x
 *  sample rate to catch inter-sample peaks, and the 0.88 target / 0.89 ceiling
 *  leave ~1 dBFS codec headroom for lossy AAC delivery. */
export const STUDIO_DUCKING_GAIN = 0.28;
export const STUDIO_NORMALIZE_TARGET_PEAK = 0.88;
export const STUDIO_NORMALIZE_MIN_GAIN = 0.25;
export const STUDIO_NORMALIZE_MAX_GAIN = 4;
export const STUDIO_MIX_CEILING = 0.89;
export const STUDIO_LIMITER_KNEE = 0.88;
export const STUDIO_LIMITER_SAMPLES = 8001;
export const STUDIO_LIMITER_OVERSAMPLE = "4x" as const;
export const STUDIO_LIMITER_OVERSAMPLE_RATE = 192000;

export function peakFromBuckets(buckets: readonly number[]): number {
  let peak = 0;
  for (const value of buckets) {
    if (Number.isFinite(value) && value > peak) peak = value;
  }
  return Math.min(1, Math.max(0, peak));
}

/** Maximum absolute sample across every channel. A mono downmix can cancel
 *  anti-phase stereo (L=+x, R=-x) and understate the peak the per-channel
 *  preview and FFmpeg limiter actually process. */
export function peakAcrossChannels(channels: readonly Float32Array[]): number {
  let peak = 0;
  for (const channel of channels) {
    for (let index = 0; index < channel.length; index++) {
      const level = Math.abs(channel[index]);
      if (Number.isFinite(level) && level > peak) peak = level;
    }
  }
  return peak;
}

/** One channel's contribution to the stereo mix: [input channel, left gain, right gain]. */
export type StereoDownmixTap = readonly [channel: number, left: number, right: number];

/** FFmpeg's default stereo downmix (`aformat=channel_layouts=stereo`) for the
 *  layouts the preview mirrors: quad, 5.1 and 7.1. LFE is dropped in every
 *  layout and the surround/centre channels sit at -3 dB (1/sqrt(2)).
 *  WebAudio's own speaker downmix disagrees for quad (0.5 average) and 7.1
 *  (not a speaker layout, so it falls back to discrete L/R only), and it runs
 *  at the destination after the master limiter. The preview builds this matrix
 *  explicitly before the limiter so both renderers limit the same stereo mix.
 *  Rust mirror: `has_ffmpeg_stereo_downmix()` / `audio_peak_filter()`. */
export function stereoDownmixTaps(channels: number): readonly StereoDownmixTap[] | null {
  const half = Math.SQRT1_2;
  if (channels === 4) {
    return [
      [0, 1, 0],
      [1, 0, 1],
      [2, half, 0],
      [3, 0, half],
    ];
  }
  if (channels === 6) {
    return [
      [0, 1, 0],
      [1, 0, 1],
      [2, half, half],
      [4, half, 0],
      [5, 0, half],
    ];
  }
  if (channels === 8) {
    return [
      [0, 1, 0],
      [1, 0, 1],
      [2, half, half],
      [4, half, 0],
      [5, 0, half],
      [6, half, 0],
      [7, 0, half],
    ];
  }
  return null;
}

/** Peak of the stereo mix after the FFmpeg-matching downmix. Normalize must
 *  target the stereo signal the limiter actually sees: measuring raw 5.1/7.1
 *  channels underestimates the summed mix by up to ~8 dB and drives the
 *  limiter into its ceiling. Mirrors `analyze_audio_peak()` in studio.rs. */
export function stereoDownmixPeak(channels: readonly Float32Array[]): number {
  const taps = stereoDownmixTaps(channels.length);
  if (!taps) return peakAcrossChannels(channels);
  const frames = channels[0]?.length ?? 0;
  let peak = 0;
  for (let frame = 0; frame < frames; frame++) {
    let left = 0;
    let right = 0;
    for (const [index, l, r] of taps) {
      const sample = channels[index]?.[frame] ?? 0;
      if (l) left += sample * l;
      if (r) right += sample * r;
    }
    const level = Math.max(Math.abs(left), Math.abs(right));
    if (Number.isFinite(level) && level > peak) peak = level;
  }
  return peak;
}

export function normalizeGainForPeak(peak: number): number {
  if (!Number.isFinite(peak) || peak <= 0.0001) return 1;
  return clamp(
    STUDIO_NORMALIZE_TARGET_PEAK / peak,
    STUDIO_NORMALIZE_MIN_GAIN,
    STUDIO_NORMALIZE_MAX_GAIN,
  );
}

/** Shared soft-knee limiter transfer function. Inputs outside [-1, 1] are
 *  clamped by WaveShaperNode before evaluation, matching the Rust `aeval`
 *  formula which clamps `abs(x)` to 1 first. The WebAudio shaper and FFmpeg
 *  stage both evaluate it at 4x sample rate so inter-sample peaks are shaped
 *  too. Below the knee it is transparent; above it the curve rises smoothly to
 *  `STUDIO_MIX_CEILING`. Rust mirror: `audio_limiter_expr()` in studio.rs. */
export function studioLimiterSample(input: number): number {
  if (!Number.isFinite(input)) return 0;
  const a = Math.min(1, Math.abs(input));
  if (a <= STUDIO_LIMITER_KNEE) return input;
  const t = clamp(
    (a - STUDIO_LIMITER_KNEE) / (1 - STUDIO_LIMITER_KNEE),
    0,
    1,
  );
  const shaped =
    STUDIO_LIMITER_KNEE +
    (STUDIO_MIX_CEILING - STUDIO_LIMITER_KNEE) * t * (2 - t);
  return input < 0 ? -shaped : shaped;
}

export function studioLimiterCurve(samples = STUDIO_LIMITER_SAMPLES): Float32Array<ArrayBuffer> {
  const count = Math.max(3, Math.floor(samples));
  const curve = new Float32Array(count);
  for (let i = 0; i < count; i++) {
    const input = -1 + (2 * i) / (count - 1);
    curve[i] = studioLimiterSample(input);
  }
  return curve;
}

export function clipAudioGain(
  clip: StudioClip,
  localTime: number,
  hasVoice: boolean,
  assetPeak = 0,
  siblings: StudioClip[] = [],
): number {
  // Share the visual fade envelope with Rust `clip_fades()` so explicit
  // fades, one-click transitions and overlap-derived auto-crossfades ramp
  // the preview audio and the FFmpeg audio chain identically. Every positive
  // duration counts, including <=2ms auto-overlaps; native audio quantizes
  // fades to the nearest 48kHz sample (at least one for a positive duration).
  let g = clip.volume * transitionAlpha(clip, siblings, localTime);
  if (clip.ducking && hasVoice) g *= STUDIO_DUCKING_GAIN;
  return g * (clip.normalize ? normalizeGainForPeak(assetPeak) : 1);
}

/** Result of the native `studio_peaks` probe for a file with no audio stream:
 * `peaks_for()` returns `buckets: []` and `channels: 0` before writing either
 * the waveform or the peak cache. A clip-library source asset is stamped
 * `hasAudio: true` from `Clip` metadata (the library index does not store
 * ffprobe streams), so without this check the preview treats a silent
 * recording as a ducking voice while the exporter re-probes the file and
 * never ducks. Unknown/incomplete hosts return null and keep the declared
 * flag so MockCore placeholders and legacy peak caches stay conservative. */
export function audioProbeHasStream(
  result: Pick<StudioPeaks, "buckets" | "channels"> | null | undefined,
): boolean | null {
  if (!result) return null;
  if (typeof result.channels === "number" && result.channels > 0) return true;
  if (
    result.channels === 0 &&
    Array.isArray(result.buckets) &&
    result.buckets.length === 0
  ) {
    return false;
  }
  return null;
}

/** Overlay `studio_peaks`-confirmed silence onto the preview asset map.
 * `audioMixAt()`, `projectHasAudio()` and PreviewStage's `<audio>` mount all
 * consume this map, so the preview agrees with `resolve_project_media()`'s
 * re-probe without mutating the saved project (which may still be opened by
 * an older build that learns audio from the same probe). */
export function applySilentAssetAudio(
  assets: Record<string, StudioAsset>,
  silent: Record<string, boolean>,
): Record<string, StudioAsset> {
  let next: Record<string, StudioAsset> | null = null;
  for (const [id, confirmedSilent] of Object.entries(silent)) {
    if (!confirmedSilent) continue;
    const asset = assets[id];
    if (!asset || !asset.hasAudio) continue;
    if (!next) next = { ...assets };
    next[id] = { ...asset, hasAudio: false, channels: 0 };
  }
  return next ?? assets;
}

/** Active audible clips with the per-clip gain used by the preview elements.
 * Rust's build_audio_node skips silent assets and clips at or below -80 dB
 * before ducking, so a muted voice or an audio-less media clip must not duck
 * the bed in the browser preview either. `assetPeaks` is the shared peak
 * cache (`studio_peaks` buckets max), making normalize deterministic across
 * both renderers. */
export function audioMixAt(
  project: StudioProject,
  time: number,
  assets: Record<string, StudioAsset> = {},
  assetPeaks: Record<string, number> = {},
): Array<ActiveVisual & { gain: number }> {
  const active = audioClipsAt(project, time).filter(({ clip }) => {
    if (clip.volume <= 0.0001) return false;
    const asset = clip.assetId ? assets[clip.assetId] : undefined;
    return !asset || asset.hasAudio;
  });
  const hasVoice = active.some(({ clip }) => !clip.ducking);
  return active.map((item) => ({
    ...item,
    gain: clipAudioGain(
      item.clip,
      item.localTime,
      hasVoice,
      item.clip.assetId ? assetPeaks[item.clip.assetId] ?? 0 : 0,
      item.siblings,
    ),
  }));
}

/** Preview mix gain (sum of the per-clip gains the Rust mixer applies before
 *  the shared master limiter). */
export function audioGainAt(
  project: StudioProject,
  time: number,
  assets: Record<string, StudioAsset> = {},
  assetPeaks: Record<string, number> = {},
): number {
  let gain = 0;
  for (const { gain: clipGain } of audioMixAt(project, time, assets, assetPeaks)) gain += clipGain;
  return clamp(gain, 0, 2);
}

export interface StudioAudioMeterLevel {
  gain: number;
  percent: number;
  db: number | null;
}

/** Meter contract: a stopped transport shows the no-signal floor (0% / -inf)
 *  even when the playhead sits over stacked clips. Only an active transport
 *  reads the active-clip gain (fades, ducking and peak-driven normalize are
 *  already included by audioGainAt) and reports the live percentage. */
export function audioMeterLevel(gain: number, playing: boolean): StudioAudioMeterLevel {
  const live = playing && Number.isFinite(gain) ? clamp(gain, 0, 2) : 0;
  return {
    gain: live,
    percent: Math.round(live * 100),
    db: live > 0 ? 20 * Math.log10(live) : null,
  };
}

/** Audio-mix fingerprint used to cache the preview's AAC delivery-trim probe.
 *  Visual edits (captions, colors, effects) keep the fingerprint stable so the
 *  preview does not re-run the FFmpeg probe for an unchanged mix. Any field
 *  that changes `clipAudioGain()` must be present: explicit fades, one-click
 *  transitions and overlap auto-crossfades all feed the same normalized /
 *  ducked audio envelope probed by `core.studio_preview_trim`. */
export function previewAudioSignature(project: StudioProject, capped: boolean): string {
  const tracks = project.tracks.map((track) => [
    track.kind,
    track.muted ? 1 : 0,
    track.solo ? 1 : 0,
    track.clips.map((clip) => [
      clip.kind,
      clip.assetId ?? "",
      clip.start.toFixed(4),
      clip.duration.toFixed(4),
      clip.sourceStart.toFixed(4),
      clip.sourceSpan.toFixed(4),
      clip.speed.toFixed(4),
      clip.freeze.toFixed(4),
      clip.volume.toFixed(4),
      clip.fadeIn.toFixed(4),
      clip.fadeOut.toFixed(4),
      clip.transition,
      clip.transitionDuration.toFixed(4),
      clip.crossfade.toFixed(4),
      clip.normalize ? 1 : 0,
      clip.ducking ? 1 : 0,
    ]),
  ]);
  return JSON.stringify([capped ? 1 : 0, project.autoCrossfade ? 1 : 0, tracks]);
}

/** True when at least one audible clip can contribute to the preview mix. */
export function projectHasAudio(
  project: StudioProject,
  assets: Record<string, StudioAsset> = {},
): boolean {
  const soloAny = project.tracks.some((track) => track.solo);
  return project.tracks.some(
    (track) =>
      !track.muted &&
      (!soloAny || track.solo) &&
      track.clips.some((clip) => {
        if (clip.volume <= 0.0001 || clip.kind === "text" || clip.kind === "sticker") return false;
        const asset = clip.assetId ? assets[clip.assetId] : undefined;
        return asset ? asset.hasAudio : clip.kind === "audio";
      }),
  );
}

export function addKeyframeAt(
  project: StudioProject,
  clipId: string,
  at: number,
): { project: StudioProject; keyframeId: string | null } {
  const next = cloneProject(project);
  const found = locateClip(next, clipId);
  if (!found || found.track.locked) return { project, keyframeId: null };
  if (!Number.isFinite(at)) return { project, keyframeId: null };
  const { clip } = found;
  const local = clamp(at - clip.start, 0, clip.duration);
  const existing = clip.keyframes.reduce<StudioKeyframe | null>((match, keyframe) => (
    Math.abs(keyframe.at - local) <= KEYFRAME_TIME_EPSILON ? keyframe : match
  ), null);
  if (existing) {
    // Re-selecting the playhead is not an edit. Appending a second keyframe at
    // the same time made the preview and FFmpeg graph evaluate different spans.
    return { project, keyframeId: existing.id };
  }
  if (clip.keyframes.length >= MAX_KEYFRAMES_PER_CLIP) {
    // Rust normalize_project() stops at the same cap before exporting. A 257th
    // editor keyframe would animate the preview but be dropped from the graph.
    return { project, keyframeId: null };
  }
  // Sample the transform without the clip-level fade/transition envelope.
  // `transformAt()` multiplies `transitionAlpha()` into opacity, so storing
  // its value here baked the fade into the keyframe and then multiplied it a
  // second time during preview/evaluation (and in FFmpeg export). The
  // keyframe curve itself is sampled by `sampleKeyframeAt()`, which also
  // carries the outgoing segment easing so inserting a key in a linear span
  // keeps that span linear.
  const baseTransform: StudioTransform = {
    posX: clip.posX,
    posY: clip.posY,
    scale: clip.scale,
    rotation: clip.rotation,
    opacity: clip.opacity,
  };
  if (clip.keyframes.length === 0) {
    const first = makeKeyframe(0, baseTransform);
    first.easing = "ease-in-out";
    const last = makeKeyframe(clip.duration, baseTransform);
    last.easing = "ease-in-out";
    clip.keyframes = local > 0.05 && local < clip.duration - 0.05
      ? [first, makeKeyframe(local, baseTransform), last]
      : [first, last];
  } else {
    const sample = sampleKeyframeAt(clip.keyframes, local);
    const keyframe = makeKeyframe(local, sample ?? baseTransform);
    if (sample) keyframe.easing = sample.easing;
    clip.keyframes.push(keyframe);
    clip.keyframes.sort((a, b) => a.at - b.at);
  }
  const match = clip.keyframes.reduce((best, k) =>
    Math.abs(k.at - local) < Math.abs(best.at - local) ? k : best,
  );
  next.updatedAt = nowIso();
  return { project: normalizeProject(next), keyframeId: match.id };
}

export function updateKeyframe(
  project: StudioProject,
  clipId: string,
  keyframeId: string,
  patch: Partial<StudioKeyframe>,
): StudioProject {
  const next = cloneProject(project);
  const found = locateClip(next, clipId);
  if (!found || found.track.locked) return project;
  const kf = found.clip.keyframes.find((k) => k.id === keyframeId);
  if (!kf) return project;
  for (const field of ["at", "posX", "posY", "scale", "rotation", "opacity"] as const) {
    const value = patch[field];
    if (value !== undefined && !Number.isFinite(value)) return project;
  }
  Object.assign(kf, patch);
  kf.at = clamp(kf.at, 0, found.clip.duration);
  kf.scale = clamp(kf.scale, 0.05, 4);
  kf.opacity = clamp(kf.opacity, 0, 1);
  kf.posX = clamp(kf.posX, -2, 2);
  kf.posY = clamp(kf.posY, -2, 2);
  kf.rotation = clamp(kf.rotation, -180, 180);
  found.clip.keyframes.sort((a, b) => a.at - b.at);
  next.updatedAt = nowIso();
  const normalized = normalizeProject(next);
  return documentUnchanged(project, normalized) ? project : normalized;
}

export function removeKeyframe(project: StudioProject, clipId: string, keyframeId: string): StudioProject {
  const next = cloneProject(project);
  const found = locateClip(next, clipId);
  if (!found || found.track.locked) return project;
  const remaining = found.clip.keyframes.filter((k) => k.id !== keyframeId);
  // Removing a keyframe that is no longer in the clip is not an edit either.
  if (remaining.length === found.clip.keyframes.length) return project;
  found.clip.keyframes = remaining;
  next.updatedAt = nowIso();
  return normalizeProject(next);
}

export function resetTransform(project: StudioProject, clipId: string): StudioProject {
  return updateClip(project, clipId, {
    scale: 1,
    rotation: 0,
    posX: 0,
    posY: 0,
    opacity: 1,
    keyframes: [],
  });
}

export function applyOneClickEffect(
  project: StudioProject,
  clipId: string,
  effect: StudioEffect,
): StudioProject {
  switch (effect.type) {
    case "speed":
      return changeClipSpeed(project, clipId, effect.speed);
    case "freeze":
      return setClipFreeze(project, clipId, effect.seconds);
    case "color":
      return updateClip(project, clipId, { colorPreset: effect.preset });
    case "transition":
      return updateClip(project, clipId, {
        transition: effect.preset,
        transitionDuration: effect.preset === "none" ? 0 : 0.4,
      });
    case "pip":
      return updateClip(project, clipId, { scale: 0.36, posX: 0.56, posY: -0.48, fit: "cover" });
    case "shorts-blur":
      return updateClip(project, clipId, { backgroundBlur: effect.enabled });
    case "blend":
      return updateClip(project, clipId, { blend: effect.blend });
    case "chroma":
      return updateClip(project, clipId, (clip) => ({
        chromaKey: { ...clip.chromaKey, enabled: effect.enabled },
      }));
    case "normalize":
      return updateClip(project, clipId, { normalize: effect.enabled });
    case "ducking":
      return updateClip(project, clipId, { ducking: effect.enabled });
  }
}

/**
 * Resolve an export preset against the live project.
 *
 * Platform presets pin their delivery geometry (YouTube 1080p60 is always
 * 1920×1080/60fps, even for a vertical project). The `local` preset instead
 * promises "the current project settings", so it inherits the project's own
 * width/height/fps/aspect instead of force-converting the render to 1080p60
 * 16:9. Non-local presets return their fixed table entry unchanged, and the
 * table itself is never mutated.
 */
export function resolveExportPreset(
  project: Pick<StudioProject, "width" | "height" | "fps" | "aspect">,
  presetId: StudioExportPresetId,
): StudioExportPreset {
  const preset = EXPORT_PRESETS.find((p) => p.id === presetId) ?? EXPORT_PRESETS[0];
  if (preset.id !== "local") return preset;
  return {
    ...preset,
    width: project.width,
    height: project.height,
    fps: project.fps,
    aspect: project.aspect,
  };
}

export function presetToRenderRequest(
  project: StudioProject,
  presetId: StudioExportPresetId,
  codecOverride?: StudioCodec,
  destination: string | null = null,
): StudioRenderRequest {
  const preset = resolveExportPreset(project, presetId);
  const renderProject = cloneProject(project);
  renderProject.width = preset.width;
  renderProject.height = preset.height;
  renderProject.fps = preset.fps;
  renderProject.aspect = preset.aspect;
  if (preset.backgroundBlur) {
    for (const track of renderProject.tracks) {
      if (track.kind !== "video" && track.kind !== "overlay") continue;
      for (const clip of track.clips) {
        if (clip.kind === "media" || clip.kind === "image") clip.backgroundBlur = true;
      }
    }
  }
  return {
    project: renderProject,
    preset: preset.id,
    codec: codecOverride ?? preset.codec,
    width: preset.width,
    height: preset.height,
    fps: preset.fps,
    capMb: preset.capMb === 0 ? null : preset.capMb,
    bitrateKbps: preset.bitrateKbps,
    destination,
  };
}

export function createHistory<T>(present: T, limit = HISTORY_LIMIT): StudioHistory<T> {
  return { past: [], present, future: [], limit } as StudioHistory<T> & { limit: number };
}

export function commitHistory<T>(
  history: StudioHistory<T> & { limit?: number },
  next: T,
): StudioHistory<T> {
  if (Object.is(next, history.present)) return history;
  const limit = history.limit ?? HISTORY_LIMIT;
  return {
    past: [...history.past, history.present].slice(-limit),
    present: next,
    future: [],
    ...(history.limit !== undefined ? { limit } : {}),
  } as StudioHistory<T>;
}

export function undoHistory<T>(history: StudioHistory<T> & { limit?: number }): StudioHistory<T> {
  if (!history.past.length) return history;
  const previous = history.past[history.past.length - 1];
  return {
    past: history.past.slice(0, -1),
    present: previous,
    future: [history.present, ...history.future],
    ...(history.limit !== undefined ? { limit: history.limit } : {}),
  } as StudioHistory<T>;
}

export function redoHistory<T>(history: StudioHistory<T> & { limit?: number }): StudioHistory<T> {
  if (!history.future.length) return history;
  const next = history.future[0];
  return {
    past: [...history.past, history.present],
    present: next,
    future: history.future.slice(1),
    ...(history.limit !== undefined ? { limit: history.limit } : {}),
  } as StudioHistory<T>;
}

export function historyFlags(history: StudioHistory<unknown>) {
  return { canUndo: history.past.length > 0, canRedo: history.future.length > 0 };
}

/** Studio time labels read MM:SS(.f) below an hour and switch to H:MM:SS(.f)
 *  from 60 minutes on, so a long timeline does not render "60:00" or "120:00".
 *  fraction: "none" | "tenths" | "hundredths"; padMinutes keeps the 2-digit
 *  minute field that the transport timecode has always used. */
export function formatStudioTime(
  sec: number,
  fraction: "none" | "tenths" | "hundredths" = "none",
  padMinutes = false,
): string {
  const safe = Math.max(0, Number.isFinite(sec) ? sec : 0);
  // Round at the displayed precision before splitting the fields. Truncating
  // `(safe % 1) * 100` turned 3599.99 into "59:59.98" and 3599.999 into
  // "59:59.99" instead of carrying into the next second/minute/hour.
  const scale = fraction === "hundredths" ? 100 : fraction === "tenths" ? 10 : 1;
  const total = Math.round(safe * scale);
  const hours = Math.floor(total / (3600 * scale));
  const minutes = Math.floor((total % (3600 * scale)) / (60 * scale));
  const seconds = Math.floor((total % (60 * scale)) / scale);
  const ticks = total % scale;
  const ss = String(seconds).padStart(2, "0");
  const mm = hours > 0 || padMinutes ? String(minutes).padStart(2, "0") : String(minutes);
  const fractionText =
    fraction === "hundredths"
      ? `.${String(ticks).padStart(2, "0")}`
      : fraction === "tenths"
        ? `.${String(ticks).padStart(1, "0")}`
        : "";
  return hours > 0 ? `${hours}:${mm}:${ss}${fractionText}` : `${mm}:${ss}${fractionText}`;
}
