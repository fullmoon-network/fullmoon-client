import { useCallback, useEffect, useState, type CSSProperties } from "react";
import { ClipConnection, UploadQueue, useUploads } from "./ClipSocial";
import { ClipEditor } from "./ClipEditor";
import { clipGameLabel, clipKindLabel, clipObsLabel } from "./clipLabels";
import { Icon } from "../components/Icon";
import {
  Badge,
  Button,
  ConfirmModal,
  Empty,
  IconButton,
  Toggle,
} from "../components/ui";
import { core } from "../core/client";
import { uploadProtectionReady } from "../core/video";
import { filterClips, eventKinds, type ClipTab } from "../core/clipLibrary";
import { composing } from "../core/keys";
import type { Clip, ClipGame, ClipSettings, ClipStatus, ClipStorageStats } from "../core/bindings";
import { useStore } from "../state/store";
import { useT } from "../i18n";

function coverStyle(id: string): CSSProperties {
  let h = 0;
  for (const ch of id) h = (Math.imul(31, h) + ch.charCodeAt(0)) | 0;
  /* amber, moonlight, teal and sky only — no purple or neon in this skin */
  const hues = [22, 45, 152, 190];
  const hue = hues[Math.abs(h) % hues.length];
  return {
    backgroundImage: `linear-gradient(135deg, hsl(${hue} 24% 26%), hsl(${hue} 22% 14%))`,
  };
}

function duration(sec: number | null, none: string): string {
  if (sec === null || !Number.isFinite(sec)) return none;
  const whole = Math.max(0, Math.floor(sec));
  return `${String(Math.floor(whole / 60)).padStart(2, "0")}:${String(whole % 60).padStart(2, "0")}`;
}

function localTime(iso: string, lang: string): string {
  const date = new Date(iso);
  const locale = lang.startsWith("ko") ? "ko-KR" : "en-US";
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleString(locale);
}

function ClipCard({
  clip,
  onOpen,
  onReveal,
  onDelete,
  onPin,
  onExtract,
  extracting,
  pinning,
  locked,
  t,
  lang,
}: {
  clip: Clip;
  onOpen: (id: string) => void;
  onReveal: (id: string) => void;
  locked: boolean;
  onDelete: (id: string) => void;
  onPin: (clip: Clip) => void;
  onExtract: (id: string) => void;
  extracting: boolean;
  pinning: boolean;
  t: (path: string, vars?: Record<string, string | number>) => string;
  lang: string;
}) {
  const [imageFailed, setImageFailed] = useState(false);
  const [cover, setCover] = useState<string | null>(null);
  const showImage = cover !== null && !imageFailed;
  const time = duration(clip.durationSec, t("clips.durationNone"));

  /* the webview cannot read the file, so the core hands the thumbnail over as
     a data URL; a clip without one keeps the generated cover */
  useEffect(() => {
    let live = true;
    setCover(null);
    setImageFailed(false);
    if (clip.thumbnailPath === null) return;
    void core
      .clips_thumbnail(clip.id)
      .then((url) => {
        if (live) setCover(url);
      })
      .catch(() => {
        if (live) setImageFailed(true);
      });
    return () => {
      live = false;
    };
  }, [clip.id, clip.thumbnailPath]);

  return (
    <article className="clip-card card">
      <button
        onClick={() => onOpen(clip.id)}
        aria-label={t("clips.edit")}
        className="clip-cover"
        style={coverStyle(clip.id)}
      >
        {showImage && (
          <img
            className="clip-cover-img"
            src={cover}
            alt=""
            onError={() => setImageFailed(true)}
          />
        )}
        {!showImage && (
          <span className="clip-cover-glyph">
            <Icon name="play" size={22} />
          </span>
        )}
        {clip.events?.[0] && (
          <span className="clip-kind">
            {clipKindLabel(t, clip.events[0].kind)}
          </span>
        )}
        <span
          className={`clip-game clip-game-${clip.game}`}
          data-game={clip.game}
        >
          {clipGameLabel(t, clip.game)}
        </span>
        <span className="clip-cover-time num">{time}</span>
      </button>
      <div className="clip-card-body">
        <div className="clip-card-meta">
          <span>{localTime(clip.createdAt, lang)}</span>
          <span className="num">
            {t("clips.sizeFmt", {
              mb: (clip.sizeBytes / 1_048_576).toFixed(1),
            })}
          </span>
        </div>
        <div className="clip-card-actions">
          <Button
            size="sm"
            variant="ghost"
            icon="play"
            onClick={() => onOpen(clip.id)}
          >
            {t("clips.edit")}
          </Button>
          <Button
            size="sm"
            variant="ghost"
            icon="folder"
            onClick={() => onReveal(clip.id)}
          >
            {t("clips.reveal")}
          </Button>
          <IconButton
            icon={clip.pinned ? "lock" : "unlock"}
            label={t(clip.pinned ? "clips.unpin" : "clips.pin")}
            aria-pressed={Boolean(clip.pinned)}
            disabled={pinning}
            onClick={() => onPin(clip)}
          />
          {Boolean(clip.events?.length) && !clip.sourceClipId && (
            <Button size="sm" variant="ghost" loading={extracting} onClick={() => onExtract(clip.id)}>
              {t("clips.extract")}
            </Button>
          )}
          <IconButton
            icon="trash"
            danger
            /* aria-disabled, not disabled: the button must stay reachable so
               pressing it can explain why the upload history still holds it */
            aria-disabled={locked || undefined}
            label={t(clip.pinned ? "clips.pinnedKeep" : locked ? "clips.keep" : "clips.delete")}
            onClick={() => onDelete(clip.id)}
          />
        </div>
      </div>
    </article>
  );
}

