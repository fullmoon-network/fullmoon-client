import { memo, useEffect, useMemo, useRef, type CSSProperties, type ReactNode } from "react";
import { usePlayhead, type PlayheadClock } from "../studio/playhead.ts";
import { Icon } from "../components/Icon";
import { useT } from "../i18n";
import {
  COLOR_PRESETS,
  audioGainAt,
  transformAt,
  transitionAlpha,
  visiblePreviewClipsAt,
  visualClipsAt,
} from "../studio/model.ts";
import type { StudioAsset, StudioClip, StudioProject } from "../studio/types.ts";

const BLEND: Record<StudioClip["blend"], string> = {
  normal: "normal",
  screen: "screen",
  multiply: "multiply",
  overlay: "overlay",
  lighten: "lighten",
};

function hexToHue(hex: string): number {
  const value = Number.parseInt(hex.replace("#", "").slice(0, 6), 16);
  if (!Number.isFinite(value)) return 205;
  const r = ((value >> 16) & 255) / 255;
  const g = ((value >> 8) & 255) / 255;
  const b = (value & 255) / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  if (max === min) return 205;
  let h = max === r ? (g - b) / (max - min) : max === g ? 2 + (b - r) / (max - min) : 4 + (r - g) / (max - min);
  h *= 60;
  return h < 0 ? h + 360 : h;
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
}

function sameTransform(a: ReturnType<typeof transformAt>, b: ReturnType<typeof transformAt>): boolean {
  return a.posX === b.posX && a.posY === b.posY && a.scale === b.scale && a.rotation === b.rotation && a.opacity === b.opacity;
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
}: PreviewMediaProps) {
  const video = useRef<HTMLVideoElement>(null);
  const bgVideo = useRef<HTMLVideoElement>(null);
  const tr = transformAt(clip, localTime, siblings);
  const base = baseDuration(clip);
  const frozen = clip.freeze > 0 && localTime >= base;
  const sourceAt = Math.min(
    Math.max(0, clip.sourceSpan - 0.04),
    Math.max(0, Math.min(localTime, base) * clip.speed),
  );
  const target = clip.sourceStart + sourceAt;

  const mediaRate = Math.min(4, Math.max(0.25, clip.speed * playbackRate));
  const shouldPlay = playing && !frozen && playbackRate >= 0;
  const syncVideo = (el: HTMLVideoElement) => {
    // Forward playback tolerates small drift to stay decode-friendly; paused
    // scrubbing and frame stepping must land on the requested frame at once.
    const tolerance = shouldPlay ? 0.18 : 0.002;
    if (Math.abs(el.currentTime - target) > tolerance) {
      try {
        el.currentTime = target;
      } catch {
        /* metadata still loading */
      }
    }
    if (shouldPlay) {
      el.playbackRate = mediaRate;
      void el.play().catch(() => {});
    } else {
      el.pause();
    }
  };

  /* Only the active clip range is decoded. The <video> elements mount/unmount
   * with the playhead, never one per timeline clip. The background copy mounts
   * separately on 9:16, so it needs the same seek, rate and transport sync. */
  useEffect(() => {
    if (video.current) syncVideo(video.current);
    if (bgVideo.current) syncVideo(bgVideo.current);
  }, [clip.backgroundBlur, clip.kind, mediaRate, shouldPlay, shorts, target, url]);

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
        {clip.text.content}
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
    content = <img className="studio-layer-media" src={url} alt="" draggable={false} style={{ objectFit: clip.fit }} />;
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
        style={{ objectFit: clip.fit }}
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
      {shorts && clip.backgroundBlur && (clip.kind === "media" || clip.kind === "image") && (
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
            />
          )}
          {!url && <div className="studio-layer-bg-fallback" style={{ "--clip-hue": `${hue}` } as CSSProperties} />}
        </div>
      )}
      <div
        className={`studio-preview-layer ${clip.kind === "media" || clip.kind === "image" ? "is-media" : "is-graphic"} ${clip.chromaKey.enabled ? "has-key" : ""}`}
        style={transform}
        data-clip-id={clip.id}
      >
        {content}
        {clip.chromaKey.enabled && clip.kind !== "text" && clip.kind !== "sticker" && (
          <span className="studio-key-badge" aria-hidden>KEY</span>
        )}
      </div>
    </>
  );
}, previewMediaEqual);

