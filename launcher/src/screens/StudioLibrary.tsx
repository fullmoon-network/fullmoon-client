import { useEffect, useState } from "react";
import { Icon, type IconName } from "../components/Icon";
import { openExternal } from "../core/client";
import { useT } from "../i18n";
import {
  BUILTIN_AUDIO_ITEMS,
  auditionBuiltinAudio,
  stopAudition,
  type BuiltinAudioSpec,
} from "../studio/builtinAudio";
import type { StudioColorPreset, StudioEffect, StudioText, StudioTransition } from "../studio/types";

export type StudioBinTab = "media" | "captions" | "effects" | "transitions" | "music" | "templates";

export interface LibraryCaptionPreset {
  id: string;
  labelKey: string;
  sampleKey: string;
  posY: number;
  text: Omit<StudioText, "content">;
}

export const LIBRARY_CAPTION_PRESETS: LibraryCaptionPreset[] = [
  {
    id: "cap-lower",
    labelKey: "studio.lib.capLower",
    sampleKey: "studio.lib.capLowerSample",
    posY: 0.36,
    text: { fontSize: 40, color: "#FFFFFF", background: "rgba(10,12,18,0.74)", bold: true, align: "center" },
  },
  {
    id: "cap-kill",
    labelKey: "studio.lib.capKill",
    sampleKey: "studio.lib.capKillSample",
    posY: -0.34,
    text: { fontSize: 46, color: "#F5D06E", background: "rgba(22,14,8,0.82)", bold: true, align: "center" },
  },
  {
    id: "cap-shorts",
    labelKey: "studio.lib.capShorts",
    sampleKey: "studio.lib.capShortsSample",
    posY: -0.26,
    text: { fontSize: 58, color: "#FFFFFF", background: "rgba(56,118,242,0.88)", bold: true, align: "center" },
  },
  {
    id: "cap-neon",
    labelKey: "studio.lib.capNeon",
    sampleKey: "studio.lib.capNeonSample",
    posY: 0.0,
    text: { fontSize: 52, color: "#65D6C4", background: "rgba(8,24,28,0.72)", bold: true, align: "center" },
  },
  {
    id: "cap-cinema",
    labelKey: "studio.lib.capCinema",
    sampleKey: "studio.lib.capCinemaSample",
    posY: 0.39,
    text: { fontSize: 34, color: "#E9ECF2", background: "rgba(0,0,0,0.45)", bold: false, align: "center" },
  },
  {
    id: "cap-meme",
    labelKey: "studio.lib.capMeme",
    sampleKey: "studio.lib.capMemeSample",
    posY: -0.38,
    text: { fontSize: 50, color: "#FF6B7A", background: "rgba(14,14,18,0.86)", bold: true, align: "center" },
  },
];

const COLOR_ITEMS: Array<{ id: StudioColorPreset; labelKey: string; gradient: string }> = [
  { id: "none", labelKey: "studio.color.none", gradient: "linear-gradient(90deg, #4b5563, #9ca3af)" },
  { id: "warm", labelKey: "studio.color.warm", gradient: "linear-gradient(90deg, #b45309, #f59e0b)" },
  { id: "cool", labelKey: "studio.color.cool", gradient: "linear-gradient(90deg, #1d4ed8, #38bdf8)" },
  { id: "vivid", labelKey: "studio.color.vivid", gradient: "linear-gradient(90deg, #db2777, #22d3ee)" },
  { id: "mono", labelKey: "studio.color.mono", gradient: "linear-gradient(90deg, #111827, #e5e7eb)" },
  { id: "cinematic", labelKey: "studio.color.cinematic", gradient: "linear-gradient(90deg, #0f766e, #d97706)" },
];

const TRANSITION_ITEMS: Array<{ id: StudioTransition; labelKey: string; badge: string }> = [
  { id: "none", labelKey: "studio.transition.none", badge: "—" },
  { id: "fade", labelKey: "studio.transition.fade", badge: "0.5s" },
  { id: "dissolve", labelKey: "studio.transition.dissolve", badge: "0.5s" },
  { id: "slide", labelKey: "studio.transition.slide", badge: "0.4s" },
  { id: "zoom", labelKey: "studio.transition.zoom", badge: "0.4s" },
  { id: "wipe", labelKey: "studio.transition.wipe", badge: "0.5s" },
];

export type StudioTemplateId = "shorts-highlight" | "youtube-montage" | "cinematic-vlog" | "discord-quick";

