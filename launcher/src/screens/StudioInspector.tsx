import { useEffect, useMemo, useState, type ReactNode } from "react";
import { usePlayhead, type PlayheadClock } from "../studio/playhead.ts";
import { Icon } from "../components/Icon";
import { Button, Toggle } from "../components/ui";
import { useT } from "../i18n";
import {
  CAPTION_PRESETS,
  COLOR_PRESETS,
  MAX_FREEZE,
  MAX_KEYFRAMES_PER_CLIP,
  MIN_CLIP_SEC,
  SPEED_PRESETS,
  STICKER_COLORS,
  STICKER_PRESETS,
  clamp,
  formatStudioTime,
  maxMediaClipDuration,
  projectDuration,
  trackMoveOptions,
  transformAt,
} from "../studio/model.ts";
import type {
  StudioBlend,
  StudioClip,
  StudioColorPreset,
  StudioEffect,
  StudioKeyframe,
  StudioProject,
  StudioTrack,
  StudioTransition,
} from "../studio/types.ts";

type InspectorTab = "transform" | "effects" | "audio" | "graphic";

function RangeRow({
  label,
  value,
  min,
  max,
  step = 0.01,
  format,
  onChange,
  disabled,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  format?: (v: number) => string;
  onChange: (value: number) => void;
  disabled?: boolean;
}) {
  const span = Math.max(1e-6, max - min);
  const pct = Math.max(0, Math.min(100, ((value - min) / span) * 100));
  const bipolar = min < 0 && max > 0;
  const zeroPct = bipolar ? Math.max(0, Math.min(100, ((0 - min) / span) * 100)) : 0;
  const fillStart = bipolar ? Math.min(pct, zeroPct) : 0;
  const fillEnd = bipolar ? Math.max(pct, zeroPct) : pct;
  return (
    <label className="studio-range-row">
      <span className="studio-range-head">
        <span>{label}</span>
        <strong className="num">{format ? format(value) : value.toFixed(2)}</strong>
      </span>
      <input
        style={{
          ["--pct" as string]: `${pct.toFixed(1)}%`,
          ["--fill-start" as string]: `${fillStart.toFixed(1)}%`,
          ["--fill-end" as string]: `${fillEnd.toFixed(1)}%`,
        }}
        data-bipolar={bipolar ? "true" : undefined}
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        disabled={disabled}
        onChange={(e) => onChange(Number(e.target.value))}
      />
    </label>
  );
}

function ToggleRow({
  label,
  hint,
  checked,
  onChange,
  disabled,
}: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <div className={`studio-toggle-row ${disabled ? "is-disabled" : ""}`}>
      <span>
        <strong>{label}</strong>
        {hint && <em>{hint}</em>}
      </span>
      <Toggle checked={checked} onChange={onChange} disabled={disabled} label={label} />
    </div>
  );
}

function baseHex(color: string): string {
  const clean = color.replace("#", "");
  return `#${(clean.length >= 6 ? clean.slice(0, 6) : "0B101F").toUpperCase()}`;
}

function Section({ title, icon, children, action }: { title: string; icon?: ReactNode; children: ReactNode; action?: ReactNode }) {
  return (
    <section className="studio-section">
      <div className="studio-section-head">
        <span className="studio-section-title">{icon}<strong>{title}</strong></span>
        {action}
      </div>
      {children}
    </section>
  );
}

export interface StudioInspectorProps {
  project: StudioProject;
  clip: StudioClip | null;
  track: StudioTrack | null;
  playheadClock: PlayheadClock;
  onUpdateClip: (clipId: string, patch: Partial<StudioClip>) => void;
  onMoveClip: (clipId: string, start: number, toTrackId?: string) => void;
  onEffect: (clipId: string, effect: StudioEffect) => void;
  onAddKeyframe: (clipId: string, at: number) => string | null;
  onUpdateKeyframe: (clipId: string, keyframeId: string, patch: Partial<StudioKeyframe>) => void;
  onRemoveKeyframe: (clipId: string, keyframeId: string) => void;
  onResetTransform: (clipId: string) => void;
  onAddCaption: () => void;
  onAddSticker: () => void;
  onSetAspect: (aspect: StudioProject["aspect"]) => void;
  onApplyShorts: () => void;
  onSetLowSpec: (on: boolean) => void;
}

