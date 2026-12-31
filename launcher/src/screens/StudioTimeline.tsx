import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { Icon, type IconName } from "../components/Icon";
import { core } from "../core/client";
import { useT } from "../i18n";
import { usePlayhead, type PlayheadClock } from "../studio/playhead.ts";
import {
  FrameRequestScheduler,
  studioFrameCache,
  studioPeakCache,
  virtualClipWindow,
  virtualRulerTicks,
  virtualTrackWindow,
} from "../studio/cache.ts";
import {
  MIN_CLIP_SEC,
  clamp,
  formatStudioTime,
  maxMediaClipDuration,
  snapTime,
  timelineLength,
} from "../studio/model.ts";
import type {
  StudioAsset,
  StudioClip,
  StudioProject,
  StudioTrack,
  StudioTrackKind,
} from "../studio/types.ts";

const HEADER_W = 248;
const ROW_H = 48;
const THUMB_IDLE_MS = 140;
const THUMB_DECODE_CONCURRENCY = 2;
const THUMB_DECODE_GAP_MS = 16;

interface ThumbViewport {
  top: number;
  left: number;
  width: number;
  height: number;
  pps: number;
}

const TRACK_ICON: Record<StudioTrackKind, IconName> = {
  video: "film",
  overlay: "layers",
  text: "text",
  sticker: "star",
  audio: "music",
};

const TRACK_COLOR: Record<StudioTrackKind, string> = {
  video: "var(--studio-video)",
  overlay: "var(--studio-overlay)",
  text: "var(--studio-text)",
  sticker: "var(--studio-sticker)",
  audio: "var(--studio-audio)",
};

type DragMode = "move" | "trim-start" | "trim-end";

interface ClipDragState {
  clipId: string;
  trackId: string;
  mode: DragMode;
  originStart: number;
  originDuration: number;
  maxDuration: number;
  desiredStart: number;
  desiredDuration: number;
  targetTrackId: string;
  guide: number | null;
}

interface RowProps {
  track: StudioTrack;
  index: number;
  total: number;
  project: StudioProject;
  laneLength: number;
  pps: number;
  viewStart: number;
  viewEnd: number;
  thumbViewport: { current: ThumbViewport };
  thumbScheduler: FrameRequestScheduler;
  selectedClipId: string | null;
  selectedTrackId: string | null;
  drag: ClipDragState | null;
  onSelectTrack: (trackId: string) => void;
  onSelectClip: (clipId: string, trackId: string) => void;
  onClearSelection: () => void;
  onSeek: (time: number) => void;
  onBeginDrag: (event: ReactPointerEvent, clip: StudioClip, track: StudioTrack, mode: DragMode) => void;
  onDropAsset: (event: React.DragEvent, track: StudioTrack) => void;
  onUpdateTrack: (trackId: string, patch: Partial<Pick<StudioTrack, "locked" | "muted" | "solo">>) => void;
  onMoveTrack: (trackId: string, direction: -1 | 1) => void;
  onRemoveTrack: (trackId: string) => void;
  onAddClipHere: (track: StudioTrack) => void;
}

function thumbTime(clip: StudioClip): number {
  return Math.max(0, clip.kind === "image" ? 0.5 : clip.sourceStart + Math.min(clip.sourceSpan * 0.5, clip.sourceSpan - 0.05));
}

function useFrameThumb(
  asset: StudioAsset | undefined,
  clip: StudioClip,
  width: number,
  rowIndex: number,
  viewport: { current: ThumbViewport },
  scheduler: FrameRequestScheduler,
): string | null {
  const thumbable = !!asset && (clip.kind === "media" || clip.kind === "image");
  const at = thumbable ? thumbTime(clip) : 0;
  // Fast-scrolling rows remount constantly; start from the cache so a cached
  // frame paints in the first render instead of scheduling a promise + setState.
  const [url, setUrl] = useState<string | null>(() =>
    thumbable && asset ? studioFrameCache.peek(asset, at, width, 1) ?? null : null,
  );
  useEffect(() => {
    let live = true;
    if (!thumbable || !asset) {
      setUrl(null);
      return;
    }
    const cached = studioFrameCache.peek(asset, at, width, 1);
    if (cached) {
      setUrl(cached);
      return;
    }
    // The gate reads the live scroll position when the scheduler finally runs
    // this task (after a scroll/scrub idle window), so an overscan row never
    // decodes and a clip that left the viewport is deferred without forcing a
    // React render on every scroll frame.
    const inViewport = () => {
      const liveViewport = viewport.current;
      const rowTop = rowIndex * ROW_H;
      if (rowTop + ROW_H <= liveViewport.top || rowTop >= liveViewport.top + liveViewport.height) return false;
      const livePps = Math.max(1, liveViewport.pps);
      const start = Math.max(0, (liveViewport.left - HEADER_W) / livePps);
      const end = Math.max(start, (liveViewport.left + liveViewport.width - HEADER_W) / livePps);
      return clip.start + clip.duration >= start && clip.start <= end;
    };
    const cancel = scheduler.schedule(
      () =>
        studioFrameCache
          .getOrLoad(asset, at, width, 1, (a, sec, w) => core.studio_frame(a, sec, w))
          .then((next) => {
            if (live) setUrl(next);
            return next;
          }),
      inViewport,
    );
    return () => {
      live = false;
      cancel();
    };
  }, [asset, at, clip.duration, clip.start, rowIndex, scheduler, thumbable, viewport, width]);
  return url;
}