const TEMPLATE_ITEMS: Array<{ id: StudioTemplateId; labelKey: string; descKey: string; aspect: string; icon: IconName }> = [
  { id: "shorts-highlight", labelKey: "studio.lib.tplShorts", descKey: "studio.lib.tplShortsDesc", aspect: "9:16", icon: "zap" },
  { id: "youtube-montage", labelKey: "studio.lib.tplMontage", descKey: "studio.lib.tplMontageDesc", aspect: "16:9", icon: "film" },
  { id: "cinematic-vlog", labelKey: "studio.lib.tplCinema", descKey: "studio.lib.tplCinemaDesc", aspect: "16:9", icon: "star" },
  { id: "discord-quick", labelKey: "studio.lib.tplDiscord", descKey: "studio.lib.tplDiscordDesc", aspect: "16:9", icon: "clips" },
];

export const NCS_MUSIC_URL = "https://ncs.io/music";

interface Props {
  tab: Exclude<StudioBinTab, "media">;
  activeColor?: StudioColorPreset;
  activeTransition?: StudioTransition;
  hasSelectedClip: boolean;
  onAddCaptionPreset: (preset: LibraryCaptionPreset) => void;
  onApplyEffect: (effect: StudioEffect) => void;
  onAddBuiltinAudio: (spec: BuiltinAudioSpec) => void;
  onApplyTemplate: (templateId: StudioTemplateId) => void;
}

