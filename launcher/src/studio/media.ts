/* Media-bin import and preview URL helpers. The Tauri core owns probing and
 * proxy generation; the browser build reads basic metadata from File objects
 * so drag/drop and the visual harness work without inventing render output. */
import { core, isRealCore } from "../core/client";
import { assetKindForMime, clamp, uid } from "./model.ts";
import type { StudioAsset, StudioMediaImportResult, StudioMediaRejection, StudioMediaRejectReason } from "./types.ts";
import { mediaElementHasAudio } from "./mediaProbe.ts";

export const STUDIO_MEDIA_EXTENSIONS = [
  "mp4",
  "mov",
  "mkv",
  "webm",
  "m4v",
  "png",
  "jpg",
  "jpeg",
  "webp",
  "gif",
  "bmp",
  "mp3",
  "wav",
  "ogg",
  "oga",
  "m4a",
  "aac",
  "flac",
] as const;

/* Keep the picker/dialog filter and <input accept> on the same list as
 * assetKindForMime() and the Rust extension_kind() allowlist, so a format that
 * drag&drop accepts is never hidden from the file picker. */
export const STUDIO_MEDIA_ACCEPT = `${STUDIO_MEDIA_EXTENSIONS.map((ext) => `.${ext}`).join(",")},video/*,image/*,audio/*`;

const previewUrls = new Map<string, string>();

type MediaElementMetadata =
  | { ok: true; duration: number; width: number; height: number; hasAudio: boolean }
  | { ok: false };

function mediaElementMetadata(url: string, kind: "video" | "audio"): Promise<MediaElementMetadata> {
  return new Promise((resolve) => {
    const el = document.createElement(kind === "video" ? "video" : "audio");
    let settled = false;
    const finish = (value: MediaElementMetadata) => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      el.onloadedmetadata = null;
      el.onerror = null;
      el.removeAttribute("src");
      el.load();
      resolve(value);
    };
    const timer = window.setTimeout(() => finish({ ok: false }), 3500);
    el.preload = "metadata";
    el.onloadedmetadata = () => {
      /* A 0-byte or corrupt blob fails here (or fires onerror); never invent
       * placeholder duration/dimensions for it. */
      if (!Number.isFinite(el.duration) || el.duration <= 0) {
        finish({ ok: false });
        return;
      }
      const video = el as HTMLVideoElement;
      finish({
        ok: true,
        duration: el.duration,
        width: kind === "video" ? video.videoWidth : 0,
        height: kind === "video" ? video.videoHeight : 0,
        hasAudio: kind === "audio" ? true : mediaElementHasAudio(el),
      });
    };
    el.onerror = () => finish({ ok: false });
    el.src = url;
  });
}

/** Browser/MockCore has no ffprobe, so decode the blob once to learn the real
 *  channel count; the native path reads the same value from `probe_media`.
 *  Tauri imports never call this. */
async function browserMediaChannels(url: string): Promise<number> {
  if (typeof window === "undefined" || typeof fetch !== "function") return 0;
  const w = window as typeof window & { webkitOfflineAudioContext?: typeof OfflineAudioContext };
  const Offline = window.OfflineAudioContext ?? w.webkitOfflineAudioContext;
  if (!Offline) return 0;
  try {
    const response = await fetch(url);
    if (!response.ok) return 0;
    const bytes = await response.arrayBuffer();
    if (!bytes.byteLength || bytes.byteLength > 256 * 1024 * 1024) return 0;
    const ctx = new Offline(2, 1, 48000);
    const decoded = await ctx.decodeAudioData(bytes.slice(0));
    return Number.isFinite(decoded.numberOfChannels) ? decoded.numberOfChannels : 0;
  } catch {
    return 0;
  }
}

type ImageMetadata = { ok: true; width: number; height: number } | { ok: false };

function imageMetadata(url: string): Promise<ImageMetadata> {
  return new Promise((resolve) => {
    const img = new Image();
    let settled = false;
    const finish = (value: ImageMetadata) => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      img.onload = null;
      img.onerror = null;
      resolve(value);
    };
    const timer = window.setTimeout(() => finish({ ok: false }), 2500);
    img.onload = () => {
      if (img.naturalWidth > 0 && img.naturalHeight > 0) {
        finish({ ok: true, width: img.naturalWidth, height: img.naturalHeight });
      } else {
        finish({ ok: false });
      }
    };
    img.onerror = () => finish({ ok: false });
    img.src = url;
  });
}

type BrowserImportEntry = { asset: StudioAsset } | { rejection: StudioMediaRejection };

function rejectFile(file: File, reason: StudioMediaRejectReason): BrowserImportEntry {
  const name = file.name || "media";
  return {
    rejection: {
      name,
      path: `mock://local/${encodeURIComponent(name)}`,
      reason,
    },
  };
}

/** Browser/MockCore path: turn File objects from <input> or OS drop into
 *  StudioAssets with blob preview URLs. This is also the only source of real
 *  pixels in the headless visual harness. Each file is validated on its own:
 *  0-byte, unsupported and undecodable files become `rejected` entries instead
 *  of fabricated 10 s assets or silently vanishing. */