function Waveform({ asset }: { asset?: StudioAsset }) {
  const [peaks, setPeaks] = useState<number[]>(() => (asset ? studioPeakCache.peek(asset.id) ?? [] : []));
  useEffect(() => {
    let live = true;
    if (!asset) return;
    const cached = studioPeakCache.peek(asset.id);
    if (cached) {
      setPeaks(cached);
      return;
    }
    void studioPeakCache.load(asset.id, () => core.studio_peaks(asset).then((res) => res.buckets))
      .then((buckets) => {
        if (live && buckets.length) setPeaks(buckets);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [asset]);
  // 44 <i> bars per audio clip dominated the DOM of a virtualized audio row
  // (132 nodes for three clips). Encode the same 44 bars as one SVG path so
  // mounting a row during vertical scroll only appends two nodes.
  const path = useMemo(() => {
    if (!peaks.length) return "";
    const count = 44;
    const step = Math.max(1, Math.floor(peaks.length / count));
    const parts: string[] = [];
    for (let i = 0; i < count; i++) {
      const first = peaks[(i * step) % peaks.length] ?? 0;
      const second = peaks[((i * step + Math.floor(step / 2)) % peaks.length)] ?? 0;
      const value = Math.max(0.08, Math.min(1, Math.max(first, second)));
      const height = Math.max(8, Math.round(value * 100));
      const y = Math.round((100 - height) / 2);
      parts.push(`M${i * 4} ${y}h3v${height}h-3z`);
    }
    return parts.join("");
  }, [peaks]);
  if (!path) return null;
  return (
    <svg className="studio-wave" viewBox="0 0 175 100" preserveAspectRatio="none" aria-hidden>
      <path d={path} />
    </svg>
  );
}

const ClipCard = memo(function ClipCard({
  clip,
  track,
  project,
  pps,
  selected,
  dragging,
  thumbRowIndex,
  thumbViewport,
  thumbScheduler,
  onBeginDrag,
  onSelect,
}: {
  clip: StudioClip;
  track: StudioTrack;
  project: StudioProject;
  pps: number;
  selected: boolean;
  dragging: ClipDragState | null;
  thumbRowIndex: number;
  thumbViewport: { current: ThumbViewport };
  thumbScheduler: FrameRequestScheduler;
  onBeginDrag: RowProps["onBeginDrag"];
  onSelect: (clipId: string, trackId: string) => void;
}) {
  const { t } = useT();
  const override = dragging?.clipId === clip.id ? dragging : null;
  const start = override ? override.desiredStart : clip.start;
  const duration = override ? override.desiredDuration : clip.duration;
  const asset = clip.assetId ? project.assets.find((a) => a.id === clip.assetId) : undefined;
  const thumb = useFrameThumb(asset, clip, 180, thumbRowIndex, thumbViewport, thumbScheduler);
  const left = start * pps;
  const width = Math.max(18, duration * pps);
  const hasFadeIn = clip.fadeIn > 0 || (clip.crossfade > 0 && override == null);
  const hasFadeOut = clip.fadeOut > 0 || clip.crossfade > 0;
  const fadeInPct = Math.min(45, ((clip.fadeIn || clip.crossfade) / Math.max(0.01, duration)) * 100);
  const fadeOutPct = Math.min(45, ((clip.fadeOut || clip.crossfade) / Math.max(0.01, duration)) * 100);
  const badgeBits: string[] = [];
  if ((clip.kind === "media" || clip.kind === "audio") && Math.abs(clip.speed - 1) > 0.001) badgeBits.push(`${clip.speed}×`);
  if (clip.freeze > 0) badgeBits.push("FREEZE");
  if (clip.colorPreset !== "none") badgeBits.push(clip.colorPreset);
  if (clip.keyframes.length > 0) badgeBits.push(`KF ${clip.keyframes.length}`);
  if (clip.chromaKey.enabled) badgeBits.push("KEY");
  if (clip.backgroundBlur) badgeBits.push("BLUR");
  if (clip.blend !== "normal") badgeBits.push(clip.blend);
  if (clip.text?.content) badgeBits.unshift(clip.text.content.slice(0, 20));
  if (clip.sticker?.glyph) badgeBits.unshift(clip.sticker.glyph);

  return (
    <div
      className={`studio-clip kind-${track.kind} ${selected ? "is-selected" : ""} ${track.locked ? "is-locked" : ""}`}
      style={{ left, width }}
      data-studio-clip
      data-clip-id={clip.id}
      data-clip-kind={clip.kind}
      role="button"
      tabIndex={0}
      aria-label={`${clip.name}, ${formatStudioTime(start, "hundredths")}–${formatStudioTime(start + duration, "hundredths")}`}
      aria-pressed={selected}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        onBeginDrag(e, clip, track, "move");
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onSelect(clip.id, track.id);
        }
      }}
    >
      {thumb && clip.kind !== "audio" && (
        <span className="studio-clip-thumb" style={{ backgroundImage: `url(${thumb})` }} aria-hidden />
      )}
      {clip.kind === "audio" && <Waveform asset={asset} />}
      {hasFadeIn && <span className="studio-clip-fade in" style={{ width: `${fadeInPct}%` }} aria-hidden />}
      {hasFadeOut && <span className="studio-clip-fade out" style={{ width: `${fadeOutPct}%` }} aria-hidden />}
      <span className="studio-clip-main">
        <span className="studio-clip-title">
          {clip.kind === "text" ? <Icon name="text" size={11} /> : clip.kind === "sticker" ? <Icon name="star" size={11} /> : clip.kind === "audio" ? <Icon name="music" size={11} /> : <Icon name="film" size={11} />}
          <span>{clip.name}</span>
        </span>
        <span
          className="studio-clip-meta num"
          title={`${formatStudioTime(start, "hundredths")}–${formatStudioTime(start + duration, "hundredths")}`}
        >
          <span>{duration.toFixed(2)}s</span>
          {badgeBits.slice(0, 3).map((bit, i) => (
            <span key={`${bit}-${i}`} className="studio-clip-badge">{bit}</span>
          ))}
        </span>
      </span>
      {!track.locked && (
        <>
          <span
            className="studio-clip-handle left"
            title={t("studio.startTime")}
            onPointerDown={(e) => {
              e.stopPropagation();
              onBeginDrag(e, clip, track, "trim-start");
            }}
          />
          <span
            className="studio-clip-handle right"
            title={t("studio.durationTime")}
            onPointerDown={(e) => {
              e.stopPropagation();
              onBeginDrag(e, clip, track, "trim-end");
            }}
          />
        </>
      )}
      {clip.crossfade > 0 && <span className="studio-clip-cross" aria-hidden />}
    </div>
  );
});

