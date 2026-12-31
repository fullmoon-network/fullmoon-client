/* Low-spec helpers: bounded LRU frame/thumbnail cache, playhead-local decode
 * policy, proxy selection and timeline virtualization arithmetic. */
import type {
  StudioAsset,
  StudioClip,
  StudioVirtualRows,
} from "./types.ts";
import { clamp } from "./model.ts";

export interface LruStats {
  hits: number;
  misses: number;
  evictions: number;
  size: number;
  capacity: number;
  utilization: number;
}

/** Small insertion-ordered LRU with observable hit statistics. Map preserves
 *  insertion order, so re-inserting on read makes the oldest key the first key. */
export class LruCache<K, V> {
  private readonly entries = new Map<K, V>();
  private hits = 0;
  private misses = 0;
  private evictions = 0;

  readonly capacity: number;

  constructor(capacity: number) {
    if (!Number.isInteger(capacity) || capacity < 1) {
      throw new RangeError("LRU capacity must be a positive integer");
    }
    this.capacity = capacity;
  }

  get(key: K): V | undefined {
    if (!this.entries.has(key)) {
      this.misses++;
      return undefined;
    }
    const value = this.entries.get(key) as V;
    this.entries.delete(key);
    this.entries.set(key, value);
    this.hits++;
    return value;
  }

  peek(key: K): V | undefined {
    return this.entries.get(key);
  }

  has(key: K): boolean {
    return this.entries.has(key);
  }

  set(key: K, value: V): this {
    if (this.entries.has(key)) this.entries.delete(key);
    this.entries.set(key, value);
    while (this.entries.size > this.capacity) {
      const oldest = this.entries.keys().next().value as K;
      this.entries.delete(oldest);
      this.evictions++;
    }
    return this;
  }

  delete(key: K): boolean {
    return this.entries.delete(key);
  }

  clear(): void {
    this.entries.clear();
    this.hits = 0;
    this.misses = 0;
    this.evictions = 0;
  }

  keys(): K[] {
    return [...this.entries.keys()];
  }

  stats(): LruStats {
    return {
      hits: this.hits,
      misses: this.misses,
      evictions: this.evictions,
      size: this.entries.size,
      capacity: this.capacity,
      utilization: this.entries.size / this.capacity,
    };
  }
}

/** Frame/thumbnail LRU with in-flight request de-duplication. Keys include the
 *  asset, timestamp, and preview scale so a half-res frame never poisons full. */
export class FrameCache {
  readonly lru: LruCache<string, string>;
  private readonly pending = new Map<string, Promise<string | null>>();

  constructor(capacity = 96) {
    this.lru = new LruCache(capacity);
  }

  key(assetId: string, atSec: number, width: number, scale = 1): string {
    const bucket = Math.round(atSec * 10) / 10;
    return `${assetId}@${bucket.toFixed(1)}:w${Math.max(32, Math.round(width * scale))}`;
  }

  /** Synchronous read for the first render of a recycled timeline row. Without
   *  this, a remounted clip renders an empty thumbnail, schedules a promise and
   *  re-renders once the cached frame resolves. */
  peek(asset: Pick<StudioAsset, "id">, atSec: number, width: number, scale = 1): string | undefined {
    return this.lru.peek(this.key(asset.id, atSec, width, scale));
  }

  async getOrLoad(
    asset: StudioAsset,
    atSec: number,
    width: number,
    scale: number,
    loader: (asset: StudioAsset, atSec: number, width: number) => Promise<string | null>,
  ): Promise<string | null> {
    const key = this.key(asset.id, atSec, width, scale);
    const hit = this.lru.get(key);
    if (hit !== undefined) return hit;
    const inflight = this.pending.get(key);
    if (inflight) return inflight;
    const request = loader(asset, atSec, Math.max(32, Math.round(width * scale)))
      .then((url) => {
        if (url) this.lru.set(key, url);
        return url;
      })
      .catch(() => null)
      .finally(() => this.pending.delete(key));
    this.pending.set(key, request);
    return request;
  }
}

