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
import type { Clip, ClipGame, ClipSettings, ClipStatus } from "../core/bindings";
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
  locked,
  t,
  lang,
}: {
  clip: Clip;
  onOpen: (id: string) => void;
  onReveal: (id: string) => void;
  locked: boolean;
  onDelete: (id: string) => void;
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
            icon="trash"
            danger
            disabled={locked}
            label={t(locked ? "clips.keep" : "clips.delete")}
            onClick={() => onDelete(clip.id)}
          />
        </div>
      </div>
    </article>
  );
}

export function ClipsScreen() {
  const { toast } = useStore();
  const { t, lang } = useT();
  const jobs = useUploads();
  const [connect, setConnect] = useState(false);
  const [editing, setEditing] = useState<Clip | null>(null);
  const [clips, setClips] = useState<Clip[]>([]);
  const [status, setStatus] = useState<ClipStatus | null>(null);
  const [settings, setSettings] = useState<ClipSettings | null>(null);
  const [draft, setDraft] = useState<ClipSettings | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [replayBusy, setReplayBusy] = useState(false);
  const [setupOpen, setSetupOpen] = useState(false);
  const [confirmId, setConfirmId] = useState<string | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [filter, setFilter] = useState<"all" | ClipGame>("all");

  const refresh = useCallback(async () => {
    try {
      const [list, state] = await Promise.all([
        core.clips_list(),
        core.clips_status(),
      ]);
      setClips(list);
      setStatus(state);
    } catch {
      toast("error", t("clips.loadError"));
    }
  }, [t, toast]);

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
      void core
        .clips_status()
        .then(setStatus)
        .catch(() => {});
    }, 2500);
    const offSaved = core.on("clips://saved", (clip) => {
      setClips((prev) =>
        prev.some((c) => c.id === clip.id) ? prev : [clip, ...prev],
      );
      void refresh();
    });
    const offError = core.on("clips://error", () => {
      void core
        .clips_status()
        .then(setStatus)
        .catch(() => {});
    });
    return () => {
      clearInterval(timer);
      offSaved();
      offError();
    };
  }, [refresh]);

  const saveNow = async () => {
    setSaving(true);
    try {
      const clip = await core.clips_save();
      setClips((prev) => [clip, ...prev.filter((c) => c.id !== clip.id)]);
      toast("success", t("clips.savedToast"));
      const state = await core.clips_status().catch(() => null);
      if (state) setStatus(state);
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
    } catch (e) {
      toast("error", t("clips.retry"));
    } finally {
      setReplayBusy(false);
    }
  };

  const saveSettings = async () => {
    if (!draft) return;
    setSaving(true);
    try {
      const next = await core.clips_settings_set({
        enabled: draft.enabled,
        automatic: draft.automatic,
        hotkey: draft.hotkey.trim() || "F8",
      });
      setSettings(next);
      setDraft(next);
      setStatus(await core.clips_status());
      toast("success", t("clips.settingsSaved"));
    } catch (e) {
      toast("error", t("clips.invalid"));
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
    } catch {
      toast("error", t("clips.deleteError"));
    } finally {
      setDeleting(false);
    }
  };

  const obs = status?.obs ?? "disconnected";
  const obsTone = obs === "connected" ? "ok" : obs === "error" ? "err" : "dim";
  const gameCount = (game: ClipGame) =>
    clips.filter((c) => c.game === game).length;
  const visible =
    filter === "all" ? clips : clips.filter((c) => c.game === filter);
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
              status?.message === "preparing"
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

      <div className="clip-status" aria-live="polite">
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
      {status?.message && (
        <p className="clip-status-message">
          {t(
            status.message === "idle"
              ? "clips.idle"
              : status.message === "preparing"
                ? "clips.preparing"
                : "clips.retry",
          )}
        </p>
      )}

      <section className={`clip-setup card ${setupOpen ? "open" : ""}`}>
        <button
          className="clip-setup-toggle"
          aria-expanded={setupOpen}
          onClick={() => {
            if (!setupOpen && settings) setDraft(settings);
            setSetupOpen((v) => !v);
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
                onChange={(v) => patchDraft({ enabled: v })}
              />
            </div>
            <div className="clip-setup-row">
              <strong>{t("clips.automatic")}</strong>
              <Toggle
                checked={draft.automatic}
                onChange={(automatic) => patchDraft({ automatic })}
              />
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

      {loading ? (
        <div className="clip-grid">
          {[0, 1, 2].map((i) => (
            <div key={i} className="clip-card card clip-skeleton" />
          ))}
        </div>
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
        <Empty
          icon="clips"
          title={t("clips.filterEmptyTitle")}
          hint={t("clips.filterEmptyHint")}
          action={
            <Button variant="soft" onClick={() => setFilter("all")}>
              {t("clips.games.all")}
            </Button>
          }
        />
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
              locked={jobs.some(
                (j) => j.publication.edit.id === clip.id && j.state !== "done",
              )}
              onDelete={setConfirmId}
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