const TrackRow = memo(function TrackRow({
  track,
  index,
  total,
  project,
  laneLength,
  pps,
  viewStart,
  viewEnd,
  thumbViewport,
  thumbScheduler,
  selectedClipId,
  selectedTrackId,
  drag,
  onSelectTrack,
  onSelectClip,
  onClearSelection,
  onSeek,
  onBeginDrag,
  onDropAsset,
  onUpdateTrack,
  onMoveTrack,
  onRemoveTrack,
  onAddClipHere,
}: RowProps) {
  const { t } = useT();
  const laneRef = useRef<HTMLDivElement>(null);
  const visibleClips = useMemo(
    () => virtualClipWindow(track.clips, viewStart, viewEnd, 2),
    [track.clips, viewStart, viewEnd],
  );
  const selectedTrack = selectedTrackId === track.id;
  const isDropTarget = drag?.targetTrackId === track.id && drag.trackId !== track.id;
  return (
    <div
      className={`studio-track-row ${selectedTrack ? "is-track-selected" : ""} ${track.locked ? "is-locked" : ""} ${track.muted ? "is-muted" : ""} ${track.solo ? "is-solo" : ""} ${isDropTarget ? "is-drop-target" : ""}`}
      style={{ top: index * ROW_H, height: ROW_H }}
      data-studio-track-row
      data-track-id={track.id}
      data-track-kind={track.kind}
    >
      <div
        className={`studio-track-head kind-${track.kind}`}
        style={{ width: HEADER_W }}
        onPointerDown={() => onSelectTrack(track.id)}
      >
        <span className="studio-track-grip" style={{ background: TRACK_COLOR[track.kind] }} />
        <span className="studio-track-target">{track.kind === "video" ? "V" : track.kind === "overlay" ? "O" : track.kind === "text" ? "T" : track.kind === "sticker" ? "S" : "A"}{index + 1}</span>
        <span className="studio-track-name" title={track.name}>
          <strong>{track.name}</strong>
          <em>{t(`studio.track${track.kind.charAt(0).toUpperCase()}${track.kind.slice(1)}`)} · {track.clips.length}</em>
        </span>
        <span className="studio-track-actions">
          <button
            className="studio-track-btn"
            title={t("studio.moveUp")}
            aria-label={t("studio.moveUp")}
            disabled={index === 0}
            onClick={() => onMoveTrack(track.id, -1)}
          >
            <Icon name="chevronDown" size={11} style={{ transform: "rotate(180deg)" }} />
          </button>
          <button
            className="studio-track-btn"
            title={t("studio.moveDown")}
            aria-label={t("studio.moveDown")}
            disabled={index === total - 1}
            onClick={() => onMoveTrack(track.id, 1)}
          >
            <Icon name="chevronDown" size={11} />
          </button>
          <button
            className={`studio-track-btn ${track.locked ? "is-on" : ""}`}
            title={track.locked ? t("studio.unlock") : t("studio.lock")}
            aria-label={track.locked ? t("studio.unlock") : t("studio.lock")}
            aria-pressed={track.locked}
            onClick={() => onUpdateTrack(track.id, { locked: !track.locked })}
          >
            <Icon name={track.locked ? "lock" : "unlock"} size={12} />
          </button>
          <button
            className={`studio-track-btn ${track.muted ? "is-warn" : ""}`}
            title={track.muted ? t("studio.unmute") : t("studio.mute")}
            aria-label={track.muted ? t("studio.unmute") : t("studio.mute")}
            aria-pressed={track.muted}
            onClick={() => onUpdateTrack(track.id, { muted: !track.muted })}
          >
            <Icon name={track.muted ? "volumeOff" : "volume"} size={12} />
          </button>
          <button
            className={`studio-track-btn studio-solo-btn ${track.solo ? "is-on" : ""}`}
            title={track.solo ? t("studio.unsolo") : t("studio.solo")}
            aria-label={track.solo ? t("studio.unsolo") : t("studio.solo")}
            aria-pressed={track.solo}
            onClick={() => onUpdateTrack(track.id, { solo: !track.solo })}
          >
            S
          </button>
          <button
            className="studio-track-btn danger"
            title={t("studio.deleteTrack")}
            aria-label={t("studio.deleteTrack")}
            onClick={() => onRemoveTrack(track.id)}
          >
            <Icon name="trash" size={11} />
          </button>
        </span>
      </div>
      <div
        ref={laneRef}
        className="studio-track-lane"
        style={{ width: laneLength * pps }}
        onDragOver={(e) => {
          if (!track.locked && e.dataTransfer.types.includes("application/x-fullmoon-asset")) {
            e.preventDefault();
            e.dataTransfer.dropEffect = "copy";
          }
        }}
        onDrop={(e) => onDropAsset(e, track)}
        onPointerDown={(e) => {
          if (e.target !== e.currentTarget) return;
          const rect = e.currentTarget.getBoundingClientRect();
          const at = clamp((e.clientX - rect.left) / pps, 0, laneLength);
          onSeek(at);
          onSelectTrack(track.id);
          onClearSelection();
        }}
      >
        {visibleClips.length === 0 && (
          <button
            className="studio-lane-empty"
            title={t("studio.emptyTrackHint")}
            aria-label={t("studio.addToTimeline")}
            disabled={track.locked || track.kind === "text" || track.kind === "sticker"}
            onClick={() => onAddClipHere(track)}
          >
            <Icon name="plus" size={12} /> {t("studio.emptyTrackHint")}
          </button>
        )}
        {visibleClips.map((clip) => (
          <ClipCard
            key={clip.id}
            clip={clip}
            track={track}
            project={project}
            pps={pps}
            selected={selectedClipId === clip.id}
            dragging={drag}
            thumbRowIndex={index}
            thumbViewport={thumbViewport}
            thumbScheduler={thumbScheduler}
            onBeginDrag={onBeginDrag}
            onSelect={onSelectClip}
          />
        ))}
      </div>
    </div>
  );
});