export class PeakCache {
  readonly lru = new LruCache<string, number[]>(24);
  private readonly pending = new Map<string, Promise<number[]>>();

  get(assetId: string): number[] | undefined {
    return this.lru.get(assetId);
  }

  peek(assetId: string): number[] | undefined {
    return this.lru.peek(assetId);
  }

  set(assetId: string, peaks: number[]): void {
    this.lru.set(assetId, peaks);
  }

  /** Load waveform buckets with in-flight de-duplication. Every visible clip
   *  on the same audio track asks for peaks while a row mounts; without this,
   *  four clips queued four identical decodes before the first one finished. */
  load(assetId: string, loader: () => Promise<number[]>): Promise<number[]> {
    const hit = this.lru.peek(assetId);
    if (hit) return Promise.resolve(hit);
    const inflight = this.pending.get(assetId);
    if (inflight) return inflight;
    const request = loader()
      .then((buckets) => {
        if (buckets.length) this.lru.set(assetId, buckets);
        return buckets;
      })
      .finally(() => this.pending.delete(assetId));
    this.pending.set(assetId, request);
    return request;
  }
}

export function chooseProxyHeight(
  asset: Pick<StudioAsset, "kind" | "height">,
  lowSpec: boolean,
  previewScale: 1 | 0.5 | 0.25,
): 480 | 720 {
  if (asset.kind !== "video") return 480;
  if (lowSpec || previewScale <= 0.25) return 480;
  return asset.height > 720 ? 720 : 720;
}

/** Only clips touching the playhead are decoded. Inactive media elements are
 *  unmounted, so fifty tracks do not mean fifty video decoders. */
export function decodeWindow(projectTracks: Array<{ muted: boolean; solo: boolean; clips: StudioClip[] }>, time: number) {
  const soloAny = projectTracks.some((t) => t.solo);
  const active: StudioClip[] = [];
  for (const track of projectTracks) {
    if (track.muted || (soloAny && !track.solo)) continue;
    for (const clip of track.clips) {
      if (time >= clip.start && time < clip.start + clip.duration) active.push(clip);
    }
  }
  return active;
}

export function virtualTrackWindow(
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  total: number,
  overscan = 2,
): StudioVirtualRows {
  // Layout reads can briefly be NaN/Infinity (zero-size element, detached
  // scroll container). A non-finite window used to poison `start`/`end` with
  // NaN, so `tracks.slice(NaN, NaN)` mounted no rows at all.
  const rows = Number.isFinite(total) ? Math.max(0, Math.floor(total)) : 0;
  const height = Number.isFinite(viewportHeight) ? viewportHeight : 0;
  const rowH = Number.isFinite(rowHeight) && rowHeight > 0 ? rowHeight : 0;
  if (rows <= 0 || height <= 0 || rowH <= 0) {
    return { start: 0, end: 0, rendered: 0, total: rows };
  }
  const top = Number.isFinite(scrollTop) ? Math.max(0, scrollTop) : 0;
  // A negative overscan would slide the window past the first visible row and
  // drop rows that are actually on screen.
  const pad = Number.isFinite(overscan) ? Math.max(0, overscan) : 0;
  const first = Math.floor(top / rowH);
  const visible = Math.ceil(height / rowH);
  const start = clamp(first - pad, 0, Math.max(0, rows - 1));
  const end = clamp(first + visible + pad, 0, rows);
  return { start, end, rendered: Math.max(0, end - start), total: rows };
}

/** Horizontal clip culling keeps a 200-clip single lane from mounting every
 *  card; `overscanSec` pre-renders a little off-screen content for smooth pan. */