export interface StudioPreviewProps {
  project: StudioProject;
  assets: Record<string, StudioAsset>;
  assetUrls: Record<string, string>;
  playheadClock: PlayheadClock;
  playing: boolean;
  shuttleRate: number;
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

function AudioMeter({ project, clock }: { project: StudioProject; clock: PlayheadClock }) {
  const { t } = useT();
  const playhead = usePlayhead(clock);
  const gain = audioGainAt(project, playhead);
  return (
    /* audio meter is intentionally read-only and never drives playback through WebAudio */
    <div className="studio-audio-strip" aria-hidden>
      <span>{t("studio.audioTab")}</span>
      <div className="studio-meter"><span style={{ width: `${Math.min(100, gain * 52)}%` }} /></div>
      <span className="num">{Math.round(gain * 100)}%</span>
    </div>
  );
}

function PreviewStage({
  project,
  assets,
  assetUrls,
  clock,
  playing,
  playbackRate,
  previewScale,
  shorts,
  onTogglePlay,
}: {
  project: StudioProject;
  assets: Record<string, StudioAsset>;
  assetUrls: Record<string, string>;
  clock: PlayheadClock;
  playing: boolean;
  playbackRate: number;
  previewScale: 1 | 0.5 | 0.25;
  shorts: boolean;
  onTogglePlay: () => void;
}) {
  const { t } = useT();
  const playhead = usePlayhead(clock);
  const active = useMemo(
    () => visiblePreviewClipsAt(project, playhead, assets, assetUrls),
    [project, playhead, assets, assetUrls],
  );
  const stageStyle = {
    "--stage-aspect": shorts ? "9 / 16" : "16 / 9",
    "--stage-ratio": shorts ? "0.5625" : "1.7777778",
  } as CSSProperties;
  return (
    <div className={`studio-stage-scroll ${shorts ? "is-shorts" : ""}`}>
      <div
        className={`studio-stage scale-${previewScale === 1 ? "full" : previewScale === 0.5 ? "half" : "quarter"}`}
        style={stageStyle}
        data-studio-stage
        onClick={(event) => {
          if (event.target === event.currentTarget) onTogglePlay();
        }}
      >
        <div className="studio-stage-safe" aria-hidden />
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
            />
          ))
        )}
        <div className="studio-stage-corner studio-stage-corner-tl" aria-hidden>{project.name}</div>
        <div className="studio-stage-corner studio-stage-corner-br num" aria-hidden>{playhead.toFixed(2)}s</div>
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
  } = props;
  const { t } = useT();
  const total = useMemo(() => {
    let end = 0;
    for (const track of project.tracks) for (const clip of track.clips) end = Math.max(end, clip.start + clip.duration);
    return Math.max(1, end);
  }, [project]);
  const shorts = project.aspect === "9:16";
  const shuttleLabel = shuttleRate === 0 ? "K" : shuttleRate > 0 ? `${shuttleRate}× ▶` : `${Math.abs(shuttleRate)}× ◀`;

  return (
    <section className="studio-panel studio-preview-panel" aria-label={t("studio.preview")}>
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
          <span className="studio-chip studio-chip-accent">{t("studio.previewScale", { scale: previewScale === 1 ? "1×" : previewScale === 0.5 ? "1/2" : "1/4" })}</span>
        </div>
      </div>

      <PreviewStage
        project={project}
        assets={assets}
        assetUrls={assetUrls}
        clock={playheadClock}
        playing={playing}
        playbackRate={shuttleRate || 1}
        previewScale={previewScale}
        shorts={shorts}
        onTogglePlay={onTogglePlay}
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
          <button className={`studio-tool-btn ${project.snap ? "is-on" : ""}`} title={project.snap ? t("studio.snapOn") : t("studio.snapOff")} aria-pressed={project.snap} onClick={onToggleSnap} data-studio-snap>
            <Icon name="magnet" size={15} /> <span>{t("studio.snap")}</span>
          </button>
          <button className={`studio-tool-btn ${project.autoCrossfade ? "is-on" : ""}`} title={project.autoCrossfade ? t("studio.crossfadeOn") : t("studio.crossfadeOff")} aria-pressed={project.autoCrossfade} onClick={onToggleCrossfade} data-studio-crossfade>
            <Icon name="layers" size={15} /> <span>{t("studio.crossfade")}</span>
          </button>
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
      <AudioMeter project={project} clock={playheadClock} />
    </section>
  );
}

export function formatPreciseTime(sec: number): string {
  const safe = Math.max(0, Number.isFinite(sec) ? sec : 0);
  const minutes = Math.floor(safe / 60);
  const seconds = Math.floor(safe % 60);
  const hundredths = Math.floor((safe % 1) * 100);
  return `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}.${String(hundredths).padStart(2, "0")}`;
}