export interface StudioTimelineProps {
  project: StudioProject;
  playheadClock: PlayheadClock;
  selectedClipId: string | null;
  selectedTrackId: string | null;
  pps: number;
  onPps: (value: number) => void;
  onSeek: (time: number) => void;
  onSelectClip: (clipId: string, trackId: string) => void;
  onSelectTrack: (trackId: string) => void;
  onClearSelection: () => void;
  onToggleSnap: () => void;
  onToggleCrossfade: () => void;
  onAddTrack: (kind: StudioTrackKind) => void;
  onRemoveTrack: (trackId: string) => void;
  onUpdateTrack: (trackId: string, patch: Partial<Pick<StudioTrack, "locked" | "muted" | "solo">>) => void;
  onMoveTrack: (trackId: string, direction: -1 | 1) => void;
  onMoveClip: (clipId: string, start: number, toTrackId?: string) => void;
  onTrimClip: (clipId: string, edge: "start" | "end", time: number) => void;
  onDropAsset: (assetId: string, trackId: string, time: number) => void;
  onAddClipToTrack: (trackId: string, time: number) => void;
  onRippleDelete: (clipId: string) => void;
  onDeleteClip: (clipId: string) => void;
  onSplit: () => void;
  onAddMarker: () => void;
  onAddCaption: () => void;
  onAddSticker: () => void;
}