export function virtualClipWindow(
  clips: StudioClip[],
  viewStartSec: number,
  viewEndSec: number,
  overscanSec = 2,
): StudioClip[] {
  // A detached/zero-size scroller can report NaN or Infinity for its viewport
  // bounds. Culling against those values dropped every clip and blanked the
  // timeline; keep all clips conservatively until a finite window arrives.
  if (!Number.isFinite(viewStartSec) || !Number.isFinite(viewEndSec)) return clips;
  const pad = Number.isFinite(overscanSec) ? Math.max(0, overscanSec) : 0;
  const start = Math.min(viewStartSec, viewEndSec);
  const end = Math.max(viewStartSec, viewEndSec);
  const lo = start - pad;
  const hi = end + pad;
  return clips.filter((clip) => clip.start + clip.duration >= lo && clip.start <= hi);
}

/** Ruler ticks are culled to the visible time window like track rows and
 *  clips. A one hour timeline spans thousands of seconds, so mounting every
 *  tick would defeat the timeline virtualization and re-render thousands of
 *  spans on every scroll or zoom change. */
export function virtualRulerTicks(
  viewStartSec: number,
  viewEndSec: number,
  tickStep: number,
  laneLengthSec: number,
  overscanSec = 1,
): Array<{ at: number; major: boolean }> {
  const step = Math.max(1, Math.round(tickStep || 1));
  const limit = Math.max(0, laneLengthSec);
  if (!Number.isFinite(viewStartSec) || !Number.isFinite(viewEndSec) || limit <= 0) return [];
  const lo = Math.max(0, Math.floor((viewStartSec - overscanSec) / step) * step);
  const hi = Math.min(limit, Math.ceil((viewEndSec + overscanSec) / step) * step);
  const majorEvery = Math.max(1, Math.round((step <= 1 ? 5 : 10) / step));
  const ticks: Array<{ at: number; major: boolean }> = [];
  for (let at = lo; at <= hi; at += step) {
    ticks.push({ at, major: at === 0 || at % majorEvery === 0 });
  }
  return ticks;
}

/** Rolling frame-time meter used by Studio and the benchmark harness. Avoids
 *  storing unbounded samples in long editing sessions. */
export class FrameMeter {
  private samples: number[] = [];
  private last = 0;

  readonly maxSamples: number;

  constructor(maxSamples = 600) {
    this.maxSamples = maxSamples;
  }

  reset(): void {
    this.samples = [];
    this.last = 0;
  }

  tick(nowMs: number): void {
    if (this.last > 0) {
      const delta = nowMs - this.last;
      if (delta > 0 && delta < 1000) {
        this.samples.push(delta);
        if (this.samples.length > this.maxSamples) this.samples.shift();
      }
    }
    this.last = nowMs;
  }

  summary() {
    const sorted = [...this.samples].sort((a, b) => a - b);
    const at = (p: number) => sorted[Math.min(sorted.length - 1, Math.floor(p * (sorted.length - 1)))] ?? 0;
    const mean = sorted.reduce((sum, n) => sum + n, 0) / Math.max(1, sorted.length);
    return {
      frames: sorted.length,
      meanMs: mean,
      fps: mean > 0 ? 1000 / mean : 0,
      p50Ms: at(0.5),
      p95Ms: at(0.95),
      p99Ms: at(0.99),
      maxMs: sorted[sorted.length - 1] ?? 0,
      over33ms: sorted.filter((n) => n > 33.34).length,
    };
  }
}

export interface TimelineViewport {
  scrollTop: number;
  scrollLeft: number;
  width: number;
  height: number;
  pixelsPerSecond: number;
  rowHeight: number;
}

export function visibleTrackRange(projectTracks: unknown[], viewport: TimelineViewport) {
  return virtualTrackWindow(
    viewport.scrollTop,
    viewport.height,
    viewport.rowHeight,
    projectTracks.length,
  );
}


/** Shared across Media Bin and Timeline so a frame requested by one surface is
 *  reused by the other without another decode. */
export const studioFrameCache = new FrameCache(128);
export const studioPeakCache = new PeakCache();
