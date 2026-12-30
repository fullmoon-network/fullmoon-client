import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type DragEvent as ReactDragEvent,
} from "react";
import { createPortal } from "react-dom";
import { Icon, type IconName } from "../components/Icon";
import { Button, Empty, ProgressBar } from "../components/ui";
import { core, errText, isRealCore } from "../core/client";
import type { Clip, ReplayStudioHandoff } from "../core/bindings";
import { useT } from "../i18n";
import {
  chooseProxyHeight,
  studioFrameCache,
} from "../studio/cache.ts";
import {
  importBrowserFiles,
  importFromPicker,
  importNativePaths,
  mediaSizeLabel,
  resolveAssetPreview,
  STUDIO_MEDIA_ACCEPT,
} from "../studio/media.ts";
import {
  EXPORT_PRESETS,
  addClip,
  addKeyframeAt,
  addMarker,
  addTrack,
  applyOneClickEffect,
  changeClipSpeed,
  clamp,
  cloneProject,
  commitHistory,
  createBlankProject,
  createHistory,
  advancePlayhead,
  clampPlayhead,
  createProjectFromClip,
  createProjectFromReplayHandoff,
  createStressProject,
  historyFlags,
  locateClip,
  makeStickerClip,
  makeTextClip,
  mediaClipFromAsset,
  moveClip,
  moveTrack,
  normalizeProject,
  nowIso,
  presetToRenderRequest,
  projectDuration,
  redoHistory,
  removeClip,
  removeKeyframe,
  removeTrack,
  resetTransform,
  rippleDeleteClip,
  setClipFreeze,
  snapTime,
  splitClipAt,
  trimClip,
  undoHistory,
  updateClip,
  updateKeyframe,
  updateTrack,
  uid,
  visualClipsAt,
} from "../studio/model.ts";
import { createPlayheadClock, type PlayheadClock } from "../studio/playhead.ts";
import { createRecoveryQueue, type RecoveryQueue } from "../studio/recoveryQueue.ts";
import {
  RECOVERY_MAX_AGE_MS,
  decodeProjectValue,
  encodeProjectFile,
  pickRecoveryCandidate,
  pruneDeadDrafts,
  snapshotProjectForRecovery,
  type RecoveryCandidate,
} from "../studio/projectFile.ts";
import type {
  StudioAsset,
  StudioClip,
  StudioCodec,
  StudioExportPresetId,
  StudioHistory,
  StudioKeyframe,
  StudioMediaImportResult,
  StudioProject,
  StudioProjectSummary,
  StudioProxy,
  StudioRenderResult,
  StudioTrack,
  StudioTrackKind,
} from "../studio/types.ts";
import { StudioTimeline } from "./StudioTimeline";
import { StudioTutorial } from "./StudioTutorial";
import { StudioLibraryPanel, LIBRARY_CAPTION_PRESETS, type LibraryCaptionPreset, type StudioBinTab, type StudioTemplateId } from "./StudioLibrary";
import { BUILTIN_AUDIO_ITEMS, buildBuiltinAudioAsset, type BuiltinAudioSpec } from "../studio/builtinAudio";
import { StudioPreview, formatPreciseTime } from "./StudioPreview";
import { StudioInspector } from "./StudioInspector";
import { useStore } from "../state/store";

type HistoryState = StudioHistory<StudioProject> & { limit?: number };

interface Notice {
  id: number;
  tone: "info" | "success" | "error";
  text: string;
}

const TRACK_KIND_ICON: Record<StudioTrackKind, IconName> = {
  video: "film",
  overlay: "layers",
  text: "text",
  sticker: "star",
  audio: "music",
};

const PRESET_ICON: Record<StudioExportPresetId, IconName> = {
  local: "save",
  "youtube-1080p60": "play",
  "youtube-4k60": "maximize",
  "shorts-9x16": "maximize",
  "discord-8mb": "download",
  "discord-25mb": "download",
  "clip-sns": "globe",
};

function safeFileName(value: string): string {
  const clean = value.trim().replace(/[\\/:*?"<>|]+/g, "-").replace(/\s+/g, " ").slice(0, 64);
  return clean || "fullmoon-studio";
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes >= 1_048_576) return `${(bytes / 1_048_576).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${Math.round(bytes)} B`;
}

function formatDuration(sec: number): string {
  const safe = Math.max(0, sec);
  const m = Math.floor(safe / 60);
  const s = Math.floor(safe % 60);
  return `${m}:${String(s).padStart(2, "0")}`;
}

/** The `?studio=stress` benchmark fixture is throwaway: it must never write
 *  autosave drafts or a recovery slot a real launch would then offer. */
function isStressStudioFixture(): boolean {
  if (typeof window === "undefined") return false;
  return new URLSearchParams(window.location.search).get("studio") === "stress";
}

function initialProjectFor(
  clip: Clip,
  replayHandoff?: ReplayStudioHandoff | null,
  replayLabels?: { firstPerson?: string; thirdPerson?: string },
): StudioProject {
  if (isStressStudioFixture()) return createStressProject(64, 4);
  if (replayHandoff) return createProjectFromReplayHandoff(replayHandoff, replayLabels);
  return createProjectFromClip(clip);
}

function readStudioDraftEntries(): Array<{ key: string; raw: string }> {
  if (typeof localStorage === "undefined") return [];
  const entries: Array<{ key: string; raw: string }> = [];
  try {
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i);
      if (!key || !key.startsWith("pinion.studio.draft.")) continue;
      const raw = localStorage.getItem(key);
      if (raw) entries.push({ key, raw });
    }
  } catch {
    /* storage denied: the core recovery slot is still probed */
  }
  return entries;
}

function writeRecoveryDraft(project: StudioProject): StudioProject | null {
  let snapshot: StudioProject;
  try {
    snapshot = snapshotProjectForRecovery(project);
  } catch {
    return null;
  }
  if (typeof localStorage !== "undefined") {
    try {
      localStorage.setItem(`pinion.studio.draft.${snapshot.id}`, encodeProjectFile(snapshot));
    } catch {
      /* quota: core recovery is still attempted */
    }
  }
  return snapshot;
}

function findSelected(project: StudioProject, clipId: string | null, trackId: string | null): { clip: StudioClip | null; track: StudioTrack | null } {
  if (clipId) {
    const found = locateClip(project, clipId);
    if (found) return { clip: found.clip, track: found.track };
  }
  const track = project.tracks.find((t) => t.id === trackId) ?? null;
  return { clip: null, track };
}

function firstUsableTrack(project: StudioProject, kind: StudioTrackKind): StudioTrack | null {
  return project.tracks.find((track) => track.kind === kind && !track.locked) ?? null;
}

function MediaThumb({ asset }: { asset: StudioAsset }) {
  const [thumb, setThumb] = useState<string | null>(asset.url && asset.kind === "image" ? asset.url : null);
  useEffect(() => {
    let live = true;
    if (asset.url && asset.kind === "image") {
      setThumb(asset.url);
      return;
    }
    void studioFrameCache
      .getOrLoad(asset, Math.min(asset.durationSec * 0.35, 2), 320, 1, (a, sec, width) => core.studio_frame(a, sec, width))
      .then((url) => {
        if (live) setThumb(url);
      });
    return () => {
      live = false;
    };
  }, [asset]);
  return (
    <span className={`studio-media-thumb kind-${asset.kind}`}>
      {thumb ? <img src={thumb} alt="" draggable={false} /> : <Icon name={asset.kind === "audio" ? "music" : asset.kind === "image" ? "image" : "film"} size={22} />}
      <span className="studio-media-kind"><Icon name={asset.kind === "audio" ? "music" : asset.kind === "image" ? "image" : "film"} size={10} /></span>
      {asset.durationSec > 0 && <span className="studio-media-duration num">{formatDuration(asset.durationSec)}</span>}
    </span>
  );
}

function RecoveryDialog({
  project,
  onRecover,
  onDiscard,
}: {
  project: StudioProject;
  onRecover: () => void;
  onDiscard: () => void;
}) {
  const { t } = useT();
  const clips = project.tracks.reduce((n, tr) => n + tr.clips.length, 0);
  return (
    <div className="studio-dialog-backdrop" role="presentation">
      <div className="studio-dialog studio-dialog-small" role="dialog" aria-modal="true" aria-labelledby="studio-recovery-title">
        <div className="studio-dialog-head">
          <span className="studio-dialog-icon"><Icon name="restore" size={18} /></span>
          <div>
            <h2 id="studio-recovery-title">{t("studio.recoveryTitle")}</h2>
            <p>{t("studio.recoveryBody")}</p>
          </div>
        </div>
        <div className="studio-recovery-card">
          <strong>{project.name}</strong>
          <span>{t("studio.projectStats", { tracks: project.tracks.length, clips, duration: `${projectDuration(project).toFixed(1)}s` })}</span>
          <span className="num">{new Date(project.updatedAt).toLocaleString()}</span>
        </div>
        <div className="studio-dialog-actions">
          <Button variant="ghost" onClick={onDiscard}>{t("studio.discardRecovery")}</Button>
          <Button variant="primary" icon="restore" onClick={onRecover}>{t("studio.recover")}</Button>
        </div>
      </div>
    </div>
  );
}

