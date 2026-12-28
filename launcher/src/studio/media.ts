/* Media-bin import and preview URL helpers. The Tauri core owns probing and
 * proxy generation; the browser build reads basic metadata from File objects
 * so drag/drop and the visual harness work without inventing render output. */
import { core, isRealCore } from "../core/client";
import { assetKindForMime, clamp, uid } from "./model.ts";
import type { StudioAsset } from "./types.ts";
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

function mediaElementMetadata(url: string, kind: "video" | "audio"): Promise<{ duration: number; width: number; height: number; hasAudio: boolean }> {
  return new Promise((resolve) => {
    const el = document.createElement(kind === "video" ? "video" : "audio");
    let settled = false;
    const finish = (value: { duration: number; width: number; height: number; hasAudio: boolean }) => {
      if (settled) return;
      settled = true;
      el.removeAttribute("src");
      el.load();
      resolve(value);
    };
    const timer = window.setTimeout(
      () => finish({ duration: 10, width: kind === "video" ? 1920 : 0, height: kind === "video" ? 1080 : 0, hasAudio: true }),
      3500,
    );
    el.preload = "metadata";
    el.onloadedmetadata = () => {
      window.clearTimeout(timer);
      finish({
        duration: Number.isFinite(el.duration) && el.duration > 0 ? el.duration : 10,
        width: kind === "video" ? (el as HTMLVideoElement).videoWidth || 1920 : 0,
        height: kind === "video" ? (el as HTMLVideoElement).videoHeight || 1080 : 0,
        hasAudio: kind === "audio" ? true : mediaElementHasAudio(el),
      });
    };
    el.onerror = () => {
      window.clearTimeout(timer);
      finish({ duration: 10, width: kind === "video" ? 1920 : 0, height: kind === "video" ? 1080 : 0, hasAudio: true });
    };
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

function imageMetadata(url: string): Promise<{ width: number; height: number }> {
  return new Promise((resolve) => {
    const img = new Image();
    const timer = window.setTimeout(() => resolve({ width: 1920, height: 1080 }), 2500);
    img.onload = () => {
      window.clearTimeout(timer);
      resolve({ width: img.naturalWidth || 1920, height: img.naturalHeight || 1080 });
    };
    img.onerror = () => {
      window.clearTimeout(timer);
      resolve({ width: 1920, height: 1080 });
    };
    img.src = url;
  });
}

/** Browser/MockCore path: turn File objects from <input> or OS drop into
 *  StudioAssets with blob preview URLs. This is also the only source of real
 *  pixels in the headless visual harness. */
export async function importBrowserFiles(files: File[]): Promise<StudioAsset[]> {
  const accepted = files.filter((file) => assetKindForMime(file.name, file.type));
  const assets = await Promise.all(
    accepted.map(async (file) => {
      const kind = assetKindForMime(file.name, file.type) as StudioAsset["kind"];
      const url = URL.createObjectURL(file);
      let durationSec = 5;
      let width = 0;
      let height = 0;
      let fps = 0;
      let hasAudio = kind !== "image";
      let channels = 0;
      if (kind === "video") {
        const meta = await mediaElementMetadata(url, "video");
        durationSec = meta.duration;
        width = meta.width;
        height = meta.height;
        fps = 30;
        hasAudio = meta.hasAudio;
        if (hasAudio) channels = await browserMediaChannels(url);
      } else if (kind === "audio") {
        const meta = await mediaElementMetadata(url, "audio");
        durationSec = meta.duration;
        hasAudio = meta.hasAudio;
        if (hasAudio) channels = await browserMediaChannels(url);
      } else {
        const meta = await imageMetadata(url);
        width = meta.width;
        height = meta.height;
      }
      return {
        id: uid("asset"),
        name: file.name,
        kind,
        path: `mock://local/${encodeURIComponent(file.name)}`,
        url,
        durationSec,
        width,
        height,
        fps,
        hasAudio,
        channels,
        sizeBytes: file.size,
      } satisfies StudioAsset;
    }),
  );
  for (const asset of assets) if (asset.url) previewUrls.set(asset.id, asset.url);
  return assets;
}

/** Native path: accept a mix of arbitrary local video/image/audio paths from
 *  drag/drop or the OS file picker. The Rust core validates extension, probes
 *  duration/dimensions and returns metadata; project JSON stores the link. */
export async function importNativePaths(paths: string[]): Promise<StudioAsset[]> {
  const unique = [...new Set(paths)].filter((path) => path.trim().length > 0);
  if (!unique.length) return [];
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

export async function importFromPicker(): Promise<StudioAsset[]> {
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
