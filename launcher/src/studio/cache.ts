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

export interface FrameRequestSchedulerOptions {
  /** Maximum number of archive/thumbnail decodes allowed to run together. */
  concurrency?: number;
  /** Minimum spacing between consecutive decoder starts, in milliseconds. */
  gapMs?: number;
  /** Quiet period after a scroll or scrub before queued work may start. */
  idleMs?: number;
}

interface QueuedFrameRequest {
  run: () => Promise<unknown> | unknown;
  gate?: () => boolean;
  cancelled: boolean;
}

/** Bounded, interaction-aware queue for timeline thumbnail decodes.
 *
 *  Virtual scrolling mounts rows in bursts, and a ruler scrub can overlap the
 *  tail of a scroll. `hold("scroll", idleMs)` keeps extending the quiet window,
 *  while `hold("scrub")`/`release("scrub")` brackets a pointer drag. Requests
 *  queued during either interaction stay dormant until every hold clears and
 *  the idle debounce elapses. The returned cancel function removes work before
 *  it reaches `core.studio_frame`, so unmounted rows and clips that left the
 *  viewport cannot leave stale decodes behind. Draining is capped at
 *  `concurrency` active requests and spaced by `gapMs` to keep low-core hosts
 *  from receiving a decode burst on a single animation frame. An optional
 *  `gate` is evaluated immediately before a loader starts; false parks the
 *  request until the next idle cycle so overscan rows never decode after a
 *  gesture ends, while a clip that later enters the viewport is re-evaluated
 *  without forcing a React render on every scroll frame. */
export class FrameRequestScheduler {
  readonly concurrency: number;
  readonly gapMs: number;
  readonly idleMs: number;

  private readonly queue: QueuedFrameRequest[] = [];
  private readonly deferred: QueuedFrameRequest[] = [];
  private readonly holds = new Set<string>();
  private readonly autoTimers = new Map<string, ReturnType<typeof setTimeout>>();
  private active = 0;
  private lastStart = 0;
  private blocked = false;
  private resumeTimer: ReturnType<typeof setTimeout> | null = null;
  private gapTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(options: FrameRequestSchedulerOptions = {}) {
    const concurrency = Number.isFinite(options.concurrency) ? Math.floor(options.concurrency ?? 2) : 2;
    const gapMs = Number.isFinite(options.gapMs) ? Math.max(0, options.gapMs ?? 16) : 16;
    const idleMs = Number.isFinite(options.idleMs) ? Math.max(0, options.idleMs ?? 140) : 140;
    this.concurrency = Math.max(1, concurrency);
    this.gapMs = gapMs;
    this.idleMs = idleMs;
  }

  /** Pause new decodes for `reason`. Passing `autoReleaseMs` makes repeated
   *  calls (a scroll stream) extend one quiet window; omitting it keeps the
   *  hold until `release(reason)` (a ruler scrub ending on pointer-up). */
  hold(reason: string, autoReleaseMs?: number): void {
    this.holds.add(reason);
    this.blocked = true;
    this.clearResumeTimer();
    if (autoReleaseMs === undefined) return;
    const previous = this.autoTimers.get(reason);
    if (previous !== undefined) clearTimeout(previous);
    const wait = Number.isFinite(autoReleaseMs) ? Math.max(0, autoReleaseMs) : this.idleMs;
    const timer = setTimeout(() => {
      this.autoTimers.delete(reason);
      this.holds.delete(reason);
      if (this.holds.size === 0 && this.resumeTimer === null) this.unblock();
    }, wait);
    this.autoTimers.set(reason, timer);
  }

  /** Release an explicit hold and wait `delayMs` before draining queued work.
   *  Other active holds (for example a scroll overlapping a scrub) keep the
   *  queue paused until they clear through their own timer or release. */
  release(reason: string, delayMs = this.idleMs): void {
    this.holds.delete(reason);
    const auto = this.autoTimers.get(reason);
    if (auto !== undefined) {
      clearTimeout(auto);
      this.autoTimers.delete(reason);
    }
    if (this.holds.size > 0) return;
    this.clearResumeTimer();
    const wait = Number.isFinite(delayMs) ? Math.max(0, delayMs) : this.idleMs;
    this.resumeTimer = setTimeout(() => {
      this.resumeTimer = null;
      if (this.holds.size === 0) this.unblock();
    }, wait);
  }

  /** Queue a frame loader and return its cancellation handle. Cancellation
   *  removes work that has not started; an already-running native request can
   *  still populate the bounded cache, but its owner ignores the stale result. */
  schedule(run: () => Promise<unknown> | unknown, gate?: () => boolean): () => void {
    const task: QueuedFrameRequest = { run, gate, cancelled: false };
    this.queue.push(task);
    this.pump();
    return () => {
      task.cancelled = true;
      let index = this.queue.indexOf(task);
      if (index >= 0) this.queue.splice(index, 1);
      index = this.deferred.indexOf(task);
      if (index >= 0) this.deferred.splice(index, 1);
    };
  }

  /** Drop queued work and all scroll/scrub holds. Called when the timeline
   *  unmounts; in-flight requests are already bounded by `concurrency` and the
   *  hook-level live flag discards their result. */
  clear(): void {
    this.holds.clear();
    for (const timer of this.autoTimers.values()) clearTimeout(timer);
    this.autoTimers.clear();
    this.clearResumeTimer();
    this.clearGapTimer();
    this.blocked = false;
    for (const task of this.queue) task.cancelled = true;
    for (const task of this.deferred) task.cancelled = true;
    this.queue.length = 0;
    this.deferred.length = 0;
  }

  /** Re-check gate-parked work after a non-scroll layout change (zoom or
   *  panel resize). Nothing happens while a scroll/scrub hold is active; the
   *  next idle cycle will re-evaluate then. */
  wake(): void {
    if (this.blocked) return;
    if (this.deferred.length > 0) this.queue.unshift(...this.deferred.splice(0));
    this.pump();
  }

  private unblock(): void {
    this.blocked = false;
    this.wake();
  }

  private pump(): void {
    if (this.blocked || this.gapTimer !== null) return;
    while (this.queue.length > 0) {
      if (this.active >= this.concurrency) return;
      const task = this.queue.shift() as QueuedFrameRequest;
      if (task.cancelled) continue;
      if (task.gate && !task.gate()) {
        this.deferred.push(task);
        continue;
      }
      const now = Date.now();
      const wait = this.lastStart > 0 ? this.gapMs - (now - this.lastStart) : 0;
      if (wait > 0) {
        this.queue.unshift(task);
        this.gapTimer = setTimeout(() => {
          this.gapTimer = null;
          this.pump();
        }, wait);
        return;
      }
      this.active++;
      this.lastStart = now;
      let result: Promise<unknown>;
      try {
        result = Promise.resolve(task.run());
      } catch {
        result = Promise.resolve();
      }
      void result
        .catch(() => {})
        .finally(() => {
          this.active--;
          this.pump();
        });
      this.pump();
      return;
    }
  }

  private clearResumeTimer(): void {
    if (this.resumeTimer === null) return;
    clearTimeout(this.resumeTimer);
    this.resumeTimer = null;
  }

  private clearGapTimer(): void {
    if (this.gapTimer === null) return;
    clearTimeout(this.gapTimer);
    this.gapTimer = null;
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