export function StudioTimeline(props: StudioTimelineProps) {
  const {
    project,
    playheadClock,
    selectedClipId,
    selectedTrackId,
    pps,
    onPps,
    onSeek,
    onSelectClip,
    onSelectTrack,
    onClearSelection,
    onToggleSnap,
    onToggleCrossfade,
    onAddTrack,
    onRemoveTrack,
    onUpdateTrack,
    onMoveTrack,
    onMoveClip,
    onTrimClip,
    onDropAsset,
    onAddClipToTrack,
    onRippleDelete,
    onDeleteClip,
    onSplit,
    onAddMarker,
    onAddCaption,
    onAddSticker,
  } = props;
  const { t } = useT();
  const scrollRef = useRef<HTMLDivElement>(null);
  const scrollFrame = useRef(0);
  const scrubActiveRef = useRef(false);
  const thumbSchedulerRef = useRef<FrameRequestScheduler | null>(null);
  if (!thumbSchedulerRef.current) {
    thumbSchedulerRef.current = new FrameRequestScheduler({
      concurrency: THUMB_DECODE_CONCURRENCY,
      gapMs: THUMB_DECODE_GAP_MS,
      idleMs: THUMB_IDLE_MS,
    });
  }
  const thumbScheduler = thumbSchedulerRef.current;
  const [viewport, setViewport] = useState({ width: 1000, height: 320, top: 0, left: 0 });
  const thumbViewportRef = useRef<ThumbViewport>({ top: 0, left: 0, width: 1000, height: 320, pps });
  thumbViewportRef.current.width = viewport.width;
  thumbViewportRef.current.height = viewport.height;
  thumbViewportRef.current.pps = pps;
  const [addOpen, setAddOpen] = useState(false);
  const [drag, setDrag] = useState<ClipDragState | null>(null);
  const dragRef = useRef<ClipDragState | null>(null);
  const liveRef = useRef({ project, pps, props });
  liveRef.current = { project, pps, props };
  dragRef.current = drag;

  const laneLength = useMemo(() => timelineLength(project, 12), [project]);
  const laneW = laneLength * pps;
  const viewStart = Math.max(0, (viewport.left - HEADER_W) / pps);
  const viewEnd = Math.max(viewStart, (viewport.left + viewport.width - HEADER_W) / pps);
  const rows = virtualTrackWindow(viewport.top, viewport.height, ROW_H, project.tracks.length, 2);
  const totalClips = useMemo(
    () => project.tracks.reduce((n, track) => n + track.clips.length, 0),
    [project.tracks],
  );

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const measure = () => {
      thumbViewportRef.current.top = el.scrollTop;
      thumbViewportRef.current.left = el.scrollLeft;
      thumbViewportRef.current.width = el.clientWidth;
      thumbViewportRef.current.height = el.clientHeight;
      setViewport((old) => ({ ...old, width: el.clientWidth, height: el.clientHeight }));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => () => thumbScheduler.clear(), [thumbScheduler]);
  useEffect(() => {
    thumbScheduler.wake();
  }, [pps, thumbScheduler, viewport.height, viewport.width]);

  const onScroll = useCallback(() => {
    // Extend the quiet window on every scroll event (vertical or horizontal)
    // before the rAF commit, so rows mounted by this gesture queue frames
    // instead of starting a decode burst.
    const el = scrollRef.current;
    if (el) {
      thumbViewportRef.current.top = el.scrollTop;
      thumbViewportRef.current.left = el.scrollLeft;
    }
    thumbScheduler.hold("scroll", THUMB_IDLE_MS);
    if (!el || scrollFrame.current) return;
    scrollFrame.current = window.requestAnimationFrame(() => {
      scrollFrame.current = 0;
      const top = el.scrollTop;
      const left = el.scrollLeft;
      setViewport((old) => {
        if (old.top === top && old.left === left) return old;
        // Vertical wheel deltas below one row, and the clamped ends of the
        // scroll, do not change the mounted slice. Keep the last committed
        // `top` (which `rows` is derived from) instead of re-rendering the
        // whole timeline and every mounted row for an identical window.
        if (left === old.left && Number.isFinite(old.height) && old.height > 0) {
          const total = liveRef.current.project.tracks.length;
          const before = virtualTrackWindow(old.top, old.height, ROW_H, total, 2);
          const after = virtualTrackWindow(top, old.height, ROW_H, total, 2);
          if (before.start === after.start && before.end === after.end) return old;
        }
        return { ...old, top, left };
      });
      setAddOpen(false);
    });
  }, [thumbScheduler]);

  const beginScrub = useCallback(() => {
    if (scrubActiveRef.current) return;
    scrubActiveRef.current = true;
    thumbScheduler.hold("scrub");
  }, [thumbScheduler]);

  const endScrub = useCallback(() => {
    if (!scrubActiveRef.current) return;
    scrubActiveRef.current = false;
    thumbScheduler.release("scrub");
  }, [thumbScheduler]);

  const seekFromClientX = useCallback((clientX: number) => {
    const el = scrollRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const contentX = clientX - rect.left + el.scrollLeft - HEADER_W;
    const time = clamp(contentX / liveRef.current.pps, 0, laneLength);
    liveRef.current.props.onSeek(time);
  }, [laneLength]);

  const snapAt = useCallback((candidate: number, excludeClipId?: string) => {
    const { project: p, pps: currentPps } = liveRef.current;
    const threshold = 9 / currentPps;
    return snapTime(p, candidate, threshold, liveRef.current.props.playheadClock.get(), excludeClipId);
  }, []);

  const compatible = useCallback((clip: StudioClip, track: StudioTrack): boolean => {
    if (track.locked) return false;
    if (clip.kind === "audio") return track.kind === "audio";
    if (clip.kind === "text") return track.kind === "text";
    if (clip.kind === "sticker") return track.kind === "sticker";
    return track.kind === "video" || track.kind === "overlay";
  }, []);

  const beginDrag = useCallback(
    (event: ReactPointerEvent, clip: StudioClip, track: StudioTrack, mode: DragMode) => {
      event.stopPropagation();
      event.preventDefault();
      liveRef.current.props.onSelectClip(clip.id, track.id);
      if (track.locked) return;
      const initial: ClipDragState = {
        clipId: clip.id,
        trackId: track.id,
        mode,
        originStart: clip.start,
        originDuration: clip.duration,
        maxDuration:
          clip.kind === "media" || clip.kind === "audio"
            ? maxMediaClipDuration(clip)
            : clip.duration + 3600,
        desiredStart: clip.start,
        desiredDuration: clip.duration,
        targetTrackId: track.id,
        guide: null,
      };
      setDrag(initial);
      dragRef.current = initial;
      const startX = event.clientX;
      const startY = event.clientY;

      const onMove = (ev: PointerEvent) => {
        const current = dragRef.current;
        if (!current) return;
        const { pps: currentPps, project: p } = liveRef.current;
        const delta = (ev.clientX - startX) / currentPps;
        let next: ClipDragState = { ...current, guide: null };
        if (current.mode === "move") {
          const originEnd = current.originStart + current.originDuration;
          const candidate = Math.max(0, current.originStart + delta);
          const startSnap = snapAt(candidate, current.clipId);
          const endSnap = snapAt(candidate + current.originDuration, current.clipId);
          let start = candidate;
          let guide: number | null = null;
          if (startSnap.snapped || endSnap.snapped) {
            const startDist = startSnap.snapped ? Math.abs(startSnap.time - candidate) : Number.POSITIVE_INFINITY;
            const endDist = endSnap.snapped ? Math.abs(endSnap.time - (candidate + current.originDuration)) : Number.POSITIVE_INFINITY;
            if (startDist <= endDist) {
              start = Math.max(0, startSnap.time);
              guide = startSnap.guide;
            } else {
              start = Math.max(0, endSnap.time - current.originDuration);
              guide = endSnap.guide;
            }
          }
          next.desiredStart = start;
          next.guide = guide;
          // Vertical drag changes tracks only when the clip kind fits the target.
          const under = document.elementFromPoint(ev.clientX, ev.clientY)?.closest<HTMLElement>("[data-track-id]");
          const targetId = under?.dataset.trackId;
          if (targetId && targetId !== current.trackId) {
            const targetTrack = p.tracks.find((tr) => tr.id === targetId);
            const sourceClip = p.tracks.flatMap((tr) => tr.clips).find((c) => c.id === current.clipId);
            if (targetTrack && sourceClip && compatible(sourceClip, targetTrack)) next.targetTrackId = targetId;
          } else if (Math.abs(ev.clientY - startY) < 12) {
            next.targetTrackId = current.trackId;
          }
        } else if (current.mode === "trim-start") {
          const originEnd = current.originStart + current.originDuration;
          let candidate = clamp(current.originStart + delta, 0, originEnd - MIN_CLIP_SEC);
          const snapped = snapAt(candidate, current.clipId);
          if (snapped.snapped) candidate = clamp(snapped.time, 0, originEnd - MIN_CLIP_SEC);
          next.desiredStart = candidate;
          next.desiredDuration = originEnd - candidate;
          next.guide = snapped.snapped ? snapped.guide : null;
        } else {
          let candidateEnd = Math.max(
            current.originStart + MIN_CLIP_SEC,
            current.originStart + Math.min(current.originDuration + delta, current.maxDuration),
          );
          const snapped = snapAt(candidateEnd, current.clipId);
          if (snapped.snapped) {
            candidateEnd = clamp(
              snapped.time,
              current.originStart + MIN_CLIP_SEC,
              current.originStart + current.maxDuration,
            );
          }
          next.desiredDuration = candidateEnd - current.originStart;
          next.guide = snapped.snapped ? snapped.guide : null;
        }
        setDrag(next);
        dragRef.current = next;
      };
      const finishDrag = (commit: boolean) => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        window.removeEventListener("pointercancel", onCancel);
        const final = dragRef.current;
        setDrag(null);
        dragRef.current = null;
        if (!commit || !final) return;
        const callbacks = liveRef.current.props;
        if (final.mode === "move") {
          callbacks.onMoveClip(
            final.clipId,
            final.desiredStart,
            final.targetTrackId !== final.trackId ? final.targetTrackId : undefined,
          );
        } else if (final.mode === "trim-start") {
          callbacks.onTrimClip(final.clipId, "start", final.desiredStart);
        } else {
          callbacks.onTrimClip(final.clipId, "end", final.desiredStart + final.desiredDuration);
        }
      };
      const onUp = () => finishDrag(true);
      const onCancel = () => finishDrag(false);
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", onCancel);
    },
    [compatible, snapAt],
  );

  const handleDropAsset = useCallback(
    (event: React.DragEvent, track: StudioTrack) => {
      const assetId = event.dataTransfer.getData("application/x-fullmoon-asset");
      if (!assetId || track.locked) return;
      event.preventDefault();
      const rect = event.currentTarget.getBoundingClientRect();
      const raw = clamp((event.clientX - rect.left) / liveRef.current.pps, 0, laneLength);
      const snapped = snapAt(raw);
      liveRef.current.props.onDropAsset(assetId, track.id, snapped.time);
    },
    [laneLength, snapAt],
  );

  const handleAddClipHere = useCallback((track: StudioTrack) => {
    const { project: p } = liveRef.current;
    const head = liveRef.current.props.playheadClock.get();
    const asset = p.assets.find((a) => {
      if (!a || a.missing) return false;
      if (track.kind === "audio") return a.kind === "audio";
      return a.kind === "video" || a.kind === "image";
    });
    if (asset) liveRef.current.props.onDropAsset(asset.id, track.id, head);
    else liveRef.current.props.onAddClipToTrack(track.id, head);
  }, []);

  const selectedExists = selectedClipId !== null;
  const trackCount = project.tracks.length;
  const selectedClip = useMemo(() => {
    if (!selectedClipId) return null;
    for (const track of project.tracks) {
      const clip = track.clips.find((c) => c.id === selectedClipId);
      if (clip) return { clip, track };
    }
    return null;
  }, [project.tracks, selectedClipId]);

  const tickStep = pps >= 85 ? 1 : pps >= 42 ? 2 : pps >= 22 ? 5 : 10;
  const ticks = useMemo(
    () => virtualRulerTicks(viewStart, viewEnd, tickStep, laneLength, 2),
    [viewStart, viewEnd, tickStep, laneLength],
  );
  const guideViewX = drag?.guide != null ? drag.guide * pps - viewport.left : null;

  return (
    <section className="studio-panel studio-timeline-panel" aria-label={t("studio.timeline")}>
      <div className="studio-timeline-bar">
        <div className="studio-timeline-title">
          <Icon name="clips" size={15} />
          <strong>{t("studio.timeline")}</strong>
          <span data-studio-virtualized-count style={{ position: "absolute", width: 1, height: 1, overflow: "hidden", clipPath: "inset(50%)", whiteSpace: "nowrap" }}>
            {t("studio.virtualizedFmt", { shown: rows.rendered, total: trackCount, clips: totalClips })}
          </span>
          <span className="studio-timeline-help">{t("studio.timelineHelp")}</span>
        </div>
        <div className="studio-timeline-tools" role="toolbar">
          <button className="studio-tool-btn" title={t("studio.splitAtPlayhead")} onClick={onSplit} data-studio-split>
            <Icon name="scissors" size={14} /> <span>{t("studio.split")}</span>
          </button>
          <button className="studio-tool-btn" title={t("studio.rippleDelete")} disabled={!selectedExists || !selectedClip || selectedClip.track.locked} onClick={() => selectedClipId && onRippleDelete(selectedClipId)} data-studio-ripple>
            <Icon name="trash" size={14} /> <span>{t("studio.rippleDelete")}</span>
          </button>
          <button className="studio-tool-btn" title={t("studio.deleteClip")} disabled={!selectedExists || !selectedClip || selectedClip.track.locked} onClick={() => selectedClipId && onDeleteClip(selectedClipId)}>
            <Icon name="minus" size={14} /> <span>{t("studio.deleteClip")}</span>
          </button>
          <button className="studio-tool-btn" title={t("studio.addMarker")} onClick={onAddMarker}>
            <span className="studio-marker-dot" /> <span>{t("studio.marker")}</span>
          </button>
          <span className="studio-tool-sep" />
          <button className="studio-tool-btn" title={t("studio.addCaptionAtPlayhead")} onClick={onAddCaption}>
            <Icon name="text" size={14} /> <span>{t("studio.addCaptionAtPlayhead")}</span>
          </button>
          <button className="studio-tool-btn" title={t("studio.addStickerAtPlayhead")} onClick={onAddSticker}>
            <Icon name="star" size={14} /> <span>{t("studio.addStickerAtPlayhead")}</span>
          </button>
          <div className="studio-add-menu-wrap">
            <button className="studio-tool-btn is-primary-soft" aria-expanded={addOpen} onClick={() => setAddOpen((v) => !v)} data-studio-add-track>
              <Icon name="plus" size={14} /> <span>{t("studio.addTrack")}</span>
            </button>
            {addOpen && (
              <div className="studio-add-menu" role="menu">
                {(["video", "overlay", "text", "sticker", "audio"] as StudioTrackKind[]).map((kind) => (
                  <button
                    key={kind}
                    role="menuitem"
                    onClick={() => {
                      onAddTrack(kind);
                      setAddOpen(false);
                    }}
                  >
                    <Icon name={TRACK_ICON[kind]} size={14} />
                    <span>{t(`studio.add${kind.charAt(0).toUpperCase()}${kind.slice(1)}`)}</span>
                  </button>
                ))}
              </div>
            )}
          </div>
          <span className="studio-tool-sep" />
          <button className={`studio-tool-btn ${project.snap ? "is-on" : ""}`} aria-pressed={project.snap} title={project.snap ? t("studio.snapOn") : t("studio.snapOff")} onClick={onToggleSnap} data-studio-snap>
            <Icon name="magnet" size={14} /> <span>{t("studio.snap")}</span>
          </button>
          <button className={`studio-tool-btn ${project.autoCrossfade ? "is-on" : ""}`} aria-pressed={project.autoCrossfade} title={project.autoCrossfade ? t("studio.crossfadeOn") : t("studio.crossfadeOff")} onClick={onToggleCrossfade} data-studio-crossfade>
            <Icon name="layers" size={14} /> <span>{t("studio.crossfade")}</span>
          </button>
          <label className="studio-zoom-control" title={t("studio.zoom")}>
            <Icon name="search" size={13} />
            <input
              type="range"
              min={18}
              max={140}
              step={2}
              value={pps}
              aria-label={t("studio.zoom")}
              onChange={(e) => onPps(Number(e.target.value))}
            />
          </label>
        </div>
      </div>

      <div className="studio-ruler-row">
        <div className="studio-ruler-corner" style={{ width: HEADER_W }}>
          <span className="num">{t("studio.time")}</span>
          <RulerTimecode clock={playheadClock} />
        </div>
        <div
          className="studio-ruler"
          onPointerDown={(e) => {
            if (e.button !== 0) return;
            beginScrub();
            e.currentTarget.setPointerCapture(e.pointerId);
            seekFromClientX(e.clientX);
          }}
          onPointerMove={(e) => {
            if (e.buttons === 1) seekFromClientX(e.clientX);
          }}
          onPointerUp={(e) => {
            endScrub();
            if (e.currentTarget.hasPointerCapture(e.pointerId)) {
              e.currentTarget.releasePointerCapture(e.pointerId);
            }
          }}
          onPointerCancel={endScrub}
          onLostPointerCapture={endScrub}
        >
          <div className="studio-ruler-ticks" style={{ width: laneW, transform: `translateX(${-viewport.left}px)` }}>
            {ticks.map((tick) => (
              <span
                key={tick.at}
                className={`studio-ruler-tick ${tick.major ? "major" : ""}`}
                style={{ left: tick.at * pps }}
              >
                {tick.major && <em className="num">{formatStudioTime(tick.at)}</em>}
              </span>
            ))}
            {project.markers.map((marker) => (
              <button
                key={marker.id}
                className="studio-marker-flag"
                style={{ left: marker.time * pps }}
                title={`${marker.label} · ${formatStudioTime(marker.time, "hundredths")}`}
                aria-label={`${t("studio.marker")} ${marker.label} ${formatStudioTime(marker.time, "hundredths")}`}
                onClick={(e) => {
                  e.stopPropagation();
                  onSeek(marker.time);
                }}
              >
                <span>{marker.label.slice(0, 12)}</span>
              </button>
            ))}
          </div>
          <RulerPlayhead clock={playheadClock} pps={pps} left={viewport.left} />
          {guideViewX != null && <span className="studio-ruler-guide" style={{ left: guideViewX }} aria-hidden />}
        </div>
      </div>

      <div className="studio-tracks-wrap">
        <div ref={scrollRef} className="studio-timeline-scroll" onScroll={onScroll} data-studio-timeline-scroll>
          <div
            className="studio-tracks-content"
            style={{ width: HEADER_W + laneW, height: Math.max(ROW_H, project.tracks.length * ROW_H) }}
          >
            {project.tracks.length === 0 ? (
              <div className="studio-timeline-empty">
                <Icon name="layers" size={24} />
                <strong>{t("studio.noSelectionTitle")}</strong>
                <span>{t("studio.dropHint")}</span>
                <button className="studio-tool-btn is-primary-soft" onClick={() => onAddTrack("video")}>
                  <Icon name="plus" size={14} /> {t("studio.addVideo")}
                </button>
              </div>
            ) : (
              project.tracks.slice(rows.start, rows.end).map((track, offset) => {
                const index = rows.start + offset;
                return (
                  <TrackRow
                    key={track.id}
                    track={track}
                    index={index}
                    total={trackCount}
                    project={project}
                    laneLength={laneLength}
                    pps={pps}
                    viewStart={viewStart}
                    viewEnd={viewEnd}
                    thumbViewport={thumbViewportRef}
                    thumbScheduler={thumbScheduler}
                    selectedClipId={selectedClipId}
                    selectedTrackId={selectedTrackId}
                    drag={drag}
                    onSelectTrack={onSelectTrack}
                    onSelectClip={onSelectClip}
                    onClearSelection={onClearSelection}
                    onSeek={onSeek}
                    onBeginDrag={beginDrag}
                    onDropAsset={handleDropAsset}
                    onUpdateTrack={onUpdateTrack}
                    onMoveTrack={onMoveTrack}
                    onRemoveTrack={onRemoveTrack}
                    onAddClipHere={handleAddClipHere}
                  />
                );
              })
            )}
          </div>
        </div>
        {project.tracks.length > 0 && (
          <TimelinePlayheadLine clock={playheadClock} pps={pps} viewport={viewport} headerWidth={HEADER_W} />
        )}
        {guideViewX != null && guideViewX >= 0 && guideViewX <= viewport.width - HEADER_W && (
          <span className="studio-snap-line" style={{ left: HEADER_W + guideViewX, height: viewport.height }} aria-hidden>
            <em>{t("studio.snapGuide")}</em>
          </span>
        )}
        {drag && drag.targetTrackId !== drag.trackId && (
          <span className="studio-track-drop-hint">
            {project.tracks.find((tr) => tr.id === drag.targetTrackId)?.name}
          </span>
        )}
      </div>

      <div className="studio-timeline-foot">
        <span className="studio-chip">
          <Icon name="layers" size={12} /> {t("studio.tracksFmt", { n: trackCount })}
        </span>
        <span className="studio-chip">
          <Icon name="film" size={12} /> {t("studio.clipCount", { n: totalClips })}
        </span>
        {selectedClip ? (
          <span className="studio-chip studio-chip-accent studio-timeline-selection">
            {t("studio.selected")}: {selectedClip.clip.name} · {formatStudioTime(selectedClip.clip.start, "hundredths")} · {selectedClip.clip.duration.toFixed(2)}s
          </span>
        ) : (
          <span className="studio-timeline-selection muted">{t("studio.noSelection")}</span>
        )}
        <span className="studio-shortcuts-inline">
          <kbd>S</kbd> {t("studio.split")} <kbd>J</kbd><kbd>K</kbd><kbd>L</kbd> <kbd>Del</kbd> {t("studio.rippleDelete")}
        </span>
      </div>
    </section>
  );
}