export function StudioInspector(props: StudioInspectorProps) {
  const {
    project,
    clip,
    track,
    playheadClock,
    onUpdateClip,
    onMoveClip,
    onEffect,
    onAddKeyframe,
    onUpdateKeyframe,
    onRemoveKeyframe,
    onResetTransform,
    onAddCaption,
    onAddSticker,
    onSetAspect,
    onApplyShorts,
    onSetLowSpec,
  } = props;
  const { t } = useT();
  const canvasW = project.aspect === "9:16" ? 1080 : 1920;
  const canvasH = project.aspect === "9:16" ? 1920 : 1080;
  const formatPosX = (v: number) => {
    const px = Math.round((v * canvasW) / 2);
    return `${px > 0 ? "+" : ""}${px} px`;
  };
  const formatPosY = (v: number) => {
    const px = Math.round((v * canvasH) / 2);
    return `${px > 0 ? "+" : ""}${px} px`;
  };
  const [tab, setTab] = useState<InspectorTab>("transform");
  const [keyframeId, setKeyframeId] = useState<string | null>(null);

  useEffect(() => {
    if (!clip) {
      setTab("transform");
      setKeyframeId(null);
      return;
    }
    setTab(clip.kind === "text" || clip.kind === "sticker" ? "graphic" : "transform");
    setKeyframeId(clip.keyframes[0]?.id ?? null);
  }, [clip?.id]);

  useEffect(() => {
    if (!clip) return;
    if (keyframeId && clip.keyframes.some((k) => k.id === keyframeId)) return;
    setKeyframeId(clip.keyframes[0]?.id ?? null);
  }, [clip, keyframeId]);

  const totalDuration = useMemo(() => projectDuration(project), [project]);
  const keyframe = clip?.keyframes.find((k) => k.id === keyframeId) ?? null;
  const trackOptions = clip ? trackMoveOptions(project, clip.id) : [];

  if (!clip || !track) {
    return (
      <aside className="studio-panel studio-inspector-panel" aria-label={t("studio.inspector")}>
        <div className="studio-panel-head">
          <div className="studio-panel-title"><Icon name="sliders" size={15} /><strong>{t("studio.inspector")}</strong></div>
        </div>
        <div className="studio-inspector-scroll">
          <div className="studio-empty-inspector">
            <span className="studio-empty-inspector-icon"><Icon name="keyframe" size={24} /></span>
            <strong>{t("studio.noSelectionTitle")}</strong>
            <p>{t("studio.noSelectionHint")}</p>
            <div className="studio-quick-actions">
              <Button size="sm" variant="soft" icon="text" onClick={onAddCaption}>{t("studio.addCaptionAtPlayhead")}</Button>
              <Button size="sm" variant="soft" icon="star" onClick={onAddSticker}>{t("studio.addStickerAtPlayhead")}</Button>
            </div>
          </div>
          <Section title={t("studio.shortsPreset")} icon={<Icon name="maximize" size={14} />}>
            <div className="studio-preset-grid two">
              <button className={`studio-choice ${project.aspect === "16:9" ? "is-active" : ""}`} onClick={() => onSetAspect("16:9")}>
                <span className="studio-ratio-box wide" /><strong>{t("studio.aspect169")}</strong>
              </button>
              <button className={`studio-choice ${project.aspect === "9:16" ? "is-active" : ""}`} onClick={onApplyShorts}>
                <span className="studio-ratio-box tall" /><strong>{t("studio.shortsPreset")}</strong>
              </button>
            </div>
          </Section>
          <Section title={t("studio.lowSpec")} icon={<Icon name="cpu" size={14} />}>
            <ToggleRow label={t("studio.lowSpec")} hint={project.lowSpec ? t("studio.lowSpecOn") : t("studio.lowSpecOff")} checked={project.lowSpec} onChange={onSetLowSpec} />
          </Section>
          <Section title={t("studio.projectStats", { tracks: project.tracks.length, clips: project.tracks.reduce((n, tr) => n + tr.clips.length, 0), duration: `${totalDuration.toFixed(1)}s` })} icon={<Icon name="info" size={14} />}>
            <div className="studio-shortcut-list">
              {[t("studio.shortcutS"), t("studio.shortcutDel"), t("studio.shortcutShiftDel"), t("studio.shortcutJK"), t("studio.shortcutSpace"), t("studio.shortcutUndo"), t("studio.shortcutSave"), t("studio.shortcutMarker")].map((line) => (
                <span key={line}>{line}</span>
              ))}
            </div>
          </Section>
        </div>
      </aside>
    );
  }

  const isText = clip.kind === "text";
  const isSticker = clip.kind === "sticker";
  const isAudioCapable = clip.kind === "media" || clip.kind === "audio";
  const durationMax = isAudioCapable ? maxMediaClipDuration(clip) : 3600;
  const isVisual = clip.kind !== "audio";
  const tabOptions: Array<{ id: InspectorTab; label: string; icon: "move" | "palette" | "volume" | "text" }> = [
    { id: "transform", label: t("studio.transform"), icon: "move" },
    { id: "effects", label: t("studio.effects"), icon: "palette" },
    ...(isAudioCapable ? [{ id: "audio" as const, label: t("studio.audioTab"), icon: "volume" as const }] : []),
    ...(isText || isSticker ? [{ id: "graphic" as const, label: isText ? t("studio.textTab") : t("studio.stickerTab"), icon: "text" as const }] : []),
  ];

  const update = (patch: Partial<StudioClip>) => onUpdateClip(clip.id, patch);

  return (
    <aside className="studio-panel studio-inspector-panel" aria-label={t("studio.inspector")}>
      <div className="studio-panel-head">
        <div className="studio-panel-title">
          <Icon name="sliders" size={15} />
          <strong>{t("studio.inspector")}</strong>
        </div>
        <span className={`studio-kind-badge kind-${track.kind}`}>{clip.kind === "media" ? t("studio.video") : clip.kind === "image" ? t("studio.image") : clip.kind === "audio" ? t("studio.audio") : clip.kind === "text" ? t("studio.textTab") : t("studio.stickerTab")}</span>
      </div>
      <div className="studio-tabs" role="tablist">
        {tabOptions.map((option) => (
          <button
            key={option.id}
            role="tab"
            aria-selected={tab === option.id}
            className={`studio-tab ${tab === option.id ? "is-active" : ""}`}
            onClick={() => setTab(option.id)}
          >
            <Icon name={option.icon} size={13} /> {option.label}
          </button>
        ))}
      </div>
      <div className="studio-inspector-scroll">
        <div className="studio-clip-id-card">
          <label className="studio-mini-field grow">
            <span>{t("studio.clipName")}</span>
            <input className="input" value={clip.name} onChange={(e) => update({ name: e.target.value })} />
          </label>
          <div className="studio-clip-id-times num">
            <span>{formatStudioTime(clip.start, "hundredths")}</span>
            <Icon name="arrowRight" size={12} />
            <span>{formatStudioTime(clip.start + clip.duration, "hundredths")}</span>
          </div>
        </div>

        {tab === "transform" && (
          <>
            <Section title={t("studio.transform")} icon={<Icon name="move" size={14} />} action={<Button size="sm" variant="ghost" onClick={() => onResetTransform(clip.id)}>{t("studio.resetTransform")}</Button>}>
              <RangeRow label={t("studio.positionX")} value={clip.posX} min={-1} max={1} step={0.005} format={formatPosX} onChange={(v) => update({ posX: v })} />
              <RangeRow label={t("studio.positionY")} value={clip.posY} min={-1} max={1} step={0.005} format={formatPosY} onChange={(v) => update({ posY: v })} />
              <RangeRow label={t("studio.scale")} value={clip.scale} min={0.05} max={3} format={(v) => `${Math.round(v * 100)}%`} onChange={(v) => update({ scale: v })} />
              <RangeRow label={t("studio.rotation")} value={clip.rotation} min={-180} max={180} step={1} format={(v) => `${Math.round(v)}°`} onChange={(v) => update({ rotation: v })} />
              <RangeRow label={t("studio.opacity")} value={clip.opacity} min={0} max={1} format={(v) => `${Math.round(v * 100)}%`} onChange={(v) => update({ opacity: v })} />
              <div className="studio-inline-actions">
                <button className={`studio-choice compact ${clip.scale <= 0.45 ? "is-active" : ""}`} onClick={() => onEffect(clip.id, { type: "pip" })}>
                  <Icon name="maximize" size={13} /><span>{t("studio.pip")}</span>
                </button>
                <button className={`studio-choice compact ${clip.chromaKey.enabled ? "is-active" : ""}`} onClick={() => onEffect(clip.id, { type: "chroma", enabled: !clip.chromaKey.enabled })}>
                  <Icon name="keyframe" size={13} /><span>{t("studio.chromaKey")}</span>
                </button>
              </div>
              <p className="studio-hint">{t("studio.pipHint")} · {t("studio.chromaHint")}</p>
            </Section>

            <Section
              title={t("studio.keyframes")}
              icon={<Icon name="keyframe" size={14} />}
              action={
                <Button
                  size="sm"
                  variant="soft"
                  icon="plus"
                  disabled={clip.keyframes.length >= MAX_KEYFRAMES_PER_CLIP}
                  title={clip.keyframes.length >= MAX_KEYFRAMES_PER_CLIP ? t("studio.keyframeLimitHint") : undefined}
                  onClick={() => {
                    const id = onAddKeyframe(clip.id, playheadClock.get());
                    if (id) setKeyframeId(id);
                  }}
                >
                  {t("studio.addKeyframe")}
                </Button>
              }
            >
              {clip.keyframes.length === 0 ? (
                <p className="studio-hint">{t("studio.noKeyframes")}</p>
              ) : (
                <>
                  <div className="studio-kf-chips" role="list">
                    {clip.keyframes.map((k) => (
                      <button
                        key={k.id}
                        role="listitem"
                        className={`studio-kf-chip ${k.id === keyframeId ? "is-active" : ""}`}
                        onClick={() => setKeyframeId(k.id)}
                      >
                        <Icon name="keyframe" size={11} />
                        <span className="num">{t("studio.keyframeAt", { t: k.at.toFixed(2) })}</span>
                      </button>
                    ))}
                  </div>
                  {keyframe && (
                    <div className="studio-kf-editor">
                      <div className="studio-kf-head">
                        <strong className="num">{t("studio.keyframeAt", { t: keyframe.at.toFixed(2) })}</strong>
                        <button className="studio-text-btn danger" onClick={() => onRemoveKeyframe(clip.id, keyframe.id)}>
                          <Icon name="trash" size={12} /> {t("studio.removeKeyframe")}
                        </button>
                      </div>
                      <label className="studio-mini-field">
                        <span>{t("studio.easing")}</span>
                        <select className="input" value={keyframe.easing} onChange={(e) => onUpdateKeyframe(clip.id, keyframe.id, { easing: e.target.value as StudioKeyframe["easing"] })}>
                          <option value="linear">{t("studio.linear")}</option>
                          <option value="ease-in-out">{t("studio.easeInOut")}</option>
                        </select>
                      </label>
                      <RangeRow label={t("studio.positionX")} value={keyframe.posX} min={-1} max={1} step={0.005} format={formatPosX} onChange={(v) => onUpdateKeyframe(clip.id, keyframe.id, { posX: v })} />
                      <RangeRow label={t("studio.positionY")} value={keyframe.posY} min={-1} max={1} step={0.005} format={formatPosY} onChange={(v) => onUpdateKeyframe(clip.id, keyframe.id, { posY: v })} />
                      <RangeRow label={t("studio.scale")} value={keyframe.scale} min={0.05} max={3} format={(v) => `${Math.round(v * 100)}%`} onChange={(v) => onUpdateKeyframe(clip.id, keyframe.id, { scale: v })} />
                      <RangeRow label={t("studio.rotation")} value={keyframe.rotation} min={-180} max={180} step={1} format={(v) => `${Math.round(v)}°`} onChange={(v) => onUpdateKeyframe(clip.id, keyframe.id, { rotation: v })} />
                      <RangeRow label={t("studio.opacity")} value={keyframe.opacity} min={0} max={1} format={(v) => `${Math.round(v * 100)}%`} onChange={(v) => onUpdateKeyframe(clip.id, keyframe.id, { opacity: v })} />
                    </div>
                  )}
                  <p className="studio-hint">{t("studio.keyframeHint")}</p>
                </>
              )}
              {clip.keyframes.length >= MAX_KEYFRAMES_PER_CLIP && (
                <p className="studio-hint">{t("studio.keyframeLimitReached")}</p>
              )}
            </Section>

            <Section title={t("studio.blend")} icon={<Icon name="layers" size={14} />}>
              <div className="studio-field-grid two">
                <label className="studio-mini-field">
                  <span>{t("studio.blend")}</span>
                  <select className="input" value={clip.blend} onChange={(e) => onEffect(clip.id, { type: "blend", blend: e.target.value as StudioBlend })}>
                    {(["normal", "screen", "multiply", "overlay", "lighten"] as StudioBlend[]).map((value) => (
                      <option key={value} value={value}>{t(`studio.blend${value.charAt(0).toUpperCase()}${value.slice(1)}`)}</option>
                    ))}
                  </select>
                </label>
                <label className="studio-mini-field">
                  <span>{t("studio.fit")}</span>
                  <select className="input" value={clip.fit} onChange={(e) => update({ fit: e.target.value as StudioClip["fit"] })}>
                    <option value="contain">{t("studio.contain")}</option>
                    <option value="cover">{t("studio.cover")}</option>
                  </select>
                </label>
              </div>
              {clip.chromaKey.enabled && (
                <div className="studio-subcard">
                  <div className="studio-field-grid two">
                    <label className="studio-mini-field">
                      <span>{t("studio.keyColor")}</span>
                      <input className="studio-color" type="color" value={baseHex(clip.chromaKey.color)} onChange={(e) => update({ chromaKey: { ...clip.chromaKey, color: e.target.value.toUpperCase() } })} />
                    </label>
                  </div>
                  <RangeRow label={t("studio.similarity")} value={clip.chromaKey.similarity} min={0.02} max={0.8} onChange={(v) => update({ chromaKey: { ...clip.chromaKey, similarity: v } })} />
                  <RangeRow label={t("studio.chromaBlend")} value={clip.chromaKey.blend} min={0.01} max={0.5} onChange={(v) => update({ chromaKey: { ...clip.chromaKey, blend: v } })} />
                </div>
              )}
            </Section>
          </>
        )}

        {tab === "effects" && (
          <>
            <Section title={t("studio.speed")} icon={<Icon name="clock" size={14} />}>
              <div className="studio-chip-grid">
                {SPEED_PRESETS.map((speed) => (
                  <button
                    key={speed}
                    className={`studio-speed-chip ${Math.abs(clip.speed - speed) < 0.001 ? "is-active" : ""}`}
                    disabled={!isAudioCapable}
                    onClick={() => onEffect(clip.id, { type: "speed", speed })}
                  >
                    {speed}×
                  </button>
                ))}
              </div>
              <RangeRow label={t("studio.speed")} value={clip.speed} min={0.25} max={4} step={0.05} format={(v) => `${v.toFixed(2)}×`} disabled={!isAudioCapable} onChange={(v) => onEffect(clip.id, { type: "speed", speed: v })} />
              <p className="studio-hint">{t("studio.speedHint")}</p>
              <div className="studio-freeze-row">
                <RangeRow label={t("studio.freeze")} value={clip.freeze} min={0} max={MAX_FREEZE} step={0.1} format={(v) => `${v.toFixed(1)}s`} disabled={!isAudioCapable} onChange={(v) => onEffect(clip.id, { type: "freeze", seconds: v })} />
                <Button size="sm" variant="soft" disabled={!isAudioCapable} onClick={() => onEffect(clip.id, { type: "freeze", seconds: 2 })}>{t("studio.freezeButton")}</Button>
              </div>
            </Section>

            <Section title={t("studio.fade")} icon={<Icon name="clock" size={14} />}>
              <RangeRow label={t("studio.fadeIn")} value={clip.fadeIn} min={0} max={5} step={0.05} format={(v) => `${v.toFixed(2)}s`} onChange={(v) => update({ fadeIn: v })} />
              <RangeRow label={t("studio.fadeOut")} value={clip.fadeOut} min={0} max={5} step={0.05} format={(v) => `${v.toFixed(2)}s`} onChange={(v) => update({ fadeOut: v })} />
            </Section>

            <Section title={t("studio.colorGrade")} icon={<Icon name="palette" size={14} />}>
              <div className="studio-color-grid">
                {COLOR_PRESETS.map((preset) => (
                  <button
                    key={preset.id}
                    className={`studio-color-choice ${clip.colorPreset === preset.id ? "is-active" : ""}`}
                    onClick={() => onEffect(clip.id, { type: "color", preset: preset.id })}
                    title={t(`studio.color${preset.id.charAt(0).toUpperCase()}${preset.id.slice(1)}`)}
                  >
                    <span className={`studio-color-swatch swatch-${preset.id}`} style={{ filter: preset.filter === "none" ? undefined : preset.filter }} />
                    <span>{t(`studio.color${preset.id.charAt(0).toUpperCase()}${preset.id.slice(1)}`)}</span>
                  </button>
                ))}
              </div>
            </Section>

            <Section title={t("studio.transition")} icon={<Icon name="layers" size={14} />}>
              <div className="studio-preset-chips">
                {(["none", "fade", "dissolve", "slide", "zoom", "wipe"] as StudioTransition[]).map((value) => (
                  <button
                    key={value}
                    className={`studio-chip-btn ${clip.transition === value ? "is-active" : ""}`}
                    onClick={() => onEffect(clip.id, { type: "transition", preset: value })}
                  >
                    {t(`studio.transition${value.charAt(0).toUpperCase()}${value.slice(1)}`)}
                  </button>
                ))}
              </div>
              <RangeRow label={t("studio.transition")} value={clip.transitionDuration} min={0.1} max={2} step={0.05} format={(v) => `${v.toFixed(2)}s`} disabled={clip.transition === "none"} onChange={(v) => update({ transitionDuration: v })} />
            </Section>

            <Section title={t("studio.backgroundBlur")} icon={<Icon name="maximize" size={14} />}>
              <ToggleRow label={t("studio.backgroundBlur")} hint={t("studio.shortsPreset")} checked={clip.backgroundBlur} onChange={(enabled) => onEffect(clip.id, { type: "shorts-blur", enabled })} />
              <Button size="sm" variant="soft" icon="maximize" onClick={onApplyShorts}>{t("studio.shortsPreset")}</Button>
            </Section>
          </>
        )}

        {tab === "audio" && (
          <>
            <Section title={t("studio.audioTab")} icon={<Icon name="volume" size={14} />}>
              <RangeRow label={t("studio.volume")} value={clip.volume} min={0} max={2} format={(v) => `${Math.round(v * 100)}%`} onChange={(v) => update({ volume: v })} />
            </Section>
            <Section title={t("studio.normalize")} icon={<Icon name="signal" size={14} />}>
              <ToggleRow label={t("studio.normalize")} hint={t("studio.normalizeHint")} checked={clip.normalize} onChange={(enabled) => onEffect(clip.id, { type: "normalize", enabled })} />
              <ToggleRow label={t("studio.ducking")} hint={t("studio.duckingHint")} checked={clip.ducking} onChange={(enabled) => onEffect(clip.id, { type: "ducking", enabled })} />
            </Section>
          </>
        )}

        {tab === "graphic" && isText && clip.text && (
          <>
            <Section title={t("studio.textTab")} icon={<Icon name="text" size={14} />}>
              <label className="studio-mini-field">
                <span>{t("studio.content")}</span>
                <textarea
                  className="input studio-textarea"
                  rows={3}
                  value={clip.text.content}
                  onChange={(e) => update({ name: e.target.value.slice(0, 28) || "Text", text: { ...clip.text!, content: e.target.value } })}
                />
              </label>
              <div className="studio-chip-grid">
                {CAPTION_PRESETS.map((preset, index) => (
                  <button
                    key={preset.id}
                    className="studio-chip-btn"
                    onClick={() =>
                      update({
                        text: {
                          ...clip.text!,
                          fontSize: preset.fontSize,
                          color: preset.color,
                          background: preset.background,
                          bold: preset.bold,
                          align: preset.align,
                        },
                      })
                    }
                  >
                    {t(preset.id === "caption-bottom" ? "studio.captionBottom" : preset.id === "caption-pop" ? "studio.captionPop" : preset.id === "caption-minimal" ? "studio.captionMinimal" : "studio.captionTicker")}
                  </button>
                ))}
              </div>
              <RangeRow label={t("studio.fontSize")} value={clip.text.fontSize} min={16} max={140} step={1} format={(v) => `${Math.round(v)}px`} onChange={(v) => update({ text: { ...clip.text!, fontSize: v } })} />
              <div className="studio-field-grid two">
                <label className="studio-mini-field">
                  <span>{t("studio.textColor")}</span>
                  <input className="studio-color" type="color" value={baseHex(clip.text.color)} onChange={(e) => update({ text: { ...clip.text!, color: e.target.value.toUpperCase() } })} />
                </label>
                <label className="studio-mini-field">
                  <span>{t("studio.textBackground")}</span>
                  <input className="studio-color" type="color" value={baseHex(clip.text.background)} onChange={(e) => update({ text: { ...clip.text!, background: `${e.target.value.toUpperCase()}E0` } })} />
                </label>
              </div>
              <ToggleRow label={t("studio.bold")} checked={clip.text.bold} onChange={(bold) => update({ text: { ...clip.text!, bold } })} />
              <div className="studio-chip-grid three">
                {(["left", "center", "right"] as const).map((align) => (
                  <button key={align} className={`studio-chip-btn ${clip.text!.align === align ? "is-active" : ""}`} onClick={() => update({ text: { ...clip.text!, align } })}>
                    {align === "left" ? t("studio.alignLeft") : align === "center" ? t("studio.alignCenter") : t("studio.alignRight")}
                  </button>
                ))}
              </div>
            </Section>
          </>
        )}

        {tab === "graphic" && isSticker && clip.sticker && (
          <>
            <Section title={t("studio.stickerTab")} icon={<Icon name="star" size={14} />}>
              <div className="studio-sticker-grid">
                {STICKER_PRESETS.map((glyph) => (
                  <button
                    key={glyph}
                    className={`studio-sticker-choice ${clip.sticker!.glyph === glyph ? "is-active" : ""}`}
                    aria-label={`${t("studio.stickerGlyph")} ${glyph}`}
                    onClick={() => update({ name: `Sticker ${glyph}`, sticker: { ...clip.sticker!, glyph } })}
                  >
                    {glyph}
                  </button>
                ))}
              </div>
              <RangeRow label={t("studio.stickerSize")} value={clip.sticker.size} min={48} max={320} step={2} format={(v) => `${Math.round(v)}px`} onChange={(v) => update({ sticker: { ...clip.sticker!, size: v } })} />
              <div className="studio-swatch-row">
                {STICKER_COLORS.map((color) => (
                  <button
                    key={color}
                    className={`studio-swatch-btn ${clip.sticker!.color === color ? "is-active" : ""}`}
                    style={{ background: color }}
                    aria-label={color}
                    onClick={() => update({ sticker: { ...clip.sticker!, color } })}
                  />
                ))}
                <input className="studio-color" type="color" value={baseHex(clip.sticker.color)} onChange={(e) => update({ sticker: { ...clip.sticker!, color: e.target.value.toUpperCase() } })} />
              </div>
              <ToggleRow label={t("studio.textBackground")} checked={clip.sticker.background !== "#00000000"} onChange={(on) => update({ sticker: { ...clip.sticker!, background: on ? "#0B101F99" : "#00000000" } })} />
            </Section>
          </>
        )}

        <Section title={t("studio.track")} icon={<Icon name="layers" size={14} />}>
          <div className="studio-field-grid two">
            <label className="studio-mini-field">
              <span>{t("studio.track")}</span>
              <select className="input" value={track.id} disabled={track.locked} onChange={(e) => onMoveClip(clip.id, clip.start, e.target.value)}>
                {trackOptions.map((candidate) => (
                  <option key={candidate.id} value={candidate.id}>{candidate.name}</option>
                ))}
              </select>
            </label>
            <label className="studio-mini-field">
              <span>{t("studio.startTime")}</span>
              <input className="input num" type="number" min={0} step={0.05} value={Number(clip.start.toFixed(2))} onChange={(e) => onMoveClip(clip.id, Math.max(0, Number(e.target.value) || 0), track.id)} />
            </label>
            <label className="studio-mini-field">
              <span>{t("studio.durationTime")}</span>
              <input className="input num" type="number" min={MIN_CLIP_SEC} max={durationMax} step={0.05} value={Number(clip.duration.toFixed(2))} onChange={(e) => update({ duration: clamp(Number(e.target.value) || MIN_CLIP_SEC, MIN_CLIP_SEC, durationMax) })} />
            </label>
            {isAudioCapable && (
              <label className="studio-mini-field">
                <span>{t("studio.sourceIn")}</span>
                <input className="input num" type="number" min={0} step={0.05} value={Number(clip.sourceStart.toFixed(2))} onChange={(e) => update({ sourceStart: Math.max(0, Number(e.target.value) || 0) })} />
              </label>
            )}
          </div>
          <p className="studio-hint">{track.locked ? t("studio.trackLocked") : t("studio.keyframeHint")}</p>
        </Section>
        {isVisual && <PipHint clip={clip} track={track} clock={playheadClock} text={t("studio.pipHint")} />}
      </div>
    </aside>
  );
}

/* Subscribes to the transport clock on its own so the inspector body stays
 * untouched while the playhead advances. */
function PipHint({ clip, track, clock, text }: { clip: StudioClip; track: StudioTrack; clock: PlayheadClock; text: string }) {
  const playhead = usePlayhead(clock);
  if (transformAt(clip, clamp(playhead - clip.start, 0, clip.duration), track.clips).scale >= 1) return null;
  return <p className="studio-hint">{text}</p>;
}