function ProjectDialog({
  open,
  currentId,
  onClose,
  onLoad,
  onNew,
  onDeleted,
  notify,
}: {
  open: boolean;
  currentId: string;
  onClose: () => void;
  onLoad: (project: StudioProject) => void;
  onNew: () => void;
  onDeleted: (id: string) => void;
  notify: (text: string, tone?: Notice["tone"]) => void;
}) {
  const { t, lang } = useT();
  const [items, setItems] = useState<StudioProjectSummary[]>([]);
  const [loading, setLoading] = useState(false);
  const [query, setQuery] = useState("");
  const [busyId, setBusyId] = useState<string | null>(null);
  const [pendingDeleteId, setPendingDeleteId] = useState<string | null>(null);
  const [deletingId, setDeletingId] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      setItems(await core.studio_project_list());
    } catch {
      notify(t("studio.importError"), "error");
    } finally {
      setLoading(false);
    }
  }, [notify, t]);

  useEffect(() => {
    if (open) {
      setQuery("");
      setPendingDeleteId(null);
      void refresh();
    }
  }, [open, refresh]);

  if (!open) return null;
  const filtered = items.filter((item) => item.name.toLowerCase().includes(query.trim().toLowerCase()));
  return (
    <div className="studio-dialog-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="studio-dialog studio-projects-dialog" role="dialog" aria-modal="true" aria-labelledby="studio-projects-title">
        <div className="studio-dialog-head">
          <span className="studio-dialog-icon"><Icon name="folder" size={18} /></span>
          <div>
            <h2 id="studio-projects-title">{t("studio.projectsTitle")}</h2>
            <p>{t("studio.projectsHint")}</p>
          </div>
          <button className="studio-dialog-close" aria-label={t("studio.close")} onClick={onClose}><Icon name="x" size={18} /></button>
        </div>
        <div className="studio-project-toolbar">
          <label className="studio-search">
            <Icon name="search" size={14} />
            <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("studio.searchProjects")} />
          </label>
          <Button variant="primary" icon="plus" onClick={onNew}>{t("studio.newProject")}</Button>
        </div>
        <div className="studio-project-list">
          {loading ? (
            <div className="studio-project-loading"><span className="spinner" /></div>
          ) : filtered.length === 0 ? (
            <Empty icon="folder" title={t("studio.noProjects")} hint={t("studio.projectsHint")} />
          ) : (
            filtered.map((item) => {
              const confirmDelete = pendingDeleteId === item.id;
              const deleting = deletingId === item.id;
              return (
                <article key={item.id} className={`studio-project-card ${item.id === currentId ? "is-current" : ""}`} data-studio-project-card={item.id}>
                  <div className="studio-project-card-icon"><Icon name="clips" size={20} /></div>
                  <div className="studio-project-card-info">
                    <strong>{item.name}</strong>
                    <span>{t("studio.projectStats", { tracks: item.trackCount, clips: item.clipCount, duration: formatBytes(item.sizeBytes) })}</span>
                    <em className="num">{new Date(item.updatedAt).toLocaleString(lang === "ko" ? "ko-KR" : "en-US")}</em>
                  </div>
                  {item.id === currentId && <span className="studio-chip studio-chip-accent">{t("studio.selected")}</span>}
                  {confirmDelete ? (
                    <div className="studio-project-delete-confirm" role="group" aria-label={t("studio.deleteProject")} data-studio-project-delete-confirm>
                      <span>{t("studio.deleteConfirm")}</span>
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={deleting}
                        autoFocus
                        onClick={() => setPendingDeleteId(null)}
                        data-studio-project-delete-cancel
                      >
                        {t("common.cancel")}
                      </Button>
                      <Button
                        size="sm"
                        variant="danger"
                        icon="trash"
                        loading={deleting}
                        onClick={() => {
                          setDeletingId(item.id);
                          void core
                            .studio_project_delete(item.id)
                            .then(() => {
                              setPendingDeleteId(null);
                              onDeleted(item.id);
                              notify(t("studio.toastDeleted"), "info");
                              void refresh();
                            })
                            .catch(() => notify(t("studio.importError"), "error"))
                            .finally(() => setDeletingId(null));
                        }}
                        data-studio-project-delete-commit
                      >
                        {t("common.delete")}
                      </Button>
                    </div>
                  ) : (
                    <div className="studio-project-card-actions">
                      <Button
                        size="sm"
                        variant="soft"
                        loading={busyId === item.id}
                        disabled={deletingId !== null}
                        onClick={() => {
                          setBusyId(item.id);
                          void core
                            .studio_project_load(item.id)
                            .then((project) => {
                              const decoded = decodeProjectValue(project);
                              if (!decoded.ok) throw new Error(decoded.code);
                              onLoad(decoded.project);
                              notify(t("studio.toastLoaded"), "success");
                            })
                            .catch(() => notify(t("studio.importError"), "error"))
                            .finally(() => setBusyId(null));
                        }}
                      >
                        {t("studio.openProject")}
                      </Button>
                      <button
                        className="studio-icon-btn danger"
                        title={t("studio.deleteProject")}
                        aria-label={t("studio.deleteProject")}
                        disabled={deletingId !== null}
                        onClick={() => setPendingDeleteId(item.id)}
                        data-studio-project-delete
                      >
                        <Icon name="trash" size={15} />
                      </button>
                    </div>
                  )}
                </article>
              );
            })
          )}
        </div>
        <div className="studio-dialog-footnote"><Icon name="info" size={13} /> {t("studio.deleteConfirm")}</div>
      </div>
    </div>
  );
}

function ExportDialog({
  open,
  project,
  presetId,
  onPresetChange,
  onClose,
  onShare,
  onBackToLibrary,
  notify,
}: {
  open: boolean;
  project: StudioProject;
  presetId: StudioExportPresetId;
  onPresetChange: (id: StudioExportPresetId) => void;
  onClose: () => void;
  onShare: (clip: StudioRenderResult["clip"]) => void;
  onBackToLibrary: () => void;
  notify: (text: string, tone?: Notice["tone"]) => void;
}) {
  const { t } = useT();
  const [codec, setCodec] = useState<StudioCodec>("h264");
  const [running, setRunning] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [activeRenderId, setActiveRenderId] = useState<string | null>(null);
  const [pct, setPct] = useState(0);
  const [result, setResult] = useState<StudioRenderResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const cancelRequested = useRef(false);
  const preset = EXPORT_PRESETS.find((p) => p.id === presetId) ?? EXPORT_PRESETS[0];

  useEffect(() => {
    if (!open) return;
    cancelRequested.current = false;
    setError(null);
    setResult(null);
    setPct(0);
    setRunning(false);
    setCancelling(false);
    setActiveRenderId(null);
  }, [open]);

  if (!open) return null;
  const clipCount = project.tracks.reduce((n, track) => n + track.clips.length, 0);
  const duration = projectDuration(project);
  const cap = preset.capMb === 0 ? null : preset.capMb;

  async function runExport(destinationMode: "local" | "library") {
    if (clipCount === 0 || duration < 0.1) {
      notify(t("studio.renderRequired"), "error");
      return;
    }
    let destination: string | null = null;
    if (destinationMode === "local") {
      if (isRealCore) {
        try {
          const { save } = await import("@tauri-apps/plugin-dialog");
          const chosen = await save({
            defaultPath: `${safeFileName(project.name)}-${preset.id}.mp4`,
            filters: [{ name: "MP4 video", extensions: ["mp4"] }],
          });
          if (!chosen) return;
          destination = Array.isArray(chosen) ? chosen[0] : chosen;
        } catch {
          notify(t("studio.renderError"), "error");
          return;
        }
      } else {
        destination = `/mock/exports/${safeFileName(project.name)}-${preset.id}.mp4`;
      }
    }
    const renderId = uid("render");
    cancelRequested.current = false;
    setActiveRenderId(renderId);
    setRunning(true);
    setCancelling(false);
    setPct(0);
    setResult(null);
    setError(null);
    try {
      const request = presetToRenderRequest(project, presetId, codec, destination);
      const rendered = await core.studio_render(
        request,
        (value) => setPct(clamp(Math.round(value), 0, 100)),
        destination,
        renderId,
      );
      setPct(100);
      setResult(rendered);
      if (rendered.simulated) notify(t("studio.renderDemo"), "info");
      else notify(t(rendered.clip ? "studio.toastRenderLibrary" : "studio.toastRenderLocal"), "success");
    } catch (e) {
      const message = errText(e);
      if (cancelRequested.current || message === "render cancelled") {
        setResult(null);
        setError(null);
        notify(t("studio.renderCancelled"), "info");
      } else {
        setError(message || t("studio.renderError"));
      }
    } finally {
      cancelRequested.current = false;
      setRunning(false);
      setCancelling(false);
      setActiveRenderId(null);
    }
  }

  async function cancelExport() {
    if (!running || cancelling || !activeRenderId) return;
    cancelRequested.current = true;
    setCancelling(true);
    try {
      await core.studio_render_cancel(activeRenderId);
    } catch {
      cancelRequested.current = false;
      setCancelling(false);
      notify(t("studio.renderCancelFailed"), "error");
    }
  }

  const presetKeys: Record<StudioExportPresetId, { name: string; desc: string }> = {
    local: { name: "presetLocal", desc: "presetLocalDesc" },
    "youtube-1080p60": { name: "presetYouTube1080", desc: "presetYouTube1080Desc" },
    "youtube-4k60": { name: "presetYouTube4K", desc: "presetYouTube4KDesc" },
    "shorts-9x16": { name: "presetShorts", desc: "presetShortsDesc" },
    "discord-8mb": { name: "presetDiscord8", desc: "presetDiscord8Desc" },
    "discord-25mb": { name: "presetDiscord25", desc: "presetDiscord25Desc" },
    "clip-sns": { name: "presetClipSns", desc: "presetClipSnsDesc" },
  };

  return (
    <div className="studio-dialog-backdrop" onMouseDown={(e) => e.target === e.currentTarget && !running && onClose()}>
      <div className="studio-dialog studio-export-dialog" role="dialog" aria-modal="true" aria-labelledby="studio-export-title">
        <div className="studio-dialog-head">
          <span className="studio-dialog-icon"><Icon name="upload" size={18} /></span>
          <div>
            <h2 id="studio-export-title">{t("studio.exportTitle")}</h2>
            <p>{t("studio.exportHint")}</p>
          </div>
          <button className="studio-dialog-close" aria-label={t("studio.closeExport")} disabled={running} onClick={onClose}><Icon name="x" size={18} /></button>
        </div>

        {result ? (
          <div className="studio-export-result">
            <div className={`studio-export-success ${result.simulated ? "is-demo" : ""}`}>
              <span className="studio-export-success-icon"><Icon name={result.simulated ? "info" : "check"} size={24} /></span>
              <div>
                <strong>{result.simulated ? t("studio.renderDemo") : t("studio.renderComplete")}</strong>
                <span>{result.width}×{result.height} · {result.fps}fps · {result.codec.toUpperCase()} · {formatBytes(result.sizeBytes)}</span>
              </div>
            </div>
            <div className="studio-result-grid">
              <div><span>{t("studio.encoder")}</span><strong className="num">{result.encoder}{result.gpu ? " · GPU" : ""}</strong></div>
              <div><span>{t("studio.passes")}</span><strong className="num">{result.passes}-pass</strong></div>
              <div><span>{t("studio.duration")}</span><strong className="num">{result.durationSec.toFixed(2)}s</strong></div>
              <div><span>{t("studio.fileSize")}</span><strong className="num">{formatBytes(result.sizeBytes)}</strong></div>
            </div>
            {result.outputPath && (
              <div className="studio-output-path">
                <span>{t("studio.outputPath")}</span>
                <code>{result.outputPath}</code>
              </div>
            )}
            <div className="studio-dialog-actions">
              <Button variant="ghost" onClick={onClose}>{t("studio.closeExport")}</Button>
              {result.clip && (
                <Button variant="soft" icon="clips" onClick={onBackToLibrary}>{t("studio.openLibrary")}</Button>
              )}
              {result.clip && (
                <Button variant="primary" icon="globe" onClick={() => onShare(result.clip)}>{t("studio.shareRendered")}</Button>
              )}
            </div>
          </div>
        ) : (
          <>
            <div className="studio-export-split">
            <div className="studio-export-presets" role="radiogroup" aria-label={t("studio.exportTitle")}>
              {EXPORT_PRESETS.map((item) => (
                <button
                  key={item.id}
                  role="radio"
                  aria-checked={presetId === item.id}
                  className={`studio-export-preset ${presetId === item.id ? "is-active" : ""}`}
                  disabled={running}
                  onClick={() => {
                    onPresetChange(item.id);
                    setCodec(item.codec);
                  }}
                >
                  <span className="studio-export-preset-icon"><Icon name={PRESET_ICON[item.id]} size={17} /></span>
                  <span>
                    <strong>{t(`studio.${presetKeys[item.id].name}`)}</strong>
                    <em>{t(`studio.${presetKeys[item.id].desc}`)}</em>
                  </span>
                  {presetId === item.id && <Icon name="check" size={16} />}
                </button>
              ))}
            </div>

            <div className="studio-export-config">
              <label className="studio-mini-field">
                <span>{t("studio.codec")}</span>
                <select className="input" value={codec} disabled={running} onChange={(e) => setCodec(e.target.value as StudioCodec)}>
                  <option value="h264">{t("studio.codecH264")}</option>
                  <option value="hevc">{t("studio.codecHEVC")}</option>
                  <option value="av1">{t("studio.codecAV1")}</option>
                </select>
              </label>
              <div className="studio-export-facts">
                <div><span>{t("studio.resolution")}</span><strong className="num">{preset.width}×{preset.height}</strong></div>
                <div><span>{t("studio.fps")}</span><strong className="num">{preset.fps} fps</strong></div>
                <div><span>{t("studio.bitrate")}</span><strong className="num">{preset.bitrateKbps} kbps</strong></div>
                <div><span>{t("studio.sizeLimit")}</span><strong className="num">{cap ? `${cap} MB` : t("studio.unlimited")}</strong></div>
              </div>
              <div className="studio-export-features">
                <span><Icon name="zap" size={12} /> {t("studio.gpuFirst")}</span>
                <span><Icon name="cpu" size={12} /> {t("studio.lowPriority")}</span>
                {cap && <span><Icon name="refresh" size={12} /> {t("studio.twoPass")} · {cap} MB</span>}
                <span><Icon name="clips" size={12} /> {t("studio.projectStats", { tracks: project.tracks.length, clips: clipCount, duration: `${duration.toFixed(1)}s` })}</span>
              </div>
            </div>
            </div>

            {running ? (
              <div className="studio-render-running" aria-live="polite">
                <div className="studio-render-running-head">
                  <span><span className="spinner" /> {t("studio.rendering")}</span>
                  <strong className="num">{pct}%</strong>
                </div>
                <ProgressBar pct={pct} />
                <p>{cancelling ? t("studio.renderCancelling") : pct === 0 ? t("studio.renderPreparing") : t("studio.renderProgress", { pct })}</p>
              </div>
            ) : error ? (
              <div className="studio-render-error" role="alert">
                <Icon name="info" size={16} />
                <div><strong>{t("studio.renderError")}</strong><span>{error}</span></div>
              </div>
            ) : null}

            <div className="studio-dialog-actions studio-export-actions">
              {running ? (
                <Button variant="ghost" icon="x" loading={cancelling} disabled={cancelling} onClick={() => void cancelExport()}>{t("studio.renderCancel")}</Button>
              ) : (
                <Button variant="ghost" onClick={onClose}>{t("studio.cancel")}</Button>
              )}
              <span className="studio-action-spacer" />
              {preset.target === "sns" ? (
                <>
                  <Button variant="soft" icon="folder" disabled={running} onClick={() => void runExport("local")}>{t("studio.exportLocalFile")}</Button>
                  <Button variant="primary" icon="globe" loading={running} onClick={() => void runExport("library")}>{t("studio.exportAndShare")}</Button>
                </>
              ) : (
                <>
                  <Button variant="soft" icon="clips" disabled={running} onClick={() => void runExport("library")}>{t("studio.exportToLibrary")}</Button>
                  <Button variant="primary" icon="upload" loading={running} onClick={() => void runExport("local")}>{t("studio.exportLocalFile")}</Button>
                </>
              )}
            </div>
          </>
        )}
      </div>
    </div>
  );
}