/* ── playhead subscribers ─────────────────────────────────────────────
 * These three leaves are the only timeline parts that re-render while the
 * transport runs. Everything else (64 track rows, clips, markers, toolbar)
 * stays untouched, which keeps 50+ track playback at display refresh rate. */
function RulerTimecode({ clock }: { clock: PlayheadClock }) {
  const playhead = usePlayhead(clock);
  return (
    <span className="studio-ruler-time num">
      {formatStudioTime(playhead, "hundredths")}
    </span>
  );
}

function RulerPlayhead({ clock, pps, left }: { clock: PlayheadClock; pps: number; left: number }) {
  const playhead = usePlayhead(clock);
  const x = playhead * pps - left;
  // Nudge the 11px scrubber cap inward at 0:00 so it never hides behind the corner splitter.
  const capNudge = Math.max(0, 5 - x);
  return (
    <span
      className="studio-ruler-playhead"
      style={{ transform: `translateX(${x}px)`, "--cap-nudge": `${capNudge}px` } as CSSProperties}
      aria-hidden
    />
  );
}

function TimelinePlayheadLine({
  clock,
  pps,
  viewport,
  headerWidth,
}: {
  clock: PlayheadClock;
  pps: number;
  viewport: { width: number; height: number; top: number; left: number };
  headerWidth: number;
}) {
  const playhead = usePlayhead(clock);
  const x = playhead * pps - viewport.left;
  const onScreen = x >= 0 && x <= viewport.width - headerWidth;
  return (
    <span
      className={`studio-playhead-line ${onScreen ? "" : "is-offscreen"}`}
      style={{ left: headerWidth, transform: `translateX(${x}px)`, height: viewport.height }}
      aria-hidden
    >
      <i />
    </span>
  );
}