export function StudioLibraryPanel({
  tab,
  activeColor,
  activeTransition,
  hasSelectedClip,
  onAddCaptionPreset,
  onApplyEffect,
  onAddBuiltinAudio,
  onApplyTemplate,
}: Props) {
  const { t } = useT();
  const [playingId, setPlayingId] = useState<string | null>(null);

  useEffect(() => () => stopAudition(), []);

  if (tab === "captions") {
    return (
      <div className="studio-lib-body" data-studio-lib="captions">
        <div className="studio-lib-section-label">{t("studio.lib.captionPresets")}</div>
        <div className="studio-lib-grid">
          {LIBRARY_CAPTION_PRESETS.map((preset) => (
            <button
              key={preset.id}
              type="button"
              className="studio-lib-card"
              onClick={() => onAddCaptionPreset(preset)}
              data-studio-lib-item={preset.id}
            >
              <span
                className="studio-lib-cap-preview"
                style={{
                  color: preset.text.color,
                  background: preset.text.background,
                  fontWeight: preset.text.bold ? 700 : 500,
                }}
              >
                {t(preset.sampleKey)}
              </span>
              <span className="studio-lib-card-label">{t(preset.labelKey)}</span>
            </button>
          ))}
        </div>
      </div>
    );
  }

  if (tab === "effects") {
    return (
      <div className="studio-lib-body" data-studio-lib="effects">
        <div className="studio-lib-section-label">
          <span>{t("studio.lib.colorPresets")}</span>
          {!hasSelectedClip && <span className="studio-lib-hint">{t("studio.lib.appliesAuto")}</span>}
        </div>
        <div className="studio-lib-grid">
          {COLOR_ITEMS.map((item) => (
            <button
              key={item.id}
              type="button"
              className={`studio-lib-card ${activeColor === item.id ? "is-active" : ""}`}
              onClick={() => onApplyEffect({ type: "color", preset: item.id })}
              data-studio-lib-item={`color-${item.id}`}
            >
              <span className="studio-lib-swatch" style={{ background: item.gradient }} />
              <span className="studio-lib-card-label">{t(item.labelKey)}</span>
            </button>
          ))}
        </div>
        <div className="studio-lib-section-label">{t("studio.lib.quickFx")}</div>
        <div className="studio-lib-list">
          <button type="button" className="studio-lib-row" onClick={() => onApplyEffect({ type: "pip" })}>
            <Icon name="layers" size={13} />
            <span className="studio-lib-row-title">{t("studio.pip")}</span>
            <span className="studio-lib-badge">PiP</span>
          </button>
          <button type="button" className="studio-lib-row" onClick={() => onApplyEffect({ type: "shorts-blur", enabled: true })}>
            <Icon name="sliders" size={13} />
            <span className="studio-lib-row-title">{t("studio.backgroundBlur")}</span>
            <span className="studio-lib-badge">9:16</span>
          </button>
          <button type="button" className="studio-lib-row" onClick={() => onApplyEffect({ type: "chroma", enabled: true })}>
            <Icon name="palette" size={13} />
            <span className="studio-lib-row-title">{t("studio.chromaKey")}</span>
            <span className="studio-lib-badge">RGB</span>
          </button>
          <button type="button" className="studio-lib-row" onClick={() => onApplyEffect({ type: "normalize", enabled: true })}>
            <Icon name="volume" size={13} />
            <span className="studio-lib-row-title">{t("studio.normalize")}</span>
            <span className="studio-lib-badge">dB</span>
          </button>
        </div>
      </div>
    );
  }

  if (tab === "transitions") {
    return (
      <div className="studio-lib-body" data-studio-lib="transitions">
        <div className="studio-lib-section-label">
          <span>{t("studio.lib.transitionPresets")}</span>
          {!hasSelectedClip && <span className="studio-lib-hint">{t("studio.lib.appliesAuto")}</span>}
        </div>
        <div className="studio-lib-grid">
          {TRANSITION_ITEMS.map((item) => (
            <button
              key={item.id}
              type="button"
              className={`studio-lib-card ${activeTransition === item.id ? "is-active" : ""}`}
              onClick={() => onApplyEffect({ type: "transition", preset: item.id })}
              data-studio-lib-item={`tr-${item.id}`}
            >
              <span className={`studio-lib-tr-glyph is-${item.id}`}>
                <i />
                <i />
              </span>
              <span className="studio-lib-card-label">
                {t(item.labelKey)}
                <small className="num">{item.badge}</small>
              </span>
            </button>
          ))}
        </div>
      </div>
    );
  }

  if (tab === "music") {
    const bgms = BUILTIN_AUDIO_ITEMS.filter((i) => i.category === "bgm");
    const sfx = BUILTIN_AUDIO_ITEMS.filter((i) => i.category === "sfx");
    const renderAudioRow = (spec: BuiltinAudioSpec) => {
      const isPlaying = playingId === spec.id;
      return (
        <div key={spec.id} className="studio-lib-audio-row" data-studio-lib-item={spec.id}>
          <button
            type="button"
            className={`studio-lib-play ${isPlaying ? "is-playing" : ""}`}
            aria-label={isPlaying ? t("studio.stop") : t("studio.play")}
            title={isPlaying ? t("studio.stop") : t("studio.play")}
            onClick={() => {
              const started = auditionBuiltinAudio(spec.id, () => setPlayingId((cur) => (cur === spec.id ? null : cur)));
              setPlayingId(started ? spec.id : null);
            }}
          >
            <Icon name={isPlaying ? "stop" : "play"} size={11} />
          </button>
          <div className="studio-lib-audio-info">
            <strong>{t(spec.titleKey)}</strong>
            <span>{t(spec.metaKey)} · {spec.durationSec.toFixed(1)}s</span>
          </div>
          <button
            type="button"
            className="studio-media-add"
            title={t("studio.addToTimeline")}
            aria-label={`${t("studio.addToTimeline")} ${t(spec.titleKey)}`}
            onClick={() => onAddBuiltinAudio(spec)}
          >
            <Icon name="plus" size={14} />
          </button>
        </div>
      );
    };

    return (
      <div className="studio-lib-body" data-studio-lib="music">
        <div className="studio-lib-ncs-bar" data-studio-ncs-shortcut>
          <div className="studio-lib-ncs-copy">
            <strong>{t("studio.lib.ncsTitle")}</strong>
            <span>{t("studio.lib.ncsDesc")}</span>
          </div>
          <button
            type="button"
            className="studio-lib-ncs-btn"
            onClick={() => void openExternal(NCS_MUSIC_URL)}
            title={NCS_MUSIC_URL}
          >
            <span>{t("studio.lib.ncsOpen")}</span>
            <Icon name="external" size={12} />
          </button>
        </div>

        <div className="studio-lib-section-label">
          <span>{t("studio.lib.builtinBgm")}</span>
          <span className="studio-lib-badge">CC0</span>
        </div>
        <div className="studio-lib-list">{bgms.map(renderAudioRow)}</div>

        <div className="studio-lib-section-label">
          <span>{t("studio.lib.builtinSfx")}</span>
          <span className="studio-lib-badge">CC0</span>
        </div>
        <div className="studio-lib-list">{sfx.map(renderAudioRow)}</div>
      </div>
    );
  }

  return (
    <div className="studio-lib-body" data-studio-lib="templates">
      <div className="studio-lib-section-label">{t("studio.lib.templatePresets")}</div>
      <div className="studio-lib-list">
        {TEMPLATE_ITEMS.map((tpl) => (
          <button
            key={tpl.id}
            type="button"
            className="studio-lib-tpl-row"
            onClick={() => onApplyTemplate(tpl.id)}
            data-studio-lib-item={tpl.id}
          >
            <span className="studio-lib-tpl-icon"><Icon name={tpl.icon} size={14} /></span>
            <div className="studio-lib-audio-info">
              <strong>{t(tpl.labelKey)}</strong>
              <span>{t(tpl.descKey)}</span>
            </div>
            <span className="studio-lib-badge num">{tpl.aspect}</span>
          </button>
        ))}
      </div>
    </div>
  );
}