export function ClipStudio({
  clip,
  close,
  refresh,
  onShare,
  replayHandoff,
}: {
  clip: Clip;
  close: () => void;
  refresh: () => void;
  onShare?: (clip: Clip) => void;
  replayHandoff?: ReplayStudioHandoff | null;
}) {
  const { t, lang } = useT();
  const { setScreen } = useStore();
  const initial = useMemo(
    () =>
      initialProjectFor(clip, replayHandoff, {
        firstPerson: t("replay.camFirstPerson"),
        thirdPerson: t("replay.camThirdPerson"),
      }),
    [clip, replayHandoff, t],
  );
  const [history, setHistory] = useState<HistoryState>(() => createHistory(initial) as HistoryState);
  const project = history.present;
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const [autosaveAt, setAutosaveAt] = useState<Date | null>(null);
  const [selectedClipId, setSelectedClipId] = useState<string | null>(() => initial.tracks[0]?.clips[0]?.id ?? null);
  const [selectedTrackId, setSelectedTrackId] = useState<string | null>(() => initial.tracks[0]?.id ?? null);
  /* The transport clock lives outside React state: 60 Hz playhead ticks only
   * wake the small subscribers (ruler, playhead line, preview stage), never the
   * 64-track timeline, media bin or inspector. */
  const playheadClockRef = useRef<PlayheadClock | null>(null);
  if (!playheadClockRef.current) playheadClockRef.current = createPlayheadClock(0);
  const playheadClock = playheadClockRef.current;
  const recoveryQueueRef = useRef<RecoveryQueue<StudioProject> | null>(null);
  if (!recoveryQueueRef.current) {
    recoveryQueueRef.current = createRecoveryQueue(
      (snapshot) => core.studio_recovery_save(snapshot),
      () => core.studio_recovery_clear(),
    );
  }
  const recoveryQueue = recoveryQueueRef.current;
  const [playing, setPlaying] = useState(false);
  const [shuttleRate, setShuttleRate] = useState(0);
  const [previewScale, setPreviewScale] = useState<1 | 0.5 | 0.25>(1);
  const [pps, setPps] = useState(44);
  const [assetUrls, setAssetUrls] = useState<Record<string, string>>({});
  const [proxies, setProxies] = useState<Record<string, StudioProxy>>({});
  const [dropActive, setDropActive] = useState(false);
  const [importing, setImporting] = useState(false);
  const [projectsOpen, setProjectsOpen] = useState(false);
  const [tutorialOpen, setTutorialOpen] = useState(false);
  const [binTab, setBinTab] = useState<StudioBinTab>("media");
  const [exportOpen, setExportOpen] = useState(false);
  const [exportPresetId, setExportPresetId] = useState<StudioExportPresetId>("youtube-1080p60");
  const [recovery, setRecovery] = useState<RecoveryCandidate | null>(null);
  const [notices, setNotices] = useState<Notice[]>([]);
  const noticeId = useRef(0);
  const projectRef = useRef(project);
  const playheadRef = useRef(0);
  const dirtyRef = useRef(dirty);
  /* Ids removed through the project dialog. A late autosave flush, a queued
   * recovery write, or an in-flight save must never recreate a deleted id. */
  const deletedProjectIdsRef = useRef<Set<string>>(new Set());
  /* Bumped by every document mutation so an in-flight save can tell whether
   * the editor still holds the exact snapshot it started from. */
  const revisionRef = useRef(0);
  /* Mirrors the history so undo/redo can tell a real step from a stack edge
   * without closing over a stale render. */
  const historyRef = useRef(history);
  const actionsRef = useRef({} as Record<string, (...args: never[]) => unknown>);
  projectRef.current = project;
  dirtyRef.current = dirty;
  historyRef.current = history;

  const notify = useCallback((text: string, tone: Notice["tone"] = "info") => {
    const id = ++noticeId.current;
    setNotices((prev) => [...prev.slice(-3), { id, tone, text }]);
    window.setTimeout(() => setNotices((prev) => prev.filter((n) => n.id !== id)), 4200);
  }, []);
  const handoffNotified = useRef(false);
  useEffect(() => {
    if (!replayHandoff || handoffNotified.current) return;
    handoffNotified.current = true;
    const count = replayHandoff.markers.length;
    notify(
      replayHandoff.item.kind === "video"
        ? t("replay.studioHandoffVideo")
        : t("replay.studioHandoffRecording", { n: count }),
      "success",
    );
  }, [notify, replayHandoff, t]);

  const flags = historyFlags(history);
  const totalDuration = useMemo(() => Math.max(1, projectDuration(project)), [project]);
  const selected = useMemo(
    () => findSelected(project, selectedClipId, selectedTrackId),
    [project, selectedClipId, selectedTrackId],
  );
  const assets = useMemo(
    () => Object.fromEntries(project.assets.map((asset) => [asset.id, asset])) as Record<string, StudioAsset>,
    [project.assets],
  );
  const clips = useMemo(() => project.tracks.reduce((n, track) => n + track.clips.length, 0), [project.tracks]);

  const apply = useCallback((updater: StudioProject | ((current: StudioProject) => StudioProject)) => {
    setHistory((current) => {
      const next = typeof updater === "function" ? updater(current.present) : updater;
      if (next === current.present) return current;
      return commitHistory(current, next) as HistoryState;
    });
  }, []);

  const mutate = useCallback(
    (updater: StudioProject | ((current: StudioProject) => StudioProject)) => {
      /* Effect/keyframe mutators hand the same project back for a rejected or
       * unchanged edit (locked track, non-finite value, same preset/setting).
       * Nothing reaches the history in that case, so Undo could never revert
       * the "unsaved" flag: leave the revision, dirty and autosave stamp alone. */
      if (typeof updater !== "function" && updater === projectRef.current) return;
      apply(updater);
      revisionRef.current += 1;
      setDirty(true);
      /* A fresh edit invalidates the previous autosave timestamp, so the
       * header cannot claim "autosaved" for text that changed after it. */
      setAutosaveAt(null);
    },
    [apply],
  );

  const replaceProject = useCallback((next: StudioProject, markDirty = false) => {
    revisionRef.current += 1;
    setHistory(createHistory(next) as HistoryState);
    setSelectedClipId(null);
    setSelectedTrackId(null);
    playheadRef.current = 0;
    playheadClock.set(0);
    setPlaying(false);
    setShuttleRate(0);
    setAutosaveAt(null);
    setDirty(markDirty);
  }, [playheadClock]);

  const seek = useCallback(
    (time: number) => {
      // Ruler/playhead scrubbing runs over the visible lane, not the content
      // end: clamping to projectDuration() snapped every click past the last
      // clip back to it and froze the playhead at 0 on an empty project.
      const next = clampPlayhead(projectRef.current, time);
      playheadRef.current = next;
      playheadClock.set(next);
    },
    [playheadClock],
  );

  /* Every import path (native drop, OS picker, browser input/drop) returns the
   * valid assets plus per-file rejects. One 0-byte/corrupt/unsupported file
   * must not hide the valid files that came with it, and must never be silent. */
  const applyImport = useCallback(
    (result: StudioMediaImportResult) => {
      const { assets: next, rejected } = result;
      if (next.length) {
        mutate((current) => {
          const existing = new Set(current.assets.map((a) => a.path));
          const fresh = next.filter((a) => !existing.has(a.path));
          if (!fresh.length) return current;
          return { ...current, assets: [...current.assets, ...fresh], updatedAt: nowIso() };
        });
      }
      if (next.length && rejected.length) {
        notify(t("studio.importedSkippedFmt", { n: next.length, skipped: rejected.length }), "info");
      } else if (next.length) {
        notify(t("studio.importedFmt", { n: next.length }), "success");
      } else if (rejected.length) {
        notify(t("studio.importRejectedFmt", { n: rejected.length }), "error");
      }
    },
    [mutate, notify, t],
  );

  /* playback loop: rAF advances the editor clock, J/K/L sets direction + rate */
  useEffect(() => {
    if (!playing) return;
    let frame = 0;
    let last = performance.now();
    const tick = (now: number) => {
      /* rAF timestamps are frame-start times and can predate the performance.now()
       * captured on commit; clamp so the first tick never rewinds the transport. */
      const dt = Math.min(0.1, Math.max(0, (now - last) / 1000));
      last = now;
      const rate = shuttleRate === 0 ? 1 : shuttleRate;
      const total = Math.max(0.1, projectDuration(projectRef.current));
      const step = advancePlayhead(playheadRef.current, dt, rate, total);
      playheadRef.current = step.time;
      playheadClock.set(step.time);
      if (!step.playing) setPlaying(false);
      if (step.playing) frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [playing, shuttleRate, playheadClock]);

  const togglePlay = useCallback(() => {
    /* keep every state update at the top level: queueing setShuttleRate inside
     * the setPlaying updater loses the playing transition in production React. */
    if (playing) {
      setPlaying(false);
      return;
    }
    if (playheadRef.current >= projectDuration(projectRef.current) - 0.02) {
      playheadRef.current = 0;
      playheadClock.set(0);
    }
    if (shuttleRate <= 0) setShuttleRate(1);
    setPlaying(true);
  }, [playing, shuttleRate, playheadClock]);

  const shuttle = useCallback((direction: -1 | 0 | 1) => {
    if (direction === 0) {
      setPlaying(false);
      setShuttleRate(0);
      return;
    }
    setShuttleRate((current) => {
      const same = Math.sign(current) === direction;
      const speed = same ? Math.min(4, Math.max(1, Math.abs(current)) * 2) : 1;
      return direction * speed;
    });
    setPlaying(true);
  }, []);

  const stopTransport = useCallback(() => {
    setPlaying(false);
    setShuttleRate(0);
    seek(0);
  }, [seek]);

  const stepFrame = useCallback(
    (delta: number) => {
      setPlaying(false);
      setShuttleRate(0);
      seek(playheadRef.current + delta);
    },
    [seek],
  );

  /* resolve imported/clip media preview URLs once per asset */
  useEffect(() => {
    let live = true;
    for (const asset of project.assets) {
      if (assetUrls[asset.id]) continue;
      void resolveAssetPreview(asset).then((url) => {
        if (live && url) setAssetUrls((prev) => (prev[asset.id] ? prev : { ...prev, [asset.id]: url }));
      });
    }
    return () => {
      live = false;
    };
  }, [project.assets, assetUrls]);

  /* automatic 480p/720p proxy only for video clips touching the playhead */
  const computeActiveVideoKey = useCallback(() => {
    const ids = new Set<string>();
    for (const item of visualClipsAt(project, playheadClock.get())) {
      if (item.clip.kind !== "media" || !item.clip.assetId) continue;
      const asset = assets[item.clip.assetId];
      if (asset?.kind === "video") ids.add(asset.id);
    }
    return [...ids].sort().join("|");
  }, [project, assets, playheadClock]);

  const [activeVideoKey, setActiveVideoKey] = useState(() => computeActiveVideoKey());

  useEffect(() => {
    let lastKey = computeActiveVideoKey();
    setActiveVideoKey(lastKey);
    return playheadClock.subscribe(() => {
      const nextKey = computeActiveVideoKey();
      if (nextKey === lastKey) return;
      lastKey = nextKey;
      setActiveVideoKey(nextKey);
    });
  }, [computeActiveVideoKey, playheadClock]);

  useEffect(() => {
    if (!activeVideoKey) return;
    let live = true;
    for (const id of activeVideoKey.split("|")) {
      const asset = assets[id];
      if (!asset) continue;
      const height = chooseProxyHeight(asset, project.lowSpec, previewScale);
      const key = `${asset.id}:${height}`;
      if (proxies[key]) continue;
      void core
        .studio_proxy(asset, height)
        .then((proxy) => {
          if (live) setProxies((prev) => (prev[key] ? prev : { ...prev, [key]: proxy }));
        })
        .catch(() => {});
    }
    return () => {
      live = false;
    };
  }, [activeVideoKey, assets, project.lowSpec, previewScale, proxies]);

  const previewAssetUrls = useMemo(() => {
    const merged = { ...assetUrls };
    for (const [key, proxy] of Object.entries(proxies)) {
      if (!proxy.url) continue;
      const assetId = key.split(":")[0];
      const asset = assets[assetId];
      if (!asset) continue;
      const height = chooseProxyHeight(asset, project.lowSpec, previewScale);
      if (key === `${assetId}:${height}`) merged[assetId] = proxy.url;
    }
    return merged;
  }, [assetUrls, proxies, assets, project.lowSpec, previewScale]);

  const proxyLabel = useMemo(() => {
    const firstId = activeVideoKey.split("|")[0];
    const asset = assets[firstId];
    const height = asset ? chooseProxyHeight(asset, project.lowSpec, previewScale) : project.lowSpec ? 480 : 720;
    return t(height === 480 ? "studio.proxy480" : "studio.proxy720");
  }, [activeVideoKey, assets, project.lowSpec, previewScale, t]);

  /* recovery probe: core slot first, then validated local .fmproj drafts */
  useEffect(() => {
    if (isStressStudioFixture()) return;
    let live = true;
    const offer = (saved: unknown) => {
      if (!live) return;
      /* Drop drafts that can never be offered again (corrupt, empty, or past
       * the 7-day window) so they cannot slowly consume the storage quota. */
      const { live: drafts, deadKeys } = pruneDeadDrafts(readStudioDraftEntries());
      for (const key of deadKeys) {
        try {
          localStorage.removeItem(key);
        } catch {
          /* storage denied: the dead draft simply stays put */
        }
      }
      const candidate = pickRecoveryCandidate(saved, drafts);
      if (!candidate) return;
      /* The store may already hold a revision at least as new as this snapshot
       * (a save finished but its recovery clear was interrupted). Only pay for
       * the project list when a candidate is actually on the table. */
      void core
        .studio_project_list()
        .then((summaries) => {
          if (!live) return;
          const stamps: Record<string, string> = {};
          for (const summary of summaries) stamps[summary.id] = summary.updatedAt;
          const { live: freshDrafts, deadKeys: supersededKeys } = pruneDeadDrafts(
            drafts,
            Date.now(),
            RECOVERY_MAX_AGE_MS,
            stamps,
          );
          for (const key of supersededKeys) {
            try {
              localStorage.removeItem(key);
            } catch {
              /* storage denied: the superseded draft simply stays put */
            }
          }
          const fresh = pickRecoveryCandidate(saved, freshDrafts, Date.now(), RECOVERY_MAX_AGE_MS, stamps);
          if (fresh) setRecovery(fresh);
        })
        .catch(() => {
          if (live) setRecovery(candidate);
        });
    };
    void core
      .studio_recovery_load()
      .then((saved) => offer(saved))
      .catch(() => offer(null));
    return () => {
      live = false;
    };
  }, []);

  /* autosave into both the local .fmproj draft and the core recovery slot */
  useEffect(() => {
    if (isStressStudioFixture() || !dirty || deletedProjectIdsRef.current.has(project.id)) return;
    const timer = window.setTimeout(() => {
      if (deletedProjectIdsRef.current.has(project.id)) return;
      const snapshot = writeRecoveryDraft(project);
      if (!snapshot) return;
      void recoveryQueue
        .save(snapshot)
        .then(() => {
          /* A queued save from another project must not stamp the header, and
           * a project deleted while the write was queued must not get one. */
          if (!deletedProjectIdsRef.current.has(snapshot.id) && projectRef.current.id === snapshot.id) {
            setAutosaveAt(new Date());
          }
        })
        .catch(() => {});
    }, 1200);
    return () => window.clearTimeout(timer);
  }, [project, dirty, recoveryQueue]);

  useEffect(
    () => () => {
      if (isStressStudioFixture() || !dirtyRef.current) return;
      const current = projectRef.current;
      if (deletedProjectIdsRef.current.has(current.id)) return;
      const snapshot = writeRecoveryDraft(current);
      if (snapshot) void recoveryQueue.save(snapshot).catch(() => {});
    },
    [recoveryQueue],
  );

  /* Window close/lifecycle flush: React cleanup does not run when the webview
   * document is torn down, so persist the in-memory snapshot synchronously to
   * the local `.fmproj` draft slot (and queue the core slot) before unload
   * instead of losing the edits that are still inside the autosave debounce. */
  useEffect(() => {
    const flush = () => {
      if (isStressStudioFixture() || !dirtyRef.current) return;
      const current = projectRef.current;
      if (deletedProjectIdsRef.current.has(current.id)) return;
      const snapshot = writeRecoveryDraft(current);
      if (snapshot) void recoveryQueue.save(snapshot).catch(() => {});
    };
    window.addEventListener("pagehide", flush);
    window.addEventListener("beforeunload", flush);
    return () => {
      window.removeEventListener("pagehide", flush);
      window.removeEventListener("beforeunload", flush);
    };
  }, [recoveryQueue]);

  /* native Tauri file drops (browser drops go through the Media Bin handler) */
  useEffect(() => {
    if (!isRealCore) return;
    let unlisten: (() => void) | null = null;
    let live = true;
    void import("@tauri-apps/api/webview")
      .then(({ getCurrentWebview }) =>
        getCurrentWebview().onDragDropEvent((event) => {
          if (event.payload.type === "enter" || event.payload.type === "over") setDropActive(true);
          else if (event.payload.type === "leave") setDropActive(false);
          else if (event.payload.type === "drop") {
            setDropActive(false);
            const paths = event.payload.paths.filter((p) => !p.startsWith("http"));
            if (!paths.length) return;
            setImporting(true);
            void importNativePaths(paths)
              .then((result) => applyImport(result))
              .catch(() => notify(t("studio.importError"), "error"))
              .finally(() => setImporting(false));
          }
        }),
      )
      .then((stop) => {
        if (live) unlisten = stop;
        else stop();
      })
      .catch(() => {});
    return () => {
      live = false;
      unlisten?.();
    };
  }, [applyImport, notify, t]);

  /* project list / recovery / save actions */
  const saveProject = useCallback(async () => {
    /* The editor may still be one render behind a just-deleted project; never
     * let a stale Save click put the deleted id back into the store. */
    if (deletedProjectIdsRef.current.has(projectRef.current.id)) return;
    setSaving(true);
    const startedAtRevision = revisionRef.current;
    try {
      const decoded = decodeProjectValue({ ...projectRef.current, updatedAt: nowIso() });
      if (!decoded.ok) throw new Error(decoded.code);
      const saved = decoded.project;
      await core.studio_project_save(saved);
      if (deletedProjectIdsRef.current.has(saved.id)) {
        /* The project was deleted while this save IPC was in flight. The
         * backend upsert resurrected the deleted id, so remove it again and
         * leave the editor's replacement project alone. */
        await core.studio_project_delete(saved.id).catch(() => {});
        return;
      }
      /* Edits that landed while the IPC was in flight are not part of `saved`:
       * keep the newer document, its dirty flag and its recovery slots instead
       * of overwriting history and clearing recovery with the stale snapshot. */
      if (revisionRef.current === startedAtRevision) {
        setHistory((current) => ({ ...current, present: saved }) as HistoryState);
        await recoveryQueue.clear().catch(() => {});
        try {
          localStorage.removeItem(`pinion.studio.draft.${saved.id}`);
        } catch {
          /* ignore */
        }
        setDirty(false);
      }
      notify(t("studio.toastSaved"), "success");
    } catch {
      notify(t("studio.saveError"), "error");
    } finally {
      setSaving(false);
    }
  }, [notify, recoveryQueue, t]);

  const preserveDirtyProject = useCallback(() => {
    if (isStressStudioFixture() || !dirtyRef.current) return;
    const current = projectRef.current;
    if (deletedProjectIdsRef.current.has(current.id)) return;
    const snapshot = writeRecoveryDraft(current);
    if (snapshot) void recoveryQueue.save(snapshot).catch(() => {});
  }, [recoveryQueue]);

  const newBlankProject = useCallback(() => {
    preserveDirtyProject();
    const blank = createBlankProject(t("studio.untitledProject"));
    replaceProject(blank, false);
    setProjectsOpen(false);
    notify(t("studio.toastProjectCreated"), "success");
  }, [t, notify, preserveDirtyProject, replaceProject]);

  const loadProject = useCallback(
    (loaded: StudioProject) => {
      preserveDirtyProject();
      replaceProject(normalizeProject(loaded), false);
      setProjectsOpen(false);
    },
    [preserveDirtyProject, replaceProject],
  );

  const recoverDraft = useCallback(() => {
    if (!recovery) return;
    /* The recovered snapshot has not been committed to the project store yet:
     * keep the document dirty so autosave/unmount re-arm the local draft and
     * core recovery slot instead of clearing them and losing the restored work
     * if the app closes before an explicit save. */
    replaceProject(normalizeProject(recovery.project), true);
    setRecovery(null);
    void recoveryQueue.clear().catch(() => {});
    for (const key of [recovery.draftKey, `pinion.studio.draft.${recovery.project.id}`]) {
      if (!key) continue;
      try {
        localStorage.removeItem(key);
      } catch {
        /* ignore */
      }
    }
    notify(t("studio.recoveryRestored"), "success");
  }, [notify, recovery, recoveryQueue, replaceProject]);

  /* Deleting a project must also forget its autosaved copies: otherwise the
   * next launch would offer the deleted project straight back as a recovery.
   * When the deleted project is the one open in the editor, detach the editor
   * from that id by switching to a clean blank project so dirty, autosave and
   * a later save all target a fresh id instead of resurrecting the deleted
   * one (or rewriting its draft/recovery slot after the purge). */
  const forgetDeletedProject = useCallback(
    (id: string) => {
      deletedProjectIdsRef.current.add(id);
      try {
        localStorage.removeItem(`pinion.studio.draft.${id}`);
      } catch {
        /* storage unavailable: nothing local to purge */
      }
      setRecovery((current) => (current && current.project.id === id ? null : current));
      if (projectRef.current.id === id) {
        const blank = createBlankProject(t("studio.untitledProject"));
        /* Keep the refs in sync before the next render: unmount, pagehide and
         * Save handlers can run in between and must not see the deleted id. */
        projectRef.current = blank;
        dirtyRef.current = false;
        replaceProject(blank, false);
      }
      /* Wait for already-queued writes before reading the slot, otherwise a
       * pending autosave for this id could land after the purge and recreate
       * the recovery slot. Other projects' slots are left untouched. */
      void recoveryQueue
        .idle()
        .then(() => core.studio_recovery_load())
        .then((slot) => {
          if (slot && slot.id === id) return recoveryQueue.clear();
          return undefined;
        })
        .catch(() => {});
    },
    [t, recoveryQueue, replaceProject],
  );

  const discardRecovery = useCallback(() => {
    if (!recovery) return;
    const projectId = recovery.project.id;
    setRecovery(null);
    /* Only the rejected snapshot is discarded: other projects' drafts and a
     * core slot that belongs to another project stay recoverable. */
    for (const key of [recovery.draftKey, `pinion.studio.draft.${projectId}`]) {
      if (!key) continue;
      try {
        localStorage.removeItem(key);
      } catch {
        /* storage denied: nothing local to purge */
      }
    }
    void core
      .studio_recovery_load()
      .then((slot) => {
        if (slot && slot.id === projectId) return recoveryQueue.clear().then(() => null);
        return slot;
      })
      .then((slot) => {
        /* The rejected snapshot is gone: offer the next valid candidate now
         * instead of leaving another project's recovery unshown until the
         * next launch. */
        const { live } = pruneDeadDrafts(readStudioDraftEntries());
        const candidate = pickRecoveryCandidate(slot, live);
        if (!candidate) return;
        /* Same gate as the mount probe: a draft a newer saved revision
         * supersedes (a save that finished before its recovery clear) must not
         * be re-offered just because a different snapshot was discarded first. */
        return core
          .studio_project_list()
          .then((summaries) => {
            const stamps: Record<string, string> = {};
            for (const summary of summaries) stamps[summary.id] = summary.updatedAt;
            const { live: freshDrafts, deadKeys: staleKeys } = pruneDeadDrafts(
              live,
              Date.now(),
              RECOVERY_MAX_AGE_MS,
              stamps,
            );
            for (const key of staleKeys) {
              try {
                localStorage.removeItem(key);
              } catch {
                /* storage denied: the superseded draft simply stays put */
              }
            }
            const next = pickRecoveryCandidate(
              slot,
              freshDrafts,
              Date.now(),
              RECOVERY_MAX_AGE_MS,
              stamps,
            );
            if (next) setRecovery(next);
          })
          .catch(() => setRecovery(candidate));
      })
      .catch(() => {});
  }, [recovery, recoveryQueue]);

  const undo = useCallback(() => {
    /* Ctrl+Z at the start of the stack changes nothing: marking a clean
     * document dirty here would re-arm autosave and offer a recovery draft for
     * a project that was never edited. */
    if (!historyFlags(historyRef.current).canUndo) return;
    revisionRef.current += 1;
    setHistory((current) => undoHistory(current) as HistoryState);
    setDirty(true);
    setAutosaveAt(null);
  }, []);

  const redo = useCallback(() => {
    if (!historyFlags(historyRef.current).canRedo) return;
    revisionRef.current += 1;
    setHistory((current) => redoHistory(current) as HistoryState);
    setDirty(true);
    setAutosaveAt(null);
  }, []);

  /* media import + media-bin drops */
  const importMedia = useCallback(async () => {
    setImporting(true);
    try {
      applyImport(await importFromPicker());
    } catch {
      notify(t("studio.importError"), "error");
    } finally {
      setImporting(false);
    }
  }, [applyImport, notify, t]);

  const onMediaDrop = useCallback(
    async (event: ReactDragEvent) => {
      event.preventDefault();
      setDropActive(false);
      if (event.dataTransfer.files?.length && !isRealCore) {
        setImporting(true);
        try {
          applyImport(await importBrowserFiles([...event.dataTransfer.files]));
        } catch {
          notify(t("studio.importError"), "error");
        } finally {
          setImporting(false);
        }
      }
    },
    [applyImport, notify, t],
  );

  /* timeline mutation handlers */
  const stopPlayback = useCallback(() => {
    setPlaying(false);
    setShuttleRate(0);
  }, []);

  const selectClip = useCallback((clipId: string, trackId: string) => {
    setSelectedClipId(clipId);
    setSelectedTrackId(trackId);
  }, []);

  const selectTrack = useCallback((trackId: string) => setSelectedTrackId(trackId), []);
  const clearSelection = useCallback(() => setSelectedClipId(null), []);

  const addAssetToTimeline = useCallback(
    (assetId: string, trackId?: string, at?: number) => {
      const current = projectRef.current;
      const asset = current.assets.find((a) => a.id === assetId);
      if (!asset) return;
      let working = cloneProject(current);
      let target = trackId ? working.tracks.find((tr) => tr.id === trackId) : null;
      const compatible = (tr: StudioTrack) => {
        if (tr.locked) return false;
        if (asset.kind === "audio") return tr.kind === "audio";
        return tr.kind === "video" || tr.kind === "overlay";
      };
      if (target && !compatible(target)) return;
      if (!target) {
        target = working.tracks.find(compatible) ?? null;
        if (!target) {
          const kind: StudioTrackKind = asset.kind === "audio" ? "audio" : "video";
          working = addTrack(working, kind);
          target = working.tracks.find((tr) => tr.kind === kind && !tr.locked) ?? null;
        }
      }
      if (!target) return;
      const sourceAt = at ?? playheadRef.current;
      const snapped = snapTime(working, sourceAt, working.snap ? 8 / pps : 0, playheadRef.current);
      const created = mediaClipFromAsset(asset, target.kind, Math.max(0, snapped.time));
      created.name = asset.name.replace(/\.[^.]+$/, "") || asset.name;
      const next = addClip(working, target.id, created);
      mutate(next);
      setSelectedClipId(created.id);
      setSelectedTrackId(target.id);
      notify(t("studio.toastClipAdded"), "success");
    },
    [mutate, notify, pps, t],
  );

  const addTextAt = useCallback(() => {
    const current = projectRef.current;
    let working = cloneProject(current);
    let target = working.tracks.find((tr) => tr.kind === "text" && !tr.locked);
    if (!target) {
      working = addTrack(working, "text");
      target = working.tracks.find((tr) => tr.kind === "text" && !tr.locked);
    }
    if (!target) return;
    const created = makeTextClip(playheadRef.current);
    const next = addClip(working, target.id, created);
    mutate(next);
    selectClip(created.id, target.id);
  }, [mutate, selectClip]);

  const addStickerAt = useCallback(() => {
    const current = projectRef.current;
    let working = cloneProject(current);
    let target = working.tracks.find((tr) => tr.kind === "sticker" && !tr.locked);
    if (!target) {
      working = addTrack(working, "sticker");
      target = working.tracks.find((tr) => tr.kind === "sticker" && !tr.locked);
    }
    if (!target) return;
    const created = makeStickerClip(playheadRef.current);
    const next = addClip(working, target.id, created);
    mutate(next);
    selectClip(created.id, target.id);
  }, [mutate, selectClip]);

  const handleMoveClip = useCallback(
    (clipId: string, start: number, toTrackId?: string) => {
      const current = projectRef.current;
      const found = locateClip(current, clipId);
      if (found?.track.locked) {
        notify(t("studio.toastLockBlocked"), "error");
        return;
      }
      const next = moveClip(current, clipId, start, toTrackId);
      // A click without dragging returns the same project: leave the undo
      // stack and the dirty/autosave flag untouched.
      if (next === current) return;
      mutate(next);
      if (toTrackId) {
        const moved = locateClip(next, clipId);
        setSelectedTrackId(moved?.track.id ?? toTrackId);
      }
    },
    [mutate, notify, t],
  );

  const handleTrimClip = useCallback(
    (clipId: string, edge: "start" | "end", time: number) => {
      const current = projectRef.current;
      const next = trimClip(current, clipId, edge, time);
      if (next === current) return;
      mutate(next);
    },
    [mutate],
  );

  const handleSplit = useCallback(() => {
    const current = projectRef.current;
    const at = playheadRef.current;
    let clipId: string | null = null;
    const chosen = selectedClipId ? locateClip(current, selectedClipId) : null;
    if (chosen && !chosen.track.locked && at > chosen.clip.start && at < chosen.clip.start + chosen.clip.duration) {
      clipId = chosen.clip.id;
    } else if (selectedTrackId) {
      const track = current.tracks.find((tr) => tr.id === selectedTrackId);
      if (track && !track.locked) {
        clipId = track.clips.find((c) => at > c.start && at < c.start + c.duration)?.id ?? null;
      }
    }
    if (!clipId) {
      for (const track of current.tracks) {
        if (track.locked) continue;
        const hit = track.clips.find((c) => at > c.start && at < c.start + c.duration);
        if (hit) {
          clipId = hit.id;
          break;
        }
      }
    }
    if (!clipId) {
      notify(t("studio.toastNoPlayheadClip"), "error");
      return;
    }
    const result = splitClipAt(current, clipId, at);
    if (!result.rightId) {
      notify(t("studio.toastNoPlayheadClip"), "info");
      return;
    }
    mutate(result.project);
    const right = locateClip(result.project, result.rightId);
    if (right) {
      setSelectedClipId(right.clip.id);
      setSelectedTrackId(right.track.id);
    }
    notify(t("studio.toastSplit"), "success");
  }, [mutate, notify, selectedClipId, selectedTrackId, t]);

  const handleRippleDelete = useCallback(
    (clipId: string) => {
      const found = locateClip(projectRef.current, clipId);
      if (found?.track.locked) {
        notify(t("studio.toastLockBlocked"), "error");
        return;
      }
      mutate(rippleDeleteClip(projectRef.current, clipId));
      if (selectedClipId === clipId) setSelectedClipId(null);
      notify(t("studio.toastRipple"), "info");
    },
    [mutate, notify, selectedClipId, t],
  );

  const handleDelete = useCallback(
    (clipId: string) => {
      mutate(removeClip(projectRef.current, clipId));
      if (selectedClipId === clipId) setSelectedClipId(null);
    },
    [mutate, selectedClipId],
  );

  const handleAddTrack = useCallback(
    (kind: StudioTrackKind) => {
      const current = projectRef.current;
      const existing = new Set(current.tracks.map((track) => track.id));
      const next = addTrack(current, kind);
      const created = next.tracks.find((track) => !existing.has(track.id));
      mutate(next);
      if (created) setSelectedTrackId(created.id);
    },
    [mutate],
  );

  const handleUpdateTrack = useCallback(
    (trackId: string, patch: Partial<Pick<StudioTrack, "locked" | "muted" | "solo">>) => {
      mutate(updateTrack(projectRef.current, trackId, patch));
    },
    [mutate],
  );

  const handleMoveTrack = useCallback(
    (trackId: string, direction: -1 | 1) => mutate(moveTrack(projectRef.current, trackId, direction)),
    [mutate],
  );

  const handleRemoveTrack = useCallback(
    (trackId: string) => {
      mutate(removeTrack(projectRef.current, trackId));
      if (selectedTrackId === trackId) {
        setSelectedTrackId(null);
        setSelectedClipId(null);
      }
    },
    [mutate, selectedTrackId],
  );

  const handleToggleSnap = useCallback(() => {
    mutate({ ...projectRef.current, snap: !projectRef.current.snap, updatedAt: nowIso() });
  }, [mutate]);

  const handleToggleCrossfade = useCallback(() => {
    mutate(normalizeProject({ ...projectRef.current, autoCrossfade: !projectRef.current.autoCrossfade, updatedAt: nowIso() }));
  }, [mutate]);

  const handleAddMarker = useCallback(() => {
    const label = `${t("studio.marker")} ${projectRef.current.markers.length + 1}`;
    mutate(addMarker(projectRef.current, playheadRef.current, label));
    notify(t("studio.toastMarker"), "success");
  }, [mutate, notify, t]);

  const handleUpdateClip = useCallback(
    (clipId: string, patch: Partial<StudioClip>) => {
      mutate(updateClip(projectRef.current, clipId, patch));
    },
    [mutate],
  );

  const handleAddCaptionPreset = useCallback(
    (preset: LibraryCaptionPreset) => {
      const current = projectRef.current;
      let working = cloneProject(current);
      let target = working.tracks.find((tr) => tr.kind === "text" && !tr.locked);
      if (!target) {
        working = addTrack(working, "text");
        target = working.tracks.find((tr) => tr.kind === "text" && !tr.locked);
      }
      if (!target) return;
      const clip = makeTextClip(Math.max(0, playheadRef.current), t(preset.sampleKey), 0);
      clip.name = t(preset.labelKey);
      clip.posY = preset.posY;
      clip.text = { content: t(preset.sampleKey), ...preset.text };
      mutate(addClip(working, target.id, clip));
      setSelectedClipId(clip.id);
      setSelectedTrackId(target.id);
      notify(t("studio.lib.toastApplied", { name: t(preset.labelKey) }), "success");
    },
    [mutate, notify, t],
  );

  const handleApplyLibraryEffect = useCallback(
    (effect: Parameters<typeof applyOneClickEffect>[2]) => {
      const current = projectRef.current;
      const targetId =
        selectedClipId ??
        current.tracks
          .filter((tr) => tr.kind === "video" || tr.kind === "overlay")
          .flatMap((tr) => tr.clips)[0]?.id ??
        null;
      if (!targetId) {
        notify(t("studio.lib.noTargetClip"), "info");
        return;
      }
      mutate(applyOneClickEffect(current, targetId, effect));
      notify(t("studio.lib.toastFxApplied"), "success");
    },
    [mutate, notify, selectedClipId, t],
  );

  const handleAddBuiltinAudio = useCallback(
    (spec: BuiltinAudioSpec) => {
      const current = projectRef.current;
      let working = cloneProject(current);
      const displayName = t(spec.titleKey);
      const built = buildBuiltinAudioAsset(spec, displayName);
      if (!working.assets.some((a) => a.id === built.id)) {
        working = { ...working, assets: [...working.assets, built], updatedAt: nowIso() };
      }
      let target = working.tracks.find((tr) => tr.kind === "audio" && !tr.locked);
      if (!target) {
        working = addTrack(working, "audio");
        target = working.tracks.find((tr) => tr.kind === "audio" && !tr.locked);
      }
      if (!target) return;
      const created = mediaClipFromAsset(built, "audio", Math.max(0, playheadRef.current));
      created.name = displayName;
      mutate(addClip(working, target.id, created));
      setSelectedClipId(created.id);
      setSelectedTrackId(target.id);
      notify(t("studio.lib.toastApplied", { name: displayName }), "success");
    },
    [mutate, notify, t],
  );

  const handleApplyTemplate = useCallback(
    (templateId: StudioTemplateId) => {
      const current = projectRef.current;
      let working = cloneProject(current);
      const primaryClip =
        working.tracks
          .filter((tr) => tr.kind === "video" || tr.kind === "overlay")
          .flatMap((tr) => tr.clips)[0] ?? null;

      if (templateId === "shorts-highlight") {
        working.aspect = "9:16";
        working.width = 1080;
        working.height = 1920;
        if (primaryClip) {
          working = applyOneClickEffect(working, primaryClip.id, { type: "shorts-blur", enabled: true });
          working = applyOneClickEffect(working, primaryClip.id, { type: "color", preset: "vivid" });
        }
      } else if (templateId === "youtube-montage") {
        working.aspect = "16:9";
        working.width = 1920;
        working.height = 1080;
        if (primaryClip) {
          working = applyOneClickEffect(working, primaryClip.id, { type: "color", preset: "vivid" });
          working = applyOneClickEffect(working, primaryClip.id, { type: "transition", preset: "dissolve" });
        }
      } else if (templateId === "cinematic-vlog") {
        working.aspect = "16:9";
        working.width = 1920;
        working.height = 1080;
        if (primaryClip) {
          working = applyOneClickEffect(working, primaryClip.id, { type: "color", preset: "cinematic" });
          working = applyOneClickEffect(working, primaryClip.id, { type: "transition", preset: "fade" });
        }
      } else {
        working.aspect = "16:9";
        working.width = 1920;
        working.height = 1080;
        if (primaryClip) {
          working = applyOneClickEffect(working, primaryClip.id, { type: "normalize", enabled: true });
        }
      }

      const capId =
        templateId === "shorts-highlight"
          ? "cap-shorts"
          : templateId === "cinematic-vlog"
            ? "cap-cinema"
            : "cap-kill";
      const capPreset = LIBRARY_CAPTION_PRESETS.find((c) => c.id === capId) ?? LIBRARY_CAPTION_PRESETS[0];
      let textTrack = working.tracks.find((tr) => tr.kind === "text" && !tr.locked);
      if (!textTrack) {
        working = addTrack(working, "text");
        textTrack = working.tracks.find((tr) => tr.kind === "text" && !tr.locked);
      }
      if (textTrack) {
        const cap = makeTextClip(0.2, t(capPreset.sampleKey), 0);
        cap.name = t(capPreset.labelKey);
        cap.posY = capPreset.posY;
        cap.text = { content: t(capPreset.sampleKey), ...capPreset.text };
        working = addClip(working, textTrack.id, cap);
      }

      const audioId =
        templateId === "cinematic-vlog"
          ? "bgm-cinematic"
          : templateId === "discord-quick"
            ? "sfx-kill"
            : "bgm-gaming";
      const audioSpec = BUILTIN_AUDIO_ITEMS.find((a) => a.id === audioId);
      if (audioSpec) {
        const audioName = t(audioSpec.titleKey);
        const built = buildBuiltinAudioAsset(audioSpec, audioName);
        if (!working.assets.some((a) => a.id === built.id)) {
          working.assets = [...working.assets, built];
        }
        let audioTrack = working.tracks.find((tr) => tr.kind === "audio" && !tr.locked);
        if (!audioTrack) {
          working = addTrack(working, "audio");
          audioTrack = working.tracks.find((tr) => tr.kind === "audio" && !tr.locked);
        }
        if (audioTrack) {
          const ac = mediaClipFromAsset(built, "audio", 0);
          ac.name = audioName;
          ac.volume = audioSpec.category === "bgm" ? 0.45 : 0.85;
          working = addClip(working, audioTrack.id, ac);
        }
      }

      working.updatedAt = nowIso();
      mutate(working);
      notify(t("studio.lib.toastTemplateApplied"), "success");
    },
    [mutate, notify, t],
  );

  const handleEffect = useCallback(
    (clipId: string, effect: Parameters<typeof applyOneClickEffect>[2]) => {
      mutate(applyOneClickEffect(projectRef.current, clipId, effect));
    },
    [mutate],
  );

  const handleAddKeyframe = useCallback(
    (clipId: string, at: number): string | null => {
      const result = addKeyframeAt(projectRef.current, clipId, at);
      if (result.keyframeId) mutate(result.project);
      return result.keyframeId;
    },
    [mutate],
  );

  const handleUpdateKeyframe = useCallback(
    (clipId: string, keyframeId: string, patch: Partial<StudioKeyframe>) => {
      mutate(updateKeyframe(projectRef.current, clipId, keyframeId, patch));
    },
    [mutate],
  );

  const handleRemoveKeyframe = useCallback(
    (clipId: string, keyframeId: string) => {
      mutate(removeKeyframe(projectRef.current, clipId, keyframeId));
    },
    [mutate],
  );

  const handleResetTransform = useCallback(
    (clipId: string) => mutate(resetTransform(projectRef.current, clipId)),
    [mutate],
  );

  const handleSetAspect = useCallback(
    (aspect: StudioProject["aspect"]) => {
      mutate({
        ...projectRef.current,
        aspect,
        width: aspect === "9:16" ? 1080 : 1920,
        height: aspect === "9:16" ? 1920 : 1080,
        updatedAt: nowIso(),
      });
    },
    [mutate],
  );

  const handleApplyShorts = useCallback(() => {
    const next = cloneProject(projectRef.current);
    next.aspect = "9:16";
    next.width = 1080;
    next.height = 1920;
    next.updatedAt = nowIso();
    for (const track of next.tracks) {
      if (track.kind !== "video" && track.kind !== "overlay") continue;
      for (const clip of track.clips) if (clip.kind === "media" || clip.kind === "image") clip.backgroundBlur = true;
    }
    mutate(normalizeProject(next));
  }, [mutate]);

  const handleSetLowSpec = useCallback(
    (on: boolean) => mutate({ ...projectRef.current, lowSpec: on, updatedAt: nowIso() }),
    [mutate],
  );

  const handleShare = useCallback(
    (rendered: StudioRenderResult["clip"]) => {
      if (!rendered || !onShare) return;
      refresh();
      onShare(rendered);
    },
    [onShare, refresh],
  );

  /* keep selection valid after undo/remove */
  useEffect(() => {
    if (selectedClipId && !locateClip(project, selectedClipId)) setSelectedClipId(null);
    if (selectedTrackId && !project.tracks.some((tr) => tr.id === selectedTrackId)) setSelectedTrackId(null);
  }, [project, selectedClipId, selectedTrackId]);

  /* global editing shortcuts read through a ref so the listener stays stable */
  actionsRef.current = {
    togglePlay,
    shuttle,
    handleSplit,
    handleRippleDelete,
    handleDelete,
    undo,
    redo,
    saveProject,
    handleAddMarker,
    close,
    seek,
    selectedClipId,
  } as unknown as Record<string, (...args: never[]) => unknown>;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const typing = !!target && (["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName) || target.isContentEditable);
      const mod = e.ctrlKey || e.metaKey;
      const actions = actionsRef.current as unknown as {
        togglePlay: () => void;
        shuttle: (d: -1 | 0 | 1) => void;
        handleSplit: () => void;
        handleRippleDelete: (id: string) => void;
        handleDelete: (id: string) => void;
        undo: () => void;
        redo: () => void;
        saveProject: () => Promise<void>;
        handleAddMarker: () => void;
        close: () => void;
        seek: (t: number) => void;
        selectedClipId: string | null;
      };
      /* Modal dialogs own the keyboard. A shortcut fired behind the recovery
       * dialog would edit the placeholder project — Cmd+S there would even
       * save it and clear the recovery slot the user is still deciding on. */
      if (recovery || projectsOpen || exportOpen) return;
      if (mod && e.key.toLowerCase() === "s") {
        e.preventDefault();
        void actions.saveProject();
        return;
      }
      if (typing) return;
      if (mod && e.key.toLowerCase() === "z") {
        e.preventDefault();
        if (e.shiftKey) actions.redo();
        else actions.undo();
        return;
      }
      if (mod && e.key.toLowerCase() === "y") {
        e.preventDefault();
        actions.redo();
        return;
      }
      if (e.key === "Escape") {
        if (!exportOpen && !projectsOpen && !recovery) actions.close();
        return;
      }
      if (e.code === "Space") {
        e.preventDefault();
        actions.togglePlay();
        return;
      }
      if (e.key.toLowerCase() === "j") {
        e.preventDefault();
        actions.shuttle(-1);
        return;
      }
      if (e.key.toLowerCase() === "k") {
        e.preventDefault();
        actions.shuttle(0);
        return;
      }
      if (e.key.toLowerCase() === "l") {
        e.preventDefault();
        actions.shuttle(1);
        return;
      }
      if (e.key.toLowerCase() === "s") {
        e.preventDefault();
        actions.handleSplit();
        return;
      }
      if (e.key === "Delete" || e.key === "Backspace") {
        e.preventDefault();
        if (!actions.selectedClipId) return;
        if (e.shiftKey) actions.handleDelete(actions.selectedClipId);
        else actions.handleRippleDelete(actions.selectedClipId);
        return;
      }
      if (e.key.toLowerCase() === "m") {
        e.preventDefault();
        actions.handleAddMarker();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [exportOpen, projectsOpen, recovery]);

  const autosaveLabel = saving
    ? t("studio.saving")
    : dirty
      ? autosaveAt
        ? `${t("studio.autosaved")} · ${autosaveAt.toLocaleTimeString(lang === "ko" ? "ko-KR" : "en-US", { hour: "2-digit", minute: "2-digit" })}`
        : t("studio.unsaved")
      : t("studio.saved");

  return createPortal(
    <div className="studio-shell" data-studio-root data-studio-project={project.id} data-studio-low-spec={project.lowSpec ? "true" : "false"}>
      <header className="studio-topbar">
        <div className="studio-brand">
          <span className="studio-brand-mark"><Icon name="clips" size={18} /></span>
          <div className="studio-brand-text">
            <strong>{t("studio.title")}</strong>
            <span>{t("studio.subtitle")}</span>
          </div>
        </div>
        <div className="studio-project-name-wrap">
          <input
            className="studio-project-name"
            aria-label={t("studio.projectName")}
            value={project.name}
            maxLength={80}
            onChange={(e) => mutate({ ...projectRef.current, name: e.target.value, updatedAt: nowIso() })}
          />
          <span className={`studio-save-state ${dirty ? "is-dirty" : ""}`}>
            <i /> {autosaveLabel}
          </span>
        </div>
        <div className="studio-top-actions">
          <div className="studio-history-group">
            <button className="studio-icon-btn" title={t("studio.undo")} aria-label={t("studio.undo")} disabled={!flags.canUndo} onClick={undo} data-studio-undo><Icon name="undo" size={16} /></button>
            <button className="studio-icon-btn" title={t("studio.redo")} aria-label={t("studio.redo")} disabled={!flags.canRedo} onClick={redo} data-studio-redo><Icon name="redo" size={16} /></button>
          </div>
          <div className="studio-segmented" role="group" aria-label={t("studio.shortsPreset")}>
            <button className={project.aspect === "16:9" ? "is-active" : ""} onClick={() => handleSetAspect("16:9")}>{t("studio.aspect169")}</button>
            <button className={project.aspect === "9:16" ? "is-active" : ""} onClick={handleApplyShorts}>{t("studio.aspect916")}</button>
          </div>
          <div className="studio-segmented studio-scale-group" role="group" aria-label={t("studio.previewQuality")}>
            {([1, 0.5, 0.25] as const).map((scale) => (
              <button key={scale} className={previewScale === scale ? "is-active" : ""} onClick={() => setPreviewScale(scale)} title={t("studio.previewQuality")}>
                {scale === 1 ? "1×" : scale === 0.5 ? "1/2" : "1/4"}
              </button>
            ))}
          </div>
          <button className={`studio-low-spec ${project.lowSpec ? "is-on" : ""}`} title={project.lowSpec ? t("studio.lowSpecOn") : t("studio.lowSpecOff")} aria-pressed={project.lowSpec} onClick={() => handleSetLowSpec(!project.lowSpec)}>
            <Icon name="cpu" size={14} /><span>{t("studio.lowSpec")}</span>
          </button>
          <span className="studio-tool-sep" />
          <button className={`studio-icon-btn studio-tutorial-btn ${tutorialOpen ? "is-active" : ""}`} title={t("studio.tutorial")} aria-label={t("studio.tutorial")} aria-pressed={tutorialOpen} onClick={() => setTutorialOpen((v) => !v)} data-studio-tutorial><Icon name="info" size={14} /></button>
          <Button size="sm" variant="ghost" icon="replay" onClick={() => { close(); setScreen("replay"); }} data-studio-replay-open>{t("nav.replay")}</Button>
          <Button size="sm" variant="ghost" icon="folder" onClick={() => setProjectsOpen(true)} data-studio-projects>{t("studio.projects")}</Button>
          <Button size="sm" variant="soft" icon="save" loading={saving} onClick={() => void saveProject()} data-studio-save>{t("studio.save")}</Button>
          <Button size="sm" variant="primary" icon="upload" onClick={() => setExportOpen(true)} data-studio-export>{t("studio.export")}</Button>
          <button className="studio-icon-btn studio-close-btn" title={t("studio.close")} aria-label={t("studio.close")} onClick={close}><Icon name="x" size={18} /></button>
        </div>
      </header>

      <div className="studio-workspace">
        <aside className="studio-panel studio-media-panel" aria-label={t("studio.mediaBin")}>
          <div className="studio-panel-head">
            <div className="studio-panel-title">
              <Icon name="folder" size={14} />
              <strong>{t(binTab === "media" ? "studio.mediaBin" : `studio.lib.tab.${binTab}`)}</strong>
              {binTab === "media" && <span className="studio-count num">{project.assets.length}</span>}
            </div>
            {binTab === "media" && (
              <Button size="sm" variant="soft" icon="plus" loading={importing} onClick={() => void importMedia()} data-studio-import>{t("studio.import")}</Button>
            )}
          </div>
          <nav className="studio-bin-tabs" role="tablist" aria-label={t("studio.lib.tabsLabel")}>
            {([
              ["media", "folder"],
              ["captions", "text"],
              ["effects", "palette"],
              ["transitions", "zap"],
              ["music", "music"],
              ["templates", "layers"],
            ] as Array<[StudioBinTab, IconName]>).map(([id, icon]) => (
              <button
                key={id}
                type="button"
                role="tab"
                aria-selected={binTab === id}
                className={`studio-bin-tab ${binTab === id ? "is-active" : ""}`}
                onClick={() => setBinTab(id)}
                data-studio-bin-tab={id}
              >
                <Icon name={icon} size={12} />
                <span>{t(`studio.lib.tab.${id}`)}</span>
              </button>
            ))}
          </nav>
          {binTab !== "media" ? (
            <StudioLibraryPanel
              tab={binTab}
              activeColor={selected?.clip?.colorPreset}
              activeTransition={selected?.clip?.transition}
              hasSelectedClip={Boolean(selected)}
              onAddCaptionPreset={handleAddCaptionPreset}
              onApplyEffect={handleApplyLibraryEffect}
              onAddBuiltinAudio={handleAddBuiltinAudio}
              onApplyTemplate={handleApplyTemplate}
            />
          ) : (<>
          <div
            className={`studio-dropzone ${dropActive ? "is-active" : ""} ${project.assets.length === 0 ? "is-empty" : ""}`}
            onDragOver={(e) => {
              e.preventDefault();
              e.dataTransfer.dropEffect = "copy";
              setDropActive(true);
            }}
            onDragLeave={() => setDropActive(false)}
            onDrop={(e) => void onMediaDrop(e)}
            data-studio-dropzone
          >
            <span className="studio-dropzone-icon"><Icon name={dropActive ? "download" : "upload"} size={20} /></span>
            <div>
              <strong>{dropActive ? t("studio.dropActive") : t("studio.dropTitle")}</strong>
              <span>{t("studio.dropHint")}</span>
            </div>
            {!isRealCore && (
              <label className="studio-dropzone-input">
                <input
                  type="file"
                  multiple
                  accept={STUDIO_MEDIA_ACCEPT}
                  aria-label={t("studio.import")}
                  onChange={(e) => {
                    const files = [...(e.target.files ?? [])];
                    if (files.length) {
                      void importBrowserFiles(files)
                        .then((result) => applyImport(result))
                        .catch(() => notify(t("studio.importError"), "error"));
                    }
                    e.target.value = "";
                  }}
                />
              </label>
            )}
          </div>
          <div className="studio-media-list">
            {project.assets.length === 0 ? (
              <div className="studio-media-empty">
                <span className="studio-media-empty-icon"><Icon name="film" size={24} /></span>
                <strong>{t("studio.emptyBin")}</strong>
                <p>{t("studio.emptyBinHint")}</p>
              </div>
            ) : (
              project.assets.map((asset) => (
                <article
                  key={asset.id}
                  className={`studio-media-card ${asset.missing ? "is-missing" : ""}`}
                  draggable={!asset.missing}
                  onDragStart={(e) => {
                    e.dataTransfer.setData("application/x-fullmoon-asset", asset.id);
                    e.dataTransfer.setData("text/plain", asset.id);
                    e.dataTransfer.effectAllowed = "copy";
                  }}
                  data-studio-asset={asset.id}
                  data-asset-kind={asset.kind}
                >
                  <MediaThumb asset={asset} />
                  <div className="studio-media-info">
                    <strong title={asset.name}>{asset.name}</strong>
                    <span>{mediaSizeLabel(asset)}{mediaSizeLabel(asset) && " · "}{asset.kind === "image" ? t("studio.image") : asset.kind === "audio" ? t("studio.audio") : t("studio.video")}</span>
                  </div>
                  <button
                    className="studio-media-add"
                    title={t("studio.addToTimeline")}
                    aria-label={`${t("studio.addToTimeline")} ${asset.name}`}
                    disabled={asset.missing}
                    onClick={() => addAssetToTimeline(asset.id)}
                  >
                    <Icon name="plus" size={15} />
                  </button>
                </article>
              ))
            )}
          </div>
          </>)}
          <div className="studio-media-foot">
            <span><Icon name="info" size={12} /> {t("studio.livePreview")}</span>
            <span className="num">LRU {studioFrameCache.lru.stats().size}/{studioFrameCache.lru.stats().capacity}</span>
          </div>
        </aside>

        <StudioPreview
          project={project}
          assets={assets}
          assetUrls={previewAssetUrls}
          playheadClock={playheadClock}
          playing={playing}
          shuttleRate={shuttleRate}
          capped={(EXPORT_PRESETS.find((item) => item.id === exportPresetId) ?? EXPORT_PRESETS[0]).capMb !== 0}
          previewScale={previewScale}
          proxyLabel={proxyLabel}
          onSeek={seek}
          onTogglePlay={togglePlay}
          onStop={stopTransport}
          onShuttle={shuttle}
          onStep={stepFrame}
          onSplit={handleSplit}
          onToggleSnap={handleToggleSnap}
          onToggleCrossfade={handleToggleCrossfade}
          onAddCaption={addTextAt}
          onAddSticker={addStickerAt}
          selectedClipId={selected.clip?.id ?? null}
          onSelectClip={(clipId) => setSelectedClipId(clipId)}
          onUpdateClip={handleUpdateClip}
        />

        <StudioInspector
          project={project}
          clip={selected.clip}
          track={selected.track}
          playheadClock={playheadClock}
          onUpdateClip={handleUpdateClip}
          onMoveClip={handleMoveClip}
          onEffect={handleEffect}
          onAddKeyframe={handleAddKeyframe}
          onUpdateKeyframe={handleUpdateKeyframe}
          onRemoveKeyframe={handleRemoveKeyframe}
          onResetTransform={handleResetTransform}
          onAddCaption={addTextAt}
          onAddSticker={addStickerAt}
          onSetAspect={handleSetAspect}
          onApplyShorts={handleApplyShorts}
          onSetLowSpec={handleSetLowSpec}
        />

        <StudioTimeline
          project={project}
          playheadClock={playheadClock}
          selectedClipId={selectedClipId}
          selectedTrackId={selectedTrackId}
          pps={pps}
          onPps={setPps}
          onSeek={seek}
          onSelectClip={selectClip}
          onSelectTrack={selectTrack}
          onClearSelection={clearSelection}
          onToggleSnap={handleToggleSnap}
          onToggleCrossfade={handleToggleCrossfade}
          onAddTrack={handleAddTrack}
          onRemoveTrack={handleRemoveTrack}
          onUpdateTrack={handleUpdateTrack}
          onMoveTrack={handleMoveTrack}
          onMoveClip={handleMoveClip}
          onTrimClip={handleTrimClip}
          onDropAsset={addAssetToTimeline}
          onAddClipToTrack={(trackId, time) => {
            const track = projectRef.current.tracks.find((tr) => tr.id === trackId);
            if (track) {
              const asset = projectRef.current.assets.find((a) => (track.kind === "audio" ? a.kind === "audio" : a.kind === "video" || a.kind === "image"));
              if (asset) addAssetToTimeline(asset.id, trackId, time);
              else notify(t("studio.emptyBinHint"), "info");
            }
          }}
          onRippleDelete={handleRippleDelete}
          onDeleteClip={handleDelete}
          onSplit={handleSplit}
          onAddMarker={handleAddMarker}
          onAddCaption={addTextAt}
          onAddSticker={addStickerAt}
        />

        <div className="studio-status-strip">
          <span><i className="studio-status-dot" /> {t("studio.projectStats", { tracks: project.tracks.length, clips, duration: formatPreciseTime(totalDuration) })}</span>
          <span>{t("studio.shortcutAltSnap")}</span>
          <span>{t("studio.livePreview")} · {proxyLabel} · {t("studio.lowSpec")} {project.lowSpec ? "ON" : "OFF"}</span>
        </div>
      </div>

      {recovery && (
        <RecoveryDialog project={recovery.project} onRecover={recoverDraft} onDiscard={discardRecovery} />
      )}

      <ProjectDialog
        open={projectsOpen}
        currentId={project.id}
        onClose={() => setProjectsOpen(false)}
        onLoad={loadProject}
        onNew={newBlankProject}
        onDeleted={forgetDeletedProject}
        notify={notify}
      />

      <ExportDialog
        open={exportOpen}
        project={project}
        presetId={exportPresetId}
        onPresetChange={setExportPresetId}
        onClose={() => setExportOpen(false)}
        onShare={handleShare}
        onBackToLibrary={() => {
          refresh();
          setExportOpen(false);
          close();
        }}
        notify={notify}
      />

      <div className="studio-toast-stack" aria-live="polite" aria-atomic="false">
        {notices.map((notice) => (
          <div key={notice.id} className={`studio-toast is-${notice.tone}`}>
            <Icon name={notice.tone === "error" ? "info" : notice.tone === "success" ? "check" : "info"} size={15} />
            <span>{notice.text}</span>
          </div>
        ))}
      </div>

      <div className={`studio-global-drop ${dropActive ? "is-active" : ""}`} aria-hidden>
        <span className="studio-global-drop-icon"><Icon name="download" size={30} /></span>
        <strong>{t("studio.dropActive")}</strong>
        <span>{t("studio.dropHint")}</span>
      </div>
      <StudioTutorial open={tutorialOpen} onClose={() => setTutorialOpen(false)} />
    </div>,
    document.body,
  );
}