export async function importBrowserFiles(files: File[]): Promise<StudioMediaImportResult> {
  const entries = await Promise.all(
    files.map(async (file): Promise<BrowserImportEntry> => {
      const kind = assetKindForMime(file.name, file.type);
      if (!kind) return rejectFile(file, "unsupported");
      if (file.size === 0) return rejectFile(file, "empty");
      const url = URL.createObjectURL(file);
      const unreadable = () => {
        URL.revokeObjectURL(url);
        return rejectFile(file, "unreadable");
      };
      const build = (values: {
        kind: StudioAsset["kind"];
        durationSec: number;
        width: number;
        height: number;
        fps: number;
        hasAudio: boolean;
        channels: number;
      }): BrowserImportEntry => {
        const asset: StudioAsset = {
          id: uid("asset"),
          name: file.name,
          path: `mock://local/${encodeURIComponent(file.name)}`,
          url,
          sizeBytes: file.size,
          ...values,
        };
        previewUrls.set(asset.id, url);
        return { asset };
      };
      if (kind === "video") {
        const meta = await mediaElementMetadata(url, "video");
        if (!meta.ok) return unreadable();
        /* Audio-only containers (an HE-AAC .mp4) load in <video> with a valid
         * duration but no picture; mirror the native effective_asset_kind()
         * reclassification to audio. */
        if (meta.width === 0 && meta.height === 0 && meta.hasAudio) {
          const channels = await browserMediaChannels(url);
          return build({ kind: "audio", durationSec: meta.duration, width: 0, height: 0, fps: 0, hasAudio: true, channels });
        }
        const hasAudio = meta.hasAudio;
        const channels = hasAudio ? await browserMediaChannels(url) : 0;
        return build({ kind: "video", durationSec: meta.duration, width: meta.width, height: meta.height, fps: 30, hasAudio, channels });
      }
      if (kind === "audio") {
        const meta = await mediaElementMetadata(url, "audio");
        if (!meta.ok) return unreadable();
        const hasAudio = meta.hasAudio;
        const channels = hasAudio ? await browserMediaChannels(url) : 0;
        return build({ kind: "audio", durationSec: meta.duration, width: 0, height: 0, fps: 0, hasAudio, channels });
      }
      const meta = await imageMetadata(url);
      if (!meta.ok) return unreadable();
      return build({ kind: "image", durationSec: 5, width: meta.width, height: meta.height, fps: 0, hasAudio: false, channels: 0 });
    }),
  );
  const result: StudioMediaImportResult = { assets: [], rejected: [] };
  for (const entry of entries) {
    if ("asset" in entry) result.assets.push(entry.asset);
    else result.rejected.push(entry.rejection);
  }
  return result;
}

/** Native path: accept a mix of arbitrary local video/image/audio paths from
 *  drag/drop or the OS file picker. The Rust core validates every entry on its
 *  own, probes duration/dimensions, and reports skipped files with a reason. */
export async function importNativePaths(paths: string[]): Promise<StudioMediaImportResult> {
  const unique = [...new Set(paths)].filter((path) => path.trim().length > 0);
  if (!unique.length) return { assets: [], rejected: [] };
  return core.studio_media_import(unique);
}

export async function pickBrowserFiles(): Promise<File[]> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = true;
    input.accept = STUDIO_MEDIA_ACCEPT;
    input.style.position = "fixed";
    input.style.left = "-9999px";
    document.body.appendChild(input);
    let settled = false;
    const done = (files: File[]) => {
      if (settled) return;
      settled = true;
      input.remove();
      resolve(files);
    };
    input.addEventListener("change", () => done([...(input.files ?? [])]), { once: true });
    input.addEventListener("cancel", () => done([]), { once: true });
    input.click();
  });
}

/** Native path: the OS dialog returns absolute paths; Studio then imports them
 *  through the bounded Rust probe. Browser mode uses a hidden file input. */
export async function pickNativePaths(): Promise<string[]> {
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({
    multiple: true,
    directory: false,
    filters: [
      {
        name: "Video, image or audio",
        extensions: [...STUDIO_MEDIA_EXTENSIONS],
      },
    ],
  });
  if (Array.isArray(picked)) return picked;
  return picked ? [picked] : [];
}

export async function importFromPicker(): Promise<StudioMediaImportResult> {
  if (!isRealCore) return importBrowserFiles(await pickBrowserFiles());
  return importNativePaths(await pickNativePaths());
}

/** Resolve a preview URL once per asset. The native core allows only the
 *  explicitly imported file into the asset protocol scope. */
export async function resolveAssetPreview(asset: StudioAsset): Promise<string | null> {
  if (asset.url) return asset.url;
  const cached = previewUrls.get(asset.id);
  if (cached) return cached;
  if (!isRealCore) return null;
  try {
    const url = await core.studio_media_preview(asset);
    previewUrls.set(asset.id, url);
    return url;
  } catch {
    return null;
  }
}

export function forgetAssetPreview(assetId: string) {
  previewUrls.delete(assetId);
}

export function mediaSizeLabel(asset: StudioAsset): string {
  if (!asset.width || !asset.height) return "";
  return `${asset.width}×${asset.height}`;
}

export function storeProgressFrameMeterTarget(pct: number): number {
  return clamp(Math.round(pct), 0, 100);
}

export { isRealCore };