export function ClipsScreen() {
  const { setScreen, toast } = useStore();
  const { t, lang } = useT();
  const jobs = useUploads();
  const [connect, setConnect] = useState(false);
  const [editing, setEditing] = useState<Clip | null>(null);
  const [clips, setClips] = useState<Clip[]>([]);
  const [status, setStatus] = useState<ClipStatus | null>(null);
  const [statusStale, setStatusStale] = useState(false);
  const [settings, setSettings] = useState<ClipSettings | null>(null);
  const [draft, setDraft] = useState<ClipSettings | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadFailed, setLoadFailed] = useState(false);
  const [saving, setSaving] = useState(false);
  const [replayBusy, setReplayBusy] = useState(false);
  const [setupOpen, setSetupOpen] = useState(false);
  const [confirmId, setConfirmId] = useState<string | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [filter, setFilter] = useState<"all" | ClipGame>("all");
  const [storage, setStorage] = useState<ClipStorageStats | null>(null);
  const [storageFailed, setStorageFailed] = useState(false);
  const [cleanupOpen, setCleanupOpen] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [pinning, setPinning] = useState<string | null>(null);
  const [extracting, setExtracting] = useState<string | null>(null);
  const [tab, setTab] = useState<ClipTab>("all");
  const [kind, setKind] = useState("");

  const refresh = useCallback(async () => {
    const [list, state, space] = await Promise.allSettled([
      core.clips_list(),
      core.clips_status(),
      core.clips_storage_stats(),
    ]);
    setStorage(space.status === "fulfilled" ? space.value : null);
    setStorageFailed(space.status === "rejected");
    if (list.status === "fulfilled") setClips(list.value);
    if (state.status === "fulfilled") setStatus(state.value);
    setStatusStale(state.status === "rejected");
    setLoadFailed(list.status === "rejected");
    if (list.status === "rejected") {
      toast("error", t("clips.loadError"));
    }
  }, [t, toast]);

  /* The 2.5 s poll must not toast on every miss, but a stale badge must never
     keep pretending it knows whether capture is running. */
  const syncStatus = useCallback(async () => {
    try {
      setStatus(await core.clips_status());
      setStatusStale(false);
    } catch {
      setStatusStale(true);
    }
  }, []);

  useEffect(() => {
    let live = true;
    setLoading(true);
    void (async () => {
      await refresh();
      try {
        const cfg = await core.clips_settings_get();
        if (live) {
          setSettings(cfg);
          setDraft(cfg);
        }
      } catch {
        if (live) toast("error", t("clips.settingsError"));
      }
      if (live) setLoading(false);
    })();
    return () => {
      live = false;
    };
  }, [refresh, t, toast]);

  useEffect(() => {
    const timer = window.setInterval(() => {
      void syncStatus();
    }, 2500);
    const offSaved = core.on("clips://saved", (clip) => {
      setClips((prev) =>
        prev.some((c) => c.id === clip.id) ? prev : [clip, ...prev],
      );
      void refresh();
    });
    const offUpdated = core.on("clips://updated", () => { void refresh(); });
    const offError = core.on("clips://error", () => {
      void syncStatus();
    });
    return () => {
      clearInterval(timer);
      offSaved();
      offUpdated();
      offError();
    };
  }, [refresh, syncStatus]);

  const saveNow = async () => {
    setSaving(true);
    try {
      /* A stale badge means the last poll failed, so its replay flag must not
         authorize a blind save. Re-read status once and only save when the
         capture is actually active. */
      if (statusStale) {
        const live = await core.clips_status().catch(() => null);
        if (!live) {
          toast("error", t("clips.statusUnknown"));
          return;
        }
        setStatus(live);
        setStatusStale(false);
        if (!live.replayBufferActive) {
          toast("error", t("clips.notReady"));
          return;
        }
      }
      const clip = await core.clips_save();
      setClips((prev) => [clip, ...prev.filter((c) => c.id !== clip.id)]);
      toast("success", t("clips.savedToast"));
      await refresh();
    } catch (e) {
      toast("error", t("clips.failed"));
    } finally {
      setSaving(false);
    }
  };

  const toggleReplay = async (start: boolean) => {
    setReplayBusy(true);
    try {
      setStatus(
        start
          ? await core.clips_replay_start()
          : await core.clips_replay_stop(),
      );
      /* the toggle answered with a status fresh from the core, so the last
         failed poll's stale banner must clear before the next 2.5 s poll */
      setStatusStale(false);
    } catch {
      toast("error", t("clips.retry"));
    } finally {
      setReplayBusy(false);
    }
  };

  const saveSettings = async () => {
    if (!draft || !Number.isFinite(draft.maxStorageGb) || !Number.isInteger(draft.retentionDays)) return;
    setSaving(true);
    try {
      const next = await core.clips_settings_set({
        enabled: draft.enabled,
        automatic: draft.automatic,
        hotkey: draft.hotkey.trim() || "F8",
        maxStorageGb: draft.maxStorageGb,
        retentionDays: draft.retentionDays,
        autoTrimEvents: draft.autoTrimEvents,
      });
      setSettings(next);
      setDraft(next);
      await refresh();
      /* the save already succeeded: a status refresh hiccup must not turn it
         into an "invalid hotkey" error toast */
      await syncStatus();
      toast("success", t("clips.settingsSaved"));
    } catch (e) {
      toast(
        "error",
        t(String(e) === "hotkey" ? "clips.invalid" : "clips.settingsSaveError"),
      );
    } finally {
      setSaving(false);
    }
  };

  const patchDraft = (patch: Partial<ClipSettings>) => {
    setDraft((prev) => (prev ? { ...prev, ...patch } : prev));
  };

  const openOrReveal = async (id: string, reveal: boolean) => {
    try {
      if (reveal) await core.clips_reveal(id);
      else await core.clips_open(id);
    } catch {
      toast("error", t(reveal ? "clips.revealError" : "clips.openError"));
    }
  };

  const removeClip = async (id: string) => {
    setConfirmId(null);
    setDeleting(true);
    try {
      await core.clips_delete(id);
      setClips((prev) => prev.filter((c) => c.id !== id));
      toast("info", t("clips.deletedToast"));
      await refresh();
    } catch {
      toast("error", t("clips.deleteError"));
    } finally {
      setDeleting(false);
    }
  };

  const togglePin = async (clip: Clip) => {
    setPinning(clip.id);
    try {
      const next = await core.clips_pin(clip.id, !clip.pinned);
      setClips((prev) => prev.map((c) => c.id === next.id ? next : c));
      await refresh();
    } catch { toast("error", t("clips.pinError")); }
    finally { setPinning(null); }
  };
  const clean = async () => {
    setCleanupOpen(false);
    setCleaning(true);
    try {
      await uploadProtectionReady();
      const result = await core.clips_cleanup();
      toast("info", t("clips.cleanupDone", { n: result.deletedCount, mb: (result.freedBytes / 1_000_000).toFixed(1) }));
      await refresh();
    } catch { toast("error", t("clips.cleanupError")); }
    finally { setCleaning(false); }
  };
  const extract = async (id: string) => {
    setExtracting(id);
    try {
      const result = await core.clips_extract_event_clips(id);
      toast("success", t("clips.extractDone", { n: result.length }));
      setTab("events");
      setKind("");
    } catch { toast("error", t("clips.extractError")); }
    finally { setExtracting(null); await refresh(); }
  };
  const tabLabels = { all: "clips.tab_all", events: "clips.tab_events", manual: "clips.tab_manual", archive: "clips.tab_archive" } as const;
  const kinds = eventKinds(clips);
  const activeKind = kinds.includes(kind) ? kind : "";
  const libraryClips = filterClips(clips, tab, activeKind);
  const validDraft = draft !== null && Number.isFinite(draft.maxStorageGb) && draft.maxStorageGb >= 0.1 && draft.maxStorageGb <= 10000
    && Number.isInteger(draft.retentionDays) && draft.retentionDays >= 1 && draft.retentionDays <= 36500;

  /* a clip cannot be deleted while any unfinished upload row points at it;
     the share history has to release it first */
  const uploadHoldsClip = (id: string) =>
    jobs.some((j) => j.publication.edit.id === id && j.state !== "done");

  const obs = status?.obs ?? "disconnected";
  const obsTone = obs === "connected" ? "ok" : obs === "error" ? "err" : "dim";
  const gameCount = (game: ClipGame) =>
    clips.filter((c) => c.game === game).length;
  const visible =
    filter === "all" ? libraryClips : libraryClips.filter((c) => c.game === filter);
  const filterOptions: Array<{ value: "all" | ClipGame; label: string; n: number }> = [
    { value: "all", label: t("clips.games.all"), n: clips.length },
    { value: "minecraft", label: t("clips.games.minecraft"), n: gameCount("minecraft") },
    { value: "pubg", label: t("clips.games.pubg"), n: gameCount("pubg") },
  ];

  return (
    <div className="screen-pad clips-screen">
      <div className="clip-head">
        <div>
          <h1 className="clip-title">{t("clips.title")}</h1>
          <p className="clip-sub">{t("clips.subtitle")}</p>
        </div>
        <div className="clip-head-actions">
          <Button variant="outline" icon="replay" onClick={() => setScreen("replay")} data-clips-open-replay>
            {t("clips.openReplays")}
          </Button>
          <Button variant="ghost" onClick={() => setConnect(true)}>
            {t("clips.connectTitle")}
          </Button>
          <Button
            variant="primary"
            icon="zap"
            disabled={!status?.replayBufferActive}
            loading={saving || deleting}
            onClick={() => void saveNow()}
          >
            {t("clips.saveNow")}
          </Button>
          <Button
            variant="outline"
            icon={status?.replayBufferActive ? "stop" : "play"}
            disabled={
              !settings?.enabled ||
              status?.message === "idle" ||
              status?.message === "preparing" ||
              status?.message === "wayland"
            }
            loading={replayBusy}
            onClick={() => void toggleReplay(!status?.replayBufferActive)}
          >
            {t(
              status?.replayBufferActive
                ? "clips.replayStop"
                : "clips.replayStart",
            )}
          </Button>
        </div>
      </div>

      <section className="clip-storage card" aria-label={t("clips.storageTitle")}>
        <div className="clip-storage-summary">
          <strong>{t("clips.storageTitle")}</strong>
          <span className="num" aria-live="polite">{storage ? t("clips.storageUsage", { used: (storage.usedBytes / 1e9).toFixed(2), max: (storage.maxStorageBytes / 1e9).toFixed(1) }) : t(storageFailed ? "clips.storageError" : "clips.storageLoading")}</span>
          <Button variant="outline" size="sm" loading={cleaning} disabled={!storage || Boolean(extracting)} onClick={() => setCleanupOpen(true)}>{t("clips.cleanup")}</Button>
        </div>
        {storage && <>
          <meter className="clip-storage-meter" min={0} max={Math.max(1, storage.maxStorageBytes)} value={Math.min(storage.usedBytes, storage.maxStorageBytes)} aria-label={t("clips.storageTitle")} />
          <p className="clip-sub">{t("clips.storageProtected", { gb: (storage.protectedBytes / 1e9).toFixed(2) })}{storage.usedBytes > storage.maxStorageBytes && ` · ${t("clips.storageOver")}`}</p>
        </>}
      </section>

      <div
        className="clip-status"
        aria-live="polite"
        data-stale={statusStale ? "true" : undefined}
      >
        <div className="clip-status-item">
          <Icon name="signal" size={15} />
          <span className="clip-status-label">{t("clips.obsLabel")}</span>
          <Badge tone={obsTone}>{clipObsLabel(t, obs)}</Badge>
        </div>
        <div className="clip-status-item">
          <Icon name="refresh" size={15} />
          <span className="clip-status-label">{t("clips.replayLabel")}</span>
          <Badge tone={status?.replayBufferActive ? "ok" : "dim"}>
            {t(
              status?.replayBufferActive ? "clips.replayOn" : "clips.replayOff",
            )}
          </Badge>
        </div>
        <div className="clip-status-item">
          <Icon name="command" size={15} />
          <span className="clip-status-label">{t("clips.hotkeyLabel")}</span>
          <Badge tone={status?.hotkeyRegistered ? "ok" : "dim"}>
            {status?.hotkeyRegistered
              ? t("clips.hotkeyOn", { key: settings?.hotkey ?? "F8" })
              : t("clips.hotkeyOff")}
          </Badge>
        </div>
        <IconButton
          icon="refresh"
          label={t("clips.refresh")}
          onClick={() => void refresh()}
        />
      </div>
      {statusStale ? (
        <p
          className="clip-status-message clip-status-stale"
          role="alert"
        >
          {t(status ? "clips.statusStale" : "clips.statusUnknown")}
        </p>
      ) : (
        status?.message && (
          <p className="clip-status-message">
            {t(
              status.message === "idle"
                ? "clips.idle"
                : status.message === "preparing"
                  ? "clips.preparing"
                  : status.message === "wayland"
                    ? "clips.wayland"
                    : status.message === "wayland-cancelled"
                      ? "clips.waylandCancelled"
                      : "clips.retry",
            )}
          </p>
        )
      )}

      <section className={`clip-setup card ${setupOpen ? "open" : ""}`}>
        <button
          className="clip-setup-toggle"
          aria-expanded={setupOpen && draft !== null}
          onClick={() => {
            if (setupOpen) {
              setSetupOpen(false);
              return;
            }
            if (settings) {
              setDraft(settings);
              setSetupOpen(true);
              return;
            }
            /* the first settings read failed: retry it instead of opening an
               aria-expanded panel with nothing inside */
            void core
              .clips_settings_get()
              .then((cfg) => {
                setSettings(cfg);
                setDraft(cfg);
                setSetupOpen(true);
              })
              .catch(() => toast("error", t("clips.settingsError")));
          }}
        >
          <Icon name="gear" size={16} />
          <span>{t("clips.setupTitle")}</span>
          <Icon name={setupOpen ? "chevronDown" : "chevronRight"} size={14} />
        </button>
        {setupOpen && draft && (
          <div className="clip-setup-body">
            <div className="clip-setup-row">
              <div>
                <strong>{t("clips.enabled")}</strong>
                <p className="clip-setup-hint">{t("clips.enabledHint")}</p>
              </div>
              <Toggle
                checked={draft.enabled}
                label={t("clips.enabled")}
                onChange={(v) => patchDraft({ enabled: v })}
              />
            </div>
            <div className="clip-setup-row">
              <strong>{t("clips.automatic")}</strong>
              <Toggle
                checked={draft.automatic}
                label={t("clips.automatic")}
                onChange={(automatic) => patchDraft({ automatic })}
              />
            </div>
            <div className="clip-setup-row">
              <div><strong>{t("clips.autoTrim")}</strong><p className="clip-setup-hint">{t("clips.autoTrimHint")}</p></div>
              <Toggle checked={draft.autoTrimEvents} label={t("clips.autoTrim")} onChange={(autoTrimEvents) => patchDraft({ autoTrimEvents })} />
            </div>
            <div className="clip-setup-grid">
              <label className="field"><span className="field-label">{t("clips.maxStorage")}</span>
                <input className="input" type="number" min="0.1" max="10000" step="0.1" value={Number.isFinite(draft.maxStorageGb) ? draft.maxStorageGb : ""} onChange={(e) => patchDraft({ maxStorageGb: e.target.value === "" ? NaN : Number(e.target.value) })} />
              </label>
              <label className="field"><span className="field-label">{t("clips.retention")}</span>
                <input className="input" type="number" min="1" max="36500" step="1" value={Number.isFinite(draft.retentionDays) ? draft.retentionDays : ""} onChange={(e) => patchDraft({ retentionDays: e.target.value === "" ? NaN : Number(e.target.value) })} />
              </label>
            </div>
            <div className="clip-setup-grid">
              <label className="field">
                <span className="field-label">{t("clips.hotkey")}</span>
                <input
                  className="input"
                  value={draft.hotkey}
                  placeholder={t("clips.hotkeyPlaceholder")}
                  spellCheck={false}
                  onChange={(e) => patchDraft({ hotkey: e.target.value })}
                  onKeyDown={(e) => {
                    // Hangul IME composition owns Enter until the syllable is committed.
                    if (composing(e) || e.key !== "Enter") return;
                    if (saving || !validDraft) return;
                    e.preventDefault();
                    void saveSettings();
                  }}
                />
              </label>
            </div>
            <p className="clip-setup-help">
              <Icon name="info" size={13} /> {t("clips.setupHelp")}
            </p>
            <p className="clip-setup-note">{t("clips.passwordNote")}</p>
            <div className="clip-setup-actions">
              <Button
                variant="soft"
                icon="check"
                loading={saving}
                disabled={!validDraft}
                onClick={() => void saveSettings()}
              >
                {t("clips.saveSettings")}
              </Button>
            </div>
          </div>
        )}
      </section>

      {connect && <ClipConnection close={() => setConnect(false)} />}
      <UploadQueue jobs={jobs} />
      <div className="clip-gallery-head">
        <h2>{t("clips.galleryTitle")}</h2>
        <div className="clip-gallery-tools">
          <div
            className="clip-filter"
            role="group"
            aria-label={t("clips.filterLabel")}
          >
            {filterOptions.map((option) => (
              <button
                key={option.value}
                type="button"
                className={`clip-filter-btn ${filter === option.value ? "active" : ""}`}
                aria-pressed={filter === option.value}
                data-game={option.value}
                onClick={() => setFilter(option.value)}
              >
                {option.label}
                <span className="clip-filter-count num">{option.n}</span>
              </button>
            ))}
          </div>
          <span className="clip-count num">
            {t("clips.countFmt", { n: visible.length })}
          </span>
        </div>
      </div>

      <div className="clip-filters">
        <div className="clip-tabs" role="group" aria-label={t("clips.galleryTitle")}>
          {(["all", "events", "manual", "archive"] as const).map((value) => <button key={value} className={`btn btn-sm ${tab === value ? "btn-soft" : "btn-ghost"}`} aria-pressed={tab === value} onClick={() => setTab(value)}>{t(tabLabels[value])}</button>)}
        </div>
        <label className="field clip-kind-filter"><span className="field-label">{t("clips.eventFilter")}</span>
          <select className="input" value={activeKind} onChange={(e) => setKind(e.target.value)}>
            <option value="">{t("clips.allKinds")}</option>
            {kinds.map((value) => <option key={value} value={value}>{clipKindLabel(t, value)}</option>)}
          </select>
        </label>
      </div>

      {loading ? (
        <div className="clip-grid">
          {[0, 1, 2].map((i) => (
            <div key={i} className="clip-card card clip-skeleton" />
          ))}
        </div>
      ) : loadFailed && clips.length === 0 ? (
        <Empty
          icon="clips"
          title={t("clips.loadError")}
          hint={t("clips.loadErrorHint")}
          action={
            <Button
              variant="primary"
              icon="refresh"
              onClick={() => void refresh()}
            >
              {t("clips.reload")}
            </Button>
          }
        />
      ) : clips.length === 0 ? (
        <Empty
          icon="clips"
          title={t("clips.emptyTitle")}
          hint={t("clips.emptyHint")}
          action={
            status?.replayBufferActive && (
              <Button
                variant="primary"
                icon="zap"
                loading={saving}
                onClick={() => void saveNow()}
              >
                {t("clips.saveNow")}
              </Button>
            )
          }
        />
      ) : visible.length === 0 ? (
        <Empty icon="clips" title={t("clips.noMatches")} hint={t("clips.noMatchesHint")} />
      ) : (
        <div className="clip-grid stagger">
          {visible.map((clip) => (
            <ClipCard
              key={clip.id}
              clip={clip}
              t={t}
              lang={lang}
              onOpen={() => setEditing(clip)}
              onReveal={(id) => void openOrReveal(id, true)}
              locked={Boolean(clip.pinned) || uploadHoldsClip(clip.id)}
              pinning={pinning !== null}
              extracting={extracting === clip.id}
              onPin={(clip) => void togglePin(clip)}
              onExtract={(id) => void extract(id)}
              onDelete={(id) => {
                if (clips.find((clip) => clip.id === id)?.pinned || uploadHoldsClip(id)) {
                  toast("info", t(clips.find((clip) => clip.id === id)?.pinned ? "clips.pinnedKeep" : "clips.keep"));
                  return;
                }
                setConfirmId(id);
              }}
            />
          ))}
        </div>
      )}

      {editing && (
        <ClipEditor
          key={editing.id}
          clip={editing}
          close={() => setEditing(null)}
          refresh={() => void refresh()}
        />
      )}
      <ConfirmModal open={cleanupOpen} onClose={() => setCleanupOpen(false)} onConfirm={() => void clean()}
        title={t("clips.cleanup")} body={t("clips.cleanupConfirm")} confirmLabel={t("clips.cleanup")} />
      <ConfirmModal
        open={confirmId !== null}
        onClose={() => setConfirmId(null)}
        onConfirm={() => {
          if (confirmId) void removeClip(confirmId);
        }}
        title={t("clips.deleteTitle")}
        body={t("clips.deleteConfirm")}
        confirmLabel={t("clips.delete")}
      />
    </div>
  );
}
