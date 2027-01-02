import { memo, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { usePlayhead, type PlayheadClock } from "../studio/playhead.ts";
import {
  isPreviewTimelineJump,
  previewAudioSyncDecision,
  previewVideoSyncDecision,
  type PreviewTargetSample,
} from "../studio/previewSync.ts";
import { CHROMA_SQUARE_TABLE, chromaKeyMatrix, chromaKeyRamp, type ChromaKeyRamp } from "../studio/chroma.ts";
import { webAudioRouteKeepsMediaClock } from "../studio/mediaProbe.ts";
import { Icon } from "../components/Icon";
import { core } from "../core/client";
import { useT } from "../i18n";
import { StudioTransformGizmo } from "./StudioTransformGizmo";
import { studioPeakCache } from "../studio/cache.ts";
import {
  COLOR_PRESETS,
  applySilentAssetAudio,
  audioGainAt,
  audioMeterLevel,
  audioMixAt,
  audioProbeHasStream,
  formatStudioTime,
  peakFromBuckets,
  previewAudioSignature,
  previewMediaRate,
  projectDuration,
  previewSeekTime,
  previewSourceTarget,
  projectHasAudio,
  STUDIO_LIMITER_OVERSAMPLE,
  stereoDownmixTaps,
  studioLimiterCurve,
  transformAt,
  transitionAlpha,
  visiblePreviewClipsAt,
  visualClipsAt,
  wrapCaptionText,
} from "../studio/model.ts";
import type { StudioAsset, StudioClip, StudioProject } from "../studio/types.ts";

const BLEND: Record<StudioClip["blend"], string> = {
  normal: "normal",
  screen: "screen",
  multiply: "multiply",
  overlay: "overlay",
  lighten: "lighten",
};

function hexToRgb01(hex: string): [number, number, number] {
  const value = Number.parseInt(hex.replace("#", "").slice(0, 6), 16);
  if (!Number.isFinite(value)) return [0, 1, 0];
  return [((value >> 16) & 255) / 255, ((value >> 8) & 255) / 255, (value & 255) / 255];
}

function hexToHue(hex: string): number {
  const [r, g, b] = hexToRgb01(hex);
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  if (max === min) return 205;
  let h = max === r ? (g - b) / (max - min) : max === g ? 2 + (b - r) / (max - min) : 4 + (r - g) / (max - min);
  h *= 60;
  return h < 0 ? h + 360 : h;
}

function chromaFilterId(clip: StudioClip): string {
  return `studio-chroma-${clip.id.replace(/[^a-zA-Z0-9_-]/g, "-")}`;
}

/* Preview implementation of FFmpeg's chromakey filter: limited-range chroma
 * delta, Euclidean distance, neighbourhood mean, then the same similarity/blend
 * alpha ramp the Rust render graph passes to chromakey. feConvolveMatrix drops
 * a 640x360 video to ~8 fps in Chromium, so the 3x3 box mean is approximated
 * with the accelerated 1px Gaussian blur instead. */
function ChromaKeyFilter({ id, matrix, ramp }: { id: string; matrix: string; ramp: ChromaKeyRamp }) {
  return (
    <svg width="0" height="0" aria-hidden focusable="false" style={{ position: "absolute", pointerEvents: "none" }}>
      <defs>
        <filter id={id} colorInterpolationFilters="sRGB" x="-10%" y="-10%" width="120%" height="120%">
          <feColorMatrix in="SourceGraphic" type="matrix" values={matrix} result="encoded" />
          <feComponentTransfer in="encoded" result="squared">
            <feFuncR type="table" tableValues={CHROMA_SQUARE_TABLE} />
            <feFuncG type="table" tableValues={CHROMA_SQUARE_TABLE} />
            <feFuncB type="linear" slope="0" intercept="0" />
          </feComponentTransfer>
          <feColorMatrix in="squared" type="matrix" values="1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 1" result="distanceSq" />
          <feComponentTransfer in="distanceSq" result="distance">
            <feFuncR type="gamma" amplitude="1" exponent="0.5" offset="0" />
          </feComponentTransfer>
          <feGaussianBlur in="distance" stdDeviation="1" result="average" />
          <feComponentTransfer in="average" result="keyAlpha">
            <feFuncR type="linear" slope={ramp.slope} intercept={ramp.intercept} />
          </feComponentTransfer>
          <feColorMatrix in="keyAlpha" type="matrix" values="0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0" result="mask" />
          <feComposite in="SourceGraphic" in2="mask" operator="in" />
        </filter>
      </defs>
    </svg>
  );
}

function baseDuration(clip: StudioClip): number {
  return clip.kind === "media" || clip.kind === "audio"
    ? Math.max(0, clip.sourceSpan / Math.max(0.01, clip.speed))
    : Math.max(0, clip.duration - clip.freeze);
}

function previewFilter(clip: StudioClip): string {
  const preset = COLOR_PRESETS.find((p) => p.id === clip.colorPreset) ?? COLOR_PRESETS[0];
  return preset.filter === "none" ? "" : preset.filter;
}

interface PreviewMediaProps {
  clip: StudioClip;
  localTime: number;
  siblings: StudioClip[];
  asset?: StudioAsset;
  url?: string;
  playing: boolean;
  playbackRate: number;
  muted: boolean;
  shorts: boolean;
  onSelectClip?: (clipId: string) => void;
}

function sameTransform(a: ReturnType<typeof transformAt>, b: ReturnType<typeof transformAt>): boolean {
  return a.posX === b.posX && a.posY === b.posY && a.scale === b.scale && a.rotation === b.rotation && a.opacity === b.opacity;
}

/* Embedded video audio intentionally lives in a separate <audio> element so it
 * keeps playing when an opaque layer culls the video from the preview. During
 * forward playback the muted <video> therefore follows that element's media
 * clock instead of the timeline target, which keeps lip sync independent of
 * the shuttle rate and of decode lag. The pure seek/rate decisions live in
 * previewSync.ts so timeline jumps, in-flight seeks and cooldowns are tested
 * without a browser. */
function pairedPreviewAudioElement(clipId: string): HTMLAudioElement | null {
  if (typeof document === "undefined") return null;
  const escaped =
    typeof CSS !== "undefined" && typeof CSS.escape === "function"
      ? CSS.escape(clipId)
      : clipId.replace(/["\\]/g, "\\$&");
  const el = document.querySelector<HTMLAudioElement>(`audio[data-studio-audio="${escaped}"]`);
  return el && !el.paused && !el.ended && el.readyState >= 1 && Number.isFinite(el.currentTime) ? el : null;
}

/* Static layers keep their DOM untouched while the transport runs: only the
 * leaf subscribers (ruler, playhead line, timecode) repaint at 60 Hz. Clips
 * whose keyframes/crossfades actually move, or live video/frozen frames, still
 * re-render on every tick. */
function previewMediaEqual(prev: PreviewMediaProps, next: PreviewMediaProps): boolean {
  if (
    prev.clip !== next.clip ||
    prev.siblings !== next.siblings ||
    prev.asset !== next.asset ||
    prev.url !== next.url ||
    prev.playing !== next.playing ||
    prev.playbackRate !== next.playbackRate ||
    prev.muted !== next.muted ||
    prev.shorts !== next.shorts
  ) {
    return false;
  }
  if (next.clip.freeze > 0) return false;
  if (next.url && next.clip.kind === "media") return false;
  const clip = next.clip;
  const overlapPrev = clip.crossfade <= 0
    && next.siblings.some(
      (other) =>
        other.id !== clip.id &&
        other.crossfade > 0 &&
        other.start < clip.start &&
        other.start + other.duration > clip.start,
    );
  if (
    clip.keyframes.length === 0 &&
    clip.crossfade <= 0 &&
    clip.transition === "none" &&
    clip.fadeIn <= 0 &&
    clip.fadeOut <= 0 &&
    !overlapPrev
  ) {
    return true;
  }
  return sameTransform(
    transformAt(prev.clip, prev.localTime, prev.siblings),
    transformAt(next.clip, next.localTime, next.siblings),
  );
}

const PreviewMedia = memo(function PreviewMedia({
  clip,
  localTime,
  siblings,
  asset,
  url,
  playing,
  playbackRate,
  muted,
  shorts,
  onSelectClip,
}: PreviewMediaProps) {
  const video = useRef<HTMLVideoElement>(null);
  const bgVideo = useRef<HTMLVideoElement>(null);
  const lastVideoSeekAt = useRef(new WeakMap<HTMLVideoElement, number>());
  const lastVideoTarget = useRef(new WeakMap<HTMLVideoElement, PreviewTargetSample>());
  const tr = transformAt(clip, localTime, siblings);
  const base = baseDuration(clip);
  const frozen = clip.freeze > 0 && localTime >= base;
  const target = previewSourceTarget(clip, localTime, asset);

  const mediaRate = previewMediaRate(clip.speed, playbackRate);
  const reverse = playing && playbackRate < 0;
  const signedMediaRate = reverse ? -mediaRate : mediaRate;
  const shouldPlay = playing && !frozen && playbackRate >= 0;
  const syncVideo = (el: HTMLVideoElement) => {
    // Forward playback tolerates small decode drift; with embedded audio the
    // paired preview <audio> element is the lip-sync clock. A seeking audio
    // element is not yet a valid clock, and a ruler click must override any
    // in-flight seek immediately instead of waiting for the 350 ms cooldown.
    const pairedAudio = shouldPlay ? pairedPreviewAudioElement(clip.id) : null;
    const audioTime =
      pairedAudio && !pairedAudio.seeking && pairedAudio.readyState >= 2 && Number.isFinite(pairedAudio.currentTime)
        ? pairedAudio.currentTime
        : null;
    const now = performance.now();
    const timelineJump = isPreviewTimelineJump(lastVideoTarget.current.get(el) ?? null, target, now, signedMediaRate);
    lastVideoTarget.current.set(el, { target, at: now });
    const lastSeekAt = lastVideoSeekAt.current.get(el);
    const decision = previewVideoSyncDecision({
      target,
      audioTime,
      audioSeeking: pairedAudio?.seeking ?? false,
      currentTime: el.currentTime,
      seeking: el.seeking,
      mediaRate,
      shouldPlay,
      reverse,
      timelineJump,
      msSinceLastSeek: lastSeekAt === undefined ? Number.POSITIVE_INFINITY : now - lastSeekAt,
    });
    if (decision.seek) {
      try {
        // Aim just inside the frame: Chromium truncates currentTime to whole
        // microseconds and shows the last frame at/before it, so an exact
        // frame timestamp would present the previous frame.
        el.currentTime = previewSeekTime(decision.syncTarget);
        lastVideoSeekAt.current.set(el, now);
      } catch {
        /* metadata still loading */
      }
    }
    el.playbackRate = decision.playbackRate;
    if (shouldPlay) {
      void el.play().catch(() => {});
    } else {
      el.pause();
    }
  };

  /* Only the active clip range is decoded. The <video> elements mount/unmount
   * with the playhead, never one per timeline clip. The background copy mounts
   * separately whenever `backgroundBlur` is set (any canvas aspect, matching
   * Rust `build_media_layer()`), so it needs the same seek, rate and transport
   * sync as the foreground element. */
  useEffect(() => {
    if (video.current) syncVideo(video.current);
    if (bgVideo.current) syncVideo(bgVideo.current);
  }, [clip.backgroundBlur, clip.kind, mediaRate, reverse, shouldPlay, shorts, target, url]);

  const transform = {
    left: `${50 + tr.posX * 43}%`,
    top: `${50 + tr.posY * 43}%`,
    opacity: tr.opacity,
    transform: `translate(-50%, -50%) scale(${tr.scale}) rotate(${tr.rotation}deg)`,
    mixBlendMode: BLEND[clip.blend],
    filter: previewFilter(clip) || undefined,
  } as CSSProperties & { mixBlendMode: string };
  const hue = hexToHue(clip.id);
  const label = asset?.name ?? clip.name;
  const bgOpacity = 0.82 * transitionAlpha(clip, siblings, localTime);
  const chromaActive = clip.chromaKey.enabled && (clip.kind === "media" || clip.kind === "image");
  const chromaFilter = chromaActive ? chromaFilterId(clip) : null;
  const chromaMatrix = chromaActive ? chromaKeyMatrix(clip.chromaKey.color) : "";
  const chromaRamp = chromaActive ? chromaKeyRamp(clip.chromaKey.similarity, clip.chromaKey.blend) : null;
  const mediaStyle: CSSProperties = {
    objectFit: clip.fit,
    filter: chromaFilter ? `url(#${chromaFilter})` : undefined,
  };
  const captionText = useMemo(
    () => (clip.kind === "text" && clip.text ? wrapCaptionText(clip.text.content, clip.text.fontSize) : ""),
    [clip.kind, clip.text?.content, clip.text?.fontSize],
  );

  let content: ReactNode;
  if (clip.kind === "text" && clip.text) {
    content = (
      <div
        className="studio-graphic studio-caption"
        data-graphic="text"
        style={{
          "--graphic-scale": `${clip.text.fontSize / 1920}`,
          color: clip.text.color,
          background: clip.text.background,
          fontWeight: clip.text.bold ? 700 : 400,
          textAlign: clip.text.align,
        } as CSSProperties}
      >
        {captionText}
      </div>
    );
  } else if (clip.kind === "sticker" && clip.sticker) {
    content = (
      <div
        className="studio-graphic studio-sticker"
        data-graphic="sticker"
        style={{
          "--graphic-scale": `${clip.sticker.size / 1920}`,
          color: clip.sticker.color,
          background: clip.sticker.background,
        } as CSSProperties}
      >
        {clip.sticker.glyph}
      </div>
    );
  } else if (url && clip.kind === "image") {
    content = <img className="studio-layer-media" src={url} alt="" draggable={false} style={mediaStyle} />;
  } else if (url && clip.kind === "media") {
    content = (
      <video
        ref={video}
        className="studio-layer-media"
        src={url}
        muted
        playsInline
        preload="metadata"
        onLoadedMetadata={(event) => syncVideo(event.currentTarget)}
        onSeeked={(event) => syncVideo(event.currentTarget)}
        style={mediaStyle}
      />
    );
  } else {
    content = (
      <div
        className="studio-layer-fallback"
        style={{ "--clip-hue": `${hue}`, "--clip-aspect": `${asset?.width || 16} / ${asset?.height || 9}` } as CSSProperties}
        data-kind={asset?.kind ?? clip.kind}
      >
        <span className="studio-layer-fallback-mark">
          <Icon name={asset?.kind === "image" ? "image" : "film"} size={26} />
        </span>
        <span className="studio-layer-fallback-name">{label}</span>
        <span className="studio-layer-fallback-time num">{Math.max(0, base).toFixed(1)}s</span>
      </div>
    );
  }

  return (
    <>
      {chromaFilter && chromaMatrix && chromaRamp && <ChromaKeyFilter id={chromaFilter} matrix={chromaMatrix} ramp={chromaRamp} />}
      {clip.backgroundBlur && (clip.kind === "media" || clip.kind === "image") && (
        <div className="studio-layer-bg" aria-hidden style={{ opacity: bgOpacity }}>
          {url && clip.kind === "image" && <img src={url} alt="" />}
          {url && clip.kind === "media" && (
            <video
              ref={bgVideo}
              src={url}
              muted
              playsInline
              preload="metadata"
              onLoadedMetadata={(event) => syncVideo(event.currentTarget)}
              onSeeked={(event) => syncVideo(event.currentTarget)}
            />
          )}
          {!url && <div className="studio-layer-bg-fallback" style={{ "--clip-hue": `${hue}` } as CSSProperties} />}
        </div>
      )}
      <div
        className={`studio-preview-layer ${clip.kind === "media" || clip.kind === "image" ? "is-media" : "is-graphic"} ${clip.chromaKey.enabled ? "has-key" : ""}`}
        style={transform}
        data-clip-id={clip.id}
        onPointerDown={(e) => {
          e.stopPropagation();
          onSelectClip?.(clip.id);
        }}
        onClick={(e) => e.stopPropagation()}
      >
        {content}
        {clip.chromaKey.enabled && clip.kind !== "text" && clip.kind !== "sticker" && (
          <span className="studio-key-badge" aria-hidden>KEY</span>
        )}
      </div>
    </>
  );
}, previewMediaEqual);

/* HTMLAudioElement.volume is capped at 1, but clip gain can exceed it (volume
 * 200%, normalize, stacked clips). Route each preview element through a shared
 * WebAudio GainNode and keep the element itself at unity so preview matches
 * the Rust render mix; browsers without WebAudio fall back to element volume. */
type PreviewAudioGraph = {
  ctx: AudioContext;
  source: MediaElementAudioSourceNode;
  gain: GainNode;
  /** splitter input of the explicit multichannel downmix, when one is built */
  downmixInput: AudioNode | null;
};

let previewAudioCtx: AudioContext | null = null;
const previewAudioSources = new WeakMap<HTMLAudioElement, MediaElementAudioSourceNode>();

function previewAudioContext(): AudioContext | null {
  if (typeof window === "undefined") return null;
  const Ctor =
    window.AudioContext ??
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!Ctor) return null;
  if (!previewAudioCtx || previewAudioCtx.state === "closed") previewAudioCtx = new Ctor();
  return previewAudioCtx;
}

/* All clip GainNodes sum into this shared master input, then pass through one
 * WaveShaper carrying the exact same soft-knee curve as Rust's FFmpeg `aeval`
 * limiter. The shaper runs 4x oversampled, matching FFmpeg's 192k aeval stage,
 * so inter-sample peaks from high-frequency or dense material are limited too.
 * WaveShaper clamps inputs outside [-1, 1] to the curve endpoints, so even
 * large stacked gains land on the shared ceiling like the exported mix.
 * A final GainNode applies the measured AAC delivery trim after the limiter,
 * mirroring the exporter's `aresample=48000,volume={trim}` stage. */
let previewMixMaster: {
  ctx: AudioContext;
  input: GainNode;
  limiter: WaveShaperNode | null;
  trim: GainNode;
} | null = null;
let previewTrimValue = 1;
const previewPeakCache = new Map<string, number>();
/* Legacy projects saved before StudioAsset.channels existed omit the count.
 * studio_peaks reports it from the same probe/cache that produced the peak so
 * the preview still builds the explicit FFmpeg stereo downmix. */
const previewChannelsCache = new Map<string, number>();
/* Assets whose `studio_peaks` probe returned no audio stream (empty buckets,
 * zero channels). Kept module-wide so a remounted preview that hits
 * previewPeakCache(0) does not forget the silence verdict and duck again. */
const previewSilenceCache = new Set<string>();
const previewTrimCache = new Map<string, number>();
let previewTrimInFlight = false;

function previewMixInput(ctx: AudioContext): AudioNode {
  if (previewMixMaster && previewMixMaster.ctx === ctx && previewMixMaster.ctx.state !== "closed") {
    return previewMixMaster.input;
  }
  const input = ctx.createGain();
  input.gain.value = 1;
  const trim = ctx.createGain();
  trim.gain.value = previewTrimValue;
  if (typeof ctx.createWaveShaper !== "function") {
    input.connect(trim);
    trim.connect(ctx.destination);
    previewMixMaster = { ctx, input, limiter: null, trim };
    return input;
  }
  const limiter = ctx.createWaveShaper();
  limiter.curve = studioLimiterCurve();
  limiter.oversample = STUDIO_LIMITER_OVERSAMPLE;
  input.connect(limiter);
  limiter.connect(trim);
  trim.connect(ctx.destination);
  previewMixMaster = { ctx, input, limiter, trim };
  return input;
}

/** Apply the measured AAC delivery trim after the shared limiter. */
function setPreviewMixTrim(trim: number): number {
  const next = Number.isFinite(trim) ? Math.min(1, Math.max(0.25, trim)) : 1;
  previewTrimValue = next;
  const master = previewMixMaster;
  if (master && master.ctx.state !== "closed") master.trim.gain.value = next;
  return next;
}

function PreviewAudio({
  clip,
  localTime,
  gain,
  trim,
  channels,
  url,
  playing,
  playbackRate,
  asset,
}: {
  clip: StudioClip;
  localTime: number;
  gain: number;
  trim: number;
  /** channels of the asset's first audio stream (0 = unknown/stereo) */
  channels: number;
  url: string;
  playing: boolean;
  playbackRate: number;
  /** asset metadata for the shared frame-grid in-point / EOF preview target */
  asset?: Pick<StudioAsset, "kind" | "durationSec" | "fps">;
}) {
  const audio = useRef<HTMLAudioElement>(null);
  const graph = useRef<PreviewAudioGraph | null>(null);
  const lastAudioTarget = useRef<PreviewTargetSample | null>(null);
  const gainRef = useRef(gain);
  gainRef.current = gain;
  const base = baseDuration(clip);
  const frozen = clip.freeze > 0 && localTime >= base;
  // Share previewSourceTarget() with the <video> layer so embedded clip audio
  // also plays through the final 40 ms instead of freezing early while the
  // FFmpeg export continues to `source_span`.
  const target = previewSourceTarget(clip, localTime, asset);
  const mediaRate = previewMediaRate(clip.speed, playbackRate);
  const reverse = playing && playbackRate < 0;
  const signedMediaRate = reverse ? -mediaRate : mediaRate;
  const shouldPlay = playing && !frozen && playbackRate >= 0;
  /* Native (WebKitGTK) fallback has no WebAudio master limiter/trim chain;
   * fold the delivery trim into the element volume so both routes stay close. */
  const volume = Math.min(1, Math.max(0, gain * trim));
  const syncAudio = (el: HTMLAudioElement) => {
    const now = performance.now();
    const timelineJump = isPreviewTimelineJump(lastAudioTarget.current, target, now, signedMediaRate);
    lastAudioTarget.current = { target, at: now };
    const decision = previewAudioSyncDecision({
      target,
      currentTime: el.currentTime,
      mediaRate,
      shouldPlay,
      reverse,
      seeking: el.seeking,
      timelineJump,
    });
    if (decision.seek) {
      try {
        el.currentTime = target;
      } catch {
        /* metadata still loading */
      }
    }
    const active = graph.current?.gain;
    if (active) {
      active.gain.value = Math.max(0, gain);
      el.volume = 1;
      if (shouldPlay) void graph.current?.ctx.resume().catch(() => {});
    } else {
      el.volume = volume;
    }
    el.playbackRate = decision.playbackRate;
    if (shouldPlay) {
      void el.play().catch(() => {});
    } else {
      el.pause();
    }
  };

  /* One source node per element survives React StrictMode remounts; the gain
   * node is rebuilt so cleanup can disconnect it without touching the source. */
  useEffect(() => {
    const el = audio.current;
    if (!el) return;
    /* WebKitGTK freezes HTMLMediaElement.currentTime once the element is
     * routed through MediaElementAudioSourceNode, so preview audio there has
     * to stay on the native element volume path and keep a live media clock. */
    if (!webAudioRouteKeepsMediaClock()) return;
    const ctx = previewAudioContext();
    if (!ctx) return;
    try {
      let source = previewAudioSources.get(el);
      if (!source) {
        source = ctx.createMediaElementSource(el);
        previewAudioSources.set(el, source);
      }
      const node = ctx.createGain();
      node.gain.value = Math.max(0, gainRef.current);
      /* Quad/5.1/7.1 sources are downmixed with FFmpeg's stereo matrix before
       * the clip gain and the shared limiter. WebAudio's own downmix differs
       * for quad/7.1 and only runs at the destination, i.e. after the limiter,
       * so surround sums could leave the 0.89 ceiling the exporter enforces. */
      const taps = stereoDownmixTaps(channels);
      let downmixInput: AudioNode | null = null;
      if (taps) {
        const splitter = ctx.createChannelSplitter(channels);
        const merger = ctx.createChannelMerger(2);
        for (const [channel, left, right] of taps) {
          if (left > 0 && left === right) {
            const tap = ctx.createGain();
            tap.gain.value = left;
            splitter.connect(tap, channel);
            tap.connect(merger, 0, 0);
            tap.connect(merger, 0, 1);
            continue;
          }
          if (left > 0) {
            const tap = ctx.createGain();
            tap.gain.value = left;
            splitter.connect(tap, channel);
            tap.connect(merger, 0, 0);
          }
          if (right > 0) {
            const tap = ctx.createGain();
            tap.gain.value = right;
            splitter.connect(tap, channel);
            tap.connect(merger, 0, 1);
          }
        }
        source.connect(splitter);
        merger.connect(node);
        downmixInput = splitter;
      } else {
        source.connect(node);
      }
      node.connect(previewMixInput(ctx));
      graph.current = { ctx, source, gain: node, downmixInput };
    } catch {
      /* fall back to HTMLAudioElement.volume */
      graph.current = null;
    }
    return () => {
      const g = graph.current;
      graph.current = null;
      if (!g) return;
      try {
        g.source.disconnect();
        g.downmixInput?.disconnect();
        g.gain.disconnect();
      } catch {
        /* graph already disconnected */
      }
    };
    /* Rebuild when a legacy asset's channel count arrives from studio_peaks;
     * the element source node itself is reused from previewAudioSources. */
  }, [channels]);

  /* Audio has no drawable layer, but it follows the same source-time seek,
   * forward rate and reverse-seek rules as video. Chromium rejects negative
   * playbackRate values, so reverse shuttle pauses and tracks the clock. */
  useEffect(() => {
    if (audio.current) syncAudio(audio.current);
  }, [gain, mediaRate, reverse, shouldPlay, target, trim, url, volume]);

  return (
    <audio
      ref={audio}
      src={url}
      preload="auto"
      data-studio-audio={clip.id}
      data-audio-gain={gain.toFixed(3)}
      data-audio-trim={trim.toFixed(6)}
      data-audio-downmix={stereoDownmixTaps(channels) ? channels : 0}
      onLoadedMetadata={(event) => syncAudio(event.currentTarget)}
      onSeeked={(event) => syncAudio(event.currentTarget)}
      style={{ display: "none" }}
    />
  );
}

export interface StudioPreviewProps {
  project: StudioProject;
  assets: Record<string, StudioAsset>;
  assetUrls: Record<string, string>;
  playheadClock: PlayheadClock;
  playing: boolean;
  shuttleRate: number;
  /** selected delivery preset reserves the 128k capped AAC track */
  capped?: boolean;
  previewScale: 1 | 0.5 | 0.25;
  proxyLabel: string;
  onSeek: (time: number) => void;
  onTogglePlay: () => void;
  onStop: () => void;
  onShuttle: (direction: -1 | 0 | 1) => void;
  onStep: (delta: number) => void;
  onSplit: () => void;
  onToggleSnap: () => void;
  onToggleCrossfade: () => void;
  onAddCaption: () => void;
  onAddSticker: () => void;
  selectedClipId?: string | null;
  onSelectClip?: (clipId: string) => void;
  onUpdateClip?: (clipId: string, patch: Partial<StudioClip>) => void;
}

/* ── leaf subscribers: only these re-render while the transport runs ───────── */

function ActiveClipsBadge({ project, clock }: { project: StudioProject; clock: PlayheadClock }) {
  const { t } = useT();
  const playhead = usePlayhead(clock);
  const count = useMemo(() => visualClipsAt(project, playhead).length, [project, playhead]);
  return (
    <span className="studio-chip" title={t("studio.livePreview")}>
      <Icon name="zap" size={12} /> {t("studio.activeClips", { n: count })}
    </span>
  );
}

function TransportTimecode({
  clock,
  total,
  playing,
  shuttleRate,
  shuttleLabel,
}: {
  clock: PlayheadClock;
  total: number;
  playing: boolean;
  shuttleRate: number;
  shuttleLabel: string;
}) {
  const playhead = usePlayhead(clock);
  return (
    <div className="studio-timecode num" aria-live="off">
      <strong>{formatPreciseTime(playhead)}</strong>
      <span>/ {formatPreciseTime(total)}</span>
      <span className={`studio-shuttle-pill ${shuttleRate !== 0 || playing ? "is-live" : ""}`}>{playing || shuttleRate !== 0 ? shuttleLabel : "READY"}</span>
    </div>
  );
}

function AudioMeter({
  project,
  assets,
  assetPeaks,
  clock,
  playing,
}: {
  project: StudioProject;
  assets: Record<string, StudioAsset>;
  assetPeaks: Record<string, number>;
  clock: PlayheadClock;
  playing: boolean;
}) {
  const { t } = useT();
  const playhead = usePlayhead(clock);
  const meter = audioMeterLevel(playing ? audioGainAt(project, playhead, assets, assetPeaks) : 0, playing);
  const dbText = meter.db === null ? "-inf" : `${meter.db.toFixed(1)} dB`;
  const displayText = `${meter.percent}% / ${dbText}`;
  return (
    /* the meter only reads the mix; PreviewAudio applies gain through WebAudio */
    <div
      className="studio-audio-strip"
      aria-hidden
      data-audio-meter={meter.percent}
      data-audio-meter-db={dbText}
      title={`${meter.percent}% · ${dbText}`}
    >
      <span>{t("studio.audioTab")}</span>
      <div className="studio-meter-stereo" aria-hidden>
        <div className="studio-meter"><span style={{ width: `${Math.min(92, Math.max(4, meter.gain * 46))}%` }} /></div>
        <div className="studio-meter"><span style={{ width: `${Math.min(92, Math.max(4, meter.gain * 43))}%` }} /></div>
      </div>
      <span className="num">{displayText}</span>
    </div>
  );
}

function PreviewStage({
  project,
  assets,
  assetUrls,
  assetPeaks,
  assetChannels,
  clock,
  playing,
  playbackRate,
  trim,
  previewScale,
  shorts,
  onTogglePlay,
  selectedClipId,
  onSelectClip,
  onUpdateClip,
}: {
  project: StudioProject;
  assets: Record<string, StudioAsset>;
  assetUrls: Record<string, string>;
  assetPeaks: Record<string, number>;
  assetChannels: Record<string, number>;
  clock: PlayheadClock;
  playing: boolean;
  playbackRate: number;
  trim: number;
  previewScale: 1 | 0.5 | 0.25;
  shorts: boolean;
  onTogglePlay: () => void;
  selectedClipId?: string | null;
  onSelectClip?: (clipId: string) => void;
  onUpdateClip?: (clipId: string, patch: Partial<StudioClip>) => void;
}) {
  const stageRef = useRef<HTMLDivElement | null>(null);
  const { t } = useT();
  const playhead = usePlayhead(clock);
  const active = useMemo(
    () => visiblePreviewClipsAt(project, playhead, assets, assetUrls),
    [project, playhead, assets, assetUrls],
  );
  const audio = useMemo(
    () => audioMixAt(project, playhead, assets, assetPeaks),
    [project, playhead, assets, assetPeaks],
  );
  const stageStyle = {
    "--stage-aspect": shorts ? "9 / 16" : "16 / 9",
    "--stage-ratio": shorts ? "0.5625" : "1.7777778",
  } as CSSProperties;
  return (
    <div className={`studio-stage-scroll ${shorts ? "is-shorts" : ""}`}>
      <div
        ref={stageRef}
        className={`studio-stage scale-${previewScale === 1 ? "full" : previewScale === 0.5 ? "half" : "quarter"}`}
        style={stageStyle}
        data-studio-stage
        onClick={(event) => {
          if (event.target === event.currentTarget) onTogglePlay();
        }}
      >
        <div className="studio-stage-safe" aria-hidden />
        {audio.map(({ clip, localTime, gain }) => {
          const asset = clip.assetId ? assets[clip.assetId] : undefined;
          const url = clip.assetId ? assetUrls[clip.assetId] : undefined;
          if (!url || asset?.hasAudio === false || clip.volume <= 0) return null;
          return (
            <PreviewAudio
              key={clip.id}
              clip={clip}
              localTime={localTime}
              gain={gain}
              trim={trim}
              asset={asset}
              channels={asset?.channels || assetChannels[clip.assetId ?? ""] || 0}
              url={url}
              playing={playing}
              playbackRate={playbackRate}
            />
          );
        })}
        {active.length === 0 ? (
          <div className="studio-stage-empty">
            <span className="studio-stage-empty-icon"><Icon name="film" size={28} /></span>
            <strong>{t("studio.previewPlaceholder")}</strong>
            <span>{t("studio.dropHint")}</span>
          </div>
        ) : (
          active.map(({ clip, localTime, siblings }) => (
            <PreviewMedia
              key={clip.id}
              clip={clip}
              localTime={localTime}
              siblings={siblings}
              asset={clip.assetId ? assets[clip.assetId] : undefined}
              url={clip.assetId ? assetUrls[clip.assetId] : undefined}
              playing={playing}
              playbackRate={playbackRate}
              muted
              shorts={shorts}
              onSelectClip={onSelectClip}
            />
          ))
        )}
        {selectedClipId && onUpdateClip && (() => {
          const hit = active.find((item) => item.clip.id === selectedClipId);
          if (!hit) return null;
          return (
            <StudioTransformGizmo
              stageRef={stageRef}
              project={project}
              clip={hit.clip}
              localTime={hit.localTime}
              onUpdateClip={onUpdateClip}
            />
          );
        })()}
        <div className="studio-stage-corner studio-stage-corner-tl" aria-hidden>{project.name}</div>
        <div className="studio-stage-corner studio-stage-corner-br num" aria-hidden>{formatStudioTime(playhead, "hundredths")}</div>
      </div>
    </div>
  );
}

/* ── preview panel: renders once per state change, not per playhead tick ───── */

export function StudioPreview(props: StudioPreviewProps) {
  const {
    project,
    assets,
    assetUrls,
    playheadClock,
    playing,
    shuttleRate,
    capped = false,
    previewScale,
    proxyLabel,
    onTogglePlay,
    onStop,
    onShuttle,
    onStep,
    onSplit,
    onToggleSnap,
    onToggleCrossfade,
    onAddCaption,
    onAddSticker,
    selectedClipId,
    onSelectClip,
    onUpdateClip,
  } = props;
  const { t } = useT();
  const [assetPeaks, setAssetPeaks] = useState<Record<string, number>>({});
  const [assetChannels, setAssetChannels] = useState<Record<string, number>>({});
  const [silentAssets, setSilentAssets] = useState<Record<string, boolean>>({});
  const [previewTrim, setPreviewTrim] = useState(1);
  const audioSignature = useMemo(() => previewAudioSignature(project, capped), [project, capped]);
  /* Clip-library assets arrive with `hasAudio: true` because the saved-clip
   * index stores no stream metadata. `studio_peaks` re-probes the file and
   * reports `buckets: [], channels: 0` when there is no audio stream; overlay
   * that result so the preview mix, meter and `<audio>` mount match the
   * exporter (which never ducks for a silent recording). */
  const effectiveAssets = useMemo(
    () => applySilentAssetAudio(assets, silentAssets),
    [assets, silentAssets],
  );
  const hasAudio = useMemo(() => projectHasAudio(project, effectiveAssets), [project, effectiveAssets]);
  useEffect(() => {
    let live = true;
    const audioAssets = project.assets.filter((asset) => asset.hasAudio);
    if (!audioAssets.length) {
      setAssetPeaks({});
      return;
    }
    const load = async () => {
      const next: Record<string, number> = {};
      const nextChannels: Record<string, number> = {};
      const nextSilent: Record<string, boolean> = {};
      let changed = false;
      let channelsChanged = false;
      let silentChanged = false;
      for (const asset of audioAssets) {
        if ((asset.channels ?? 0) === 0 && previewChannelsCache.has(asset.id)) {
          nextChannels[asset.id] = previewChannelsCache.get(asset.id) ?? 0;
          channelsChanged = true;
        }
        if (previewSilenceCache.has(asset.id)) {
          nextSilent[asset.id] = true;
          silentChanged = true;
        }
        let peak = previewPeakCache.get(asset.id);
        if (peak === undefined) {
          try {
            const result = await core.studio_peaks(asset);
            peak = result.peak ?? peakFromBuckets(result.buckets);
            if (Number.isFinite(peak)) {
              previewPeakCache.set(asset.id, peak);
              if (result.buckets.length) studioPeakCache.set(asset.id, result.buckets);
            }
            if (result.channels && result.channels > 0) {
              previewChannelsCache.set(asset.id, result.channels);
              if ((asset.channels ?? 0) === 0) {
                nextChannels[asset.id] = result.channels;
                channelsChanged = true;
              }
            }
            if (audioProbeHasStream(result) === false) {
              previewSilenceCache.add(asset.id);
              nextSilent[asset.id] = true;
              silentChanged = true;
            }
          } catch {
            /* no peak cache yet: normalize stays at unity until it loads */
          }
        }
        if (peak !== undefined && Number.isFinite(peak)) {
          next[asset.id] = peak;
          changed = true;
        }
      }
      if (live && changed) setAssetPeaks((prev) => ({ ...prev, ...next }));
      if (live && channelsChanged) setAssetChannels((prev) => ({ ...prev, ...nextChannels }));
      if (live && silentChanged) setSilentAssets((prev) => ({ ...prev, ...nextSilent }));
    };
    void load();
    return () => {
      live = false;
    };
  }, [project.assets]);
  /* Preview applies the AAC master's post-limiter trim. The native probe runs
   * the same audio-only FFmpeg round trip as export, debounced and cached by
   * audio-mix signature so visual edits never re-encode and rapid slider drags
   * cannot stack probes. */
  useEffect(() => {
    if (!hasAudio) {
      setPreviewTrim(1);
      return;
    }
    const cached = previewTrimCache.get(audioSignature);
    if (cached !== undefined) {
      setPreviewTrim(cached);
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void (async () => {
        while (previewTrimInFlight) {
          await new Promise((resolve) => window.setTimeout(resolve, 150));
          if (cancelled) return;
        }
        if (cancelled) return;
        previewTrimInFlight = true;
        try {
          const result = await core.studio_preview_trim({ project, capped });
          const trim = Number.isFinite(result.audioTrim)
            ? Math.min(1, Math.max(0.25, result.audioTrim))
            : 1;
          if (previewTrimCache.size >= 32) previewTrimCache.clear();
          previewTrimCache.set(audioSignature, trim);
          if (!cancelled) setPreviewTrim(trim);
        } catch {
          if (previewTrimCache.size >= 32) previewTrimCache.clear();
          previewTrimCache.set(audioSignature, 1);
          if (!cancelled) setPreviewTrim(1);
        } finally {
          previewTrimInFlight = false;
        }
      })();
    }, 600);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [audioSignature, capped, hasAudio, project]);
  useEffect(() => {
    setPreviewMixTrim(previewTrim);
  }, [previewTrim]);
  useEffect(() => () => {
    setPreviewMixTrim(1);
  }, []);
  const total = useMemo(() => Math.max(1, projectDuration(project)), [project]);
  const shorts = project.aspect === "9:16";
  const shuttleLabel = shuttleRate === 0 ? "K" : shuttleRate > 0 ? `${shuttleRate}× ▶` : `${Math.abs(shuttleRate)}× ◀`;

  return (
    <section
      className="studio-panel studio-preview-panel"
      aria-label={t("studio.preview")}
      data-preview-trim={previewTrim.toFixed(6)}
      data-preview-capped={capped ? "1" : "0"}
    >
      <div className="studio-panel-head studio-preview-head">
        <div className="studio-panel-title">
          <Icon name="play" size={15} />
          <strong>{t("studio.preview")}</strong>
          <span className="studio-pill">{shorts ? "9:16" : "16:9"}</span>
        </div>
        <div className="studio-preview-badges">
          <ActiveClipsBadge project={project} clock={playheadClock} />
          <span className="studio-chip" title={t("studio.proxyCached")}>
            <Icon name="cpu" size={12} /> {proxyLabel}
          </span>
          <span className="studio-chip" title={t("studio.aacTrimHint")}>
            <Icon name="sliders" size={12} /> {t("studio.aacTrim", { trim: previewTrim.toFixed(3) })}
          </span>
          <span className="studio-chip studio-chip-accent">{t("studio.previewScale", { scale: previewScale === 1 ? "1×" : previewScale === 0.5 ? "1/2" : "1/4" })}</span>
        </div>
      </div>

      <PreviewStage
        project={project}
        assets={effectiveAssets}
        assetUrls={assetUrls}
        assetPeaks={assetPeaks}
        assetChannels={assetChannels}
        clock={playheadClock}
        playing={playing}
        playbackRate={shuttleRate || 1}
        trim={previewTrim}
        previewScale={previewScale}
        shorts={shorts}
        onTogglePlay={onTogglePlay}
        selectedClipId={selectedClipId}
        onSelectClip={onSelectClip}
        onUpdateClip={onUpdateClip}
      />

      <div className="studio-transport" role="toolbar" aria-label={t("studio.preview")}>
        <div className="studio-transport-group">
          <button className="studio-icon-btn" title={t("studio.shuttleBack")} aria-label={t("studio.shuttleBack")} onClick={() => onShuttle(-1)} data-studio-shuttle="back">
            <span className="studio-jkl">J</span>
          </button>
          <button className={`studio-icon-btn ${shuttleRate === 0 && !playing ? "is-active" : ""}`} title={t("studio.shuttlePause")} aria-label={t("studio.shuttlePause")} onClick={() => onShuttle(0)} data-studio-shuttle="stop">
            <span className="studio-jkl">K</span>
          </button>
          <button className="studio-icon-btn" title={t("studio.shuttleForward")} aria-label={t("studio.shuttleForward")} onClick={() => onShuttle(1)} data-studio-shuttle="forward">
            <span className="studio-jkl">L</span>
          </button>
        </div>
        <div className="studio-transport-group">
          <button className="studio-icon-btn" title={t("studio.prevFrame")} aria-label={t("studio.prevFrame")} onClick={() => onStep(-1 / project.fps)}>
            <Icon name="chevronLeft" size={16} />
          </button>
          <button className="studio-play-btn" title={playing ? t("studio.pause") : t("studio.play")} aria-label={playing ? t("studio.pause") : t("studio.play")} onClick={onTogglePlay} data-studio-play>
            <Icon name={playing ? "pause" : "play"} size={18} />
          </button>
          <button className="studio-icon-btn" title={t("studio.stop")} aria-label={t("studio.stop")} onClick={onStop}>
            <span className="studio-stop-square" />
          </button>
          <button className="studio-icon-btn" title={t("studio.nextFrame")} aria-label={t("studio.nextFrame")} onClick={() => onStep(1 / project.fps)}>
            <Icon name="chevronRight" size={16} />
          </button>
        </div>
        <TransportTimecode clock={playheadClock} total={total} playing={playing} shuttleRate={shuttleRate} shuttleLabel={shuttleLabel} />
        <div className="studio-transport-group studio-transport-end">
          <button className="studio-tool-btn" title={t("studio.split")} onClick={onSplit}>
            <Icon name="scissors" size={15} /> <span>S</span>
          </button>
          <button className="studio-icon-btn" title={t("studio.addCaptionAtPlayhead")} aria-label={t("studio.addCaptionAtPlayhead")} onClick={onAddCaption}>
            <Icon name="text" size={15} />
          </button>
          <button className="studio-icon-btn" title={t("studio.addStickerAtPlayhead")} aria-label={t("studio.addStickerAtPlayhead")} onClick={onAddSticker}>
            <Icon name="star" size={15} />
          </button>
        </div>
      </div>
      <AudioMeter project={project} assets={effectiveAssets} assetPeaks={assetPeaks} clock={playheadClock} playing={playing} />
    </section>
  );
}

export function formatPreciseTime(sec: number): string {
  return formatStudioTime(sec, "hundredths");
}
