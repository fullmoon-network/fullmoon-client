import {
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { Badge, Button, IconButton, Modal } from "../components/ui";
import { Icon } from "../components/Icon";
import { openExternal } from "../core/client";
import type { Clip } from "../core/bindings";
import { connection, uploads, type Edit } from "../core/video";
import {
  cooldownRemaining,
  limitExhausted,
  metadataRejected,
  pending,
  validFields,
  type Job,
} from "../core/uploads";
import { composing } from "../core/keys";
import { useStore } from "../state/store";
import { useT } from "../i18n";
import {
  clipConnectionErrorLabel,
  clipGameLabel,
  clipJobStatusKey,
} from "./clipLabels";

const feed = "https://fullmoon.ink/clips";
export function useUploads() {
  return useSyncExternalStore(uploads.subscribe, uploads.snapshot);
}

function Connect({
  onSave,
  onCancel,
  replace = false,
}: {
  onSave: () => void;
  onCancel?: () => void;
  replace?: boolean;
}) {
  const { t } = useT();
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const locked = useUploads().some(pending);
  async function save(value: string) {
    setBusy(true);
    try {
      await connection(value);
      setToken("");
      onSave();
    } catch (e) {
      setError(String(e) === "token" ? "badToken" : "vault");
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="clip-form">
      <p>{t("clips.howConnect")}</p>
      <Button
        icon="external"
        onClick={() =>
          void openExternal(feed).catch(() => setError("linkError"))
        }
      >
        {t("clips.visit")}
      </Button>
      <label>
        {t("clips.tokenLabel")}
        <input
          className="input"
          type="password"
          autoComplete="off"
          spellCheck={false}
          placeholder="fmc_…"
          value={token}
          onChange={(e) => setToken(e.target.value)}
          onKeyDown={(e) => {
            // Hangul IME composition owns Enter until the syllable is committed.
            if (composing(e) || e.key !== "Enter") return;
            if (busy || locked || !token.trim()) return;
            e.preventDefault();
            void save(token.trim());
          }}
        />
      </label>
      <p className="clip-sub">{t(locked ? "clips.locked" : "clips.secret")}</p>
      {error && <p role="alert">{clipConnectionErrorLabel(t, error)}</p>}
      <div className="clip-edit-line">
        {onCancel && (
          <Button disabled={busy} variant="ghost" onClick={onCancel}>
            {t("common.cancel")}
          </Button>
        )}
        {replace && (
          <Button
            disabled={locked || busy}
            variant="ghost"
            onClick={() => void save("")}
          >
            {t("clips.disconnect")}
          </Button>
        )}
        <Button
          variant="primary"
          loading={busy}
          disabled={locked || !token.trim()}
          onClick={() => void save(token.trim())}
        >
          {t("clips.connect")}
        </Button>
      </div>
    </div>
  );
}

/** PUBG's clipStartUtc for the trimmed selection: the master's first frame
 *  plus the trim offset. Falls back to createdAt - duration when an older clip
 *  has no stamped start. */
function pubgClipStart(clip: Clip, edit: Edit): string {
  const stamped = clip.clipStartUtc ? Date.parse(clip.clipStartUtc) : NaN;
  const derived = Date.parse(clip.createdAt) - (clip.durationSec ?? 0) * 1000;
  const started = Number.isFinite(stamped) ? stamped : derived;
  if (!Number.isFinite(started)) return new Date().toISOString();
  return new Date(started + edit.start * 1000).toISOString();
}

export function PublishForm({
  clip,
  edit,
  back,
  close,
}: {
  clip: Clip;
  edit: Edit;
  back: () => void;
  close: () => void;
}) {
  const { t } = useT();
  const pubg = clip.game === "pubg";
  const [connected, setConnected] = useState<boolean>();
  /* "switch account" swaps the form for the token panel; the switch must be
     cancellable so the typed title/server/world are not lost */
  const [changing, setChanging] = useState(false);
  const [server, setServer] = useState("");
  const [world, setWorld] = useState("");
  const [map, setMap] = useState(clip.replay?.map ?? "");
  const [gameMode, setGameMode] = useState(clip.replay?.gameMode ?? "");
  const [title, setTitle] = useState("");
  useEffect(() => {
    void connection()
      .then(setConnected)
      .catch(() => setConnected(false));
  }, []);
  const duplicate = useUploads().some(
    (j) => pending(j) && j.publication.edit.id === edit.id,
  );
  const replay = clip.replay;
  const replayBits = replay
    ? [
        replay.kills !== null ? t("clips.replayKills", { n: replay.kills }) : "",
        replay.rank !== null ? t("clips.replayRank", { n: replay.rank }) : "",
        replay.totalPlayers !== null
          ? t("clips.replayPlayers", { n: replay.totalPlayers })
          : "",
      ].filter(Boolean)
    : [];
  const ready =
    !duplicate &&
    (pubg
      ? map.trim().length > 0 && gameMode.trim().length > 0
      : server.trim().length > 0 && world.trim().length > 0);
  function submit() {
    if (!ready) return;
    const common = {
      edit: { ...edit, cap: 300, codec: "h264" as const },
      title: title.trim(),
    };
    if (pubg) {
      uploads.add({
        ...common,
        game: "pubg",
        server: "",
        world: "",
        map: map.trim(),
        gameMode: gameMode.trim(),
        clipStartUtc: pubgClipStart(clip, edit),
        matchId: replay?.matchId ?? undefined,
      });
    } else {
      uploads.add({
        ...common,
        game: "minecraft",
        server: server.trim(),
        world: world.trim(),
      });
    }
    close();
    requestAnimationFrame(() =>
      document
        .querySelector(".clip-queue")
        ?.scrollIntoView({ block: "nearest" }),
    );
  }
  function onEnter(e: ReactKeyboardEvent<HTMLInputElement>) {
    // Hangul IME composition owns Enter until the syllable is committed.
    if (composing(e) || e.key !== "Enter") return;
    if (!ready) return;
    e.preventDefault();
    submit();
  }
  return (
    <div className="clip-form">
      <div className="clip-edit-line">
        <Button variant="ghost" onClick={back}>
          ‹ {t("clips.back")}
        </Button>
        <strong>
          {clipGameLabel(t, clip.game)} · {(edit.end - edit.start).toFixed(2)} s
        </strong>
      </div>
      {connected === undefined ? (
        <span className="spinner" />
      ) : connected === false || changing ? (
        <Connect
          onSave={() => {
            setChanging(false);
            setConnected(true);
          }}
          onCancel={connected ? () => setChanging(false) : undefined}
        />
      ) : (
        <>
          <label>
            {t("clips.headline")}
            <input
              className="input"
              value={title}
              maxLength={80}
              placeholder={t("clips.autoTitle")}
              onChange={(e) => setTitle(e.target.value)}
              onKeyDown={onEnter}
            />
          </label>
          {pubg ? (
            <div className="clip-places">
              <label>
                {t("clips.map")}
                <input
                  className="input"
                  value={map}
                  maxLength={60}
                  required
                  placeholder={t("clips.mapExample")}
                  onChange={(e) => setMap(e.target.value)}
                  onKeyDown={onEnter}
                />
              </label>
              <label>
                {t("clips.gameMode")}
                <input
                  className="input"
                  value={gameMode}
                  maxLength={40}
                  required
                  placeholder={t("clips.modeExample")}
                  onChange={(e) => setGameMode(e.target.value)}
                  onKeyDown={onEnter}
                />
              </label>
            </div>
          ) : (
            <div className="clip-places">
              <label>
                {t("clips.server")}
                <input
                  className="input"
                  value={server}
                  maxLength={40}
                  required
                  placeholder={t("clips.serverExample")}
                  onChange={(e) => setServer(e.target.value)}
                  onKeyDown={onEnter}
                />
              </label>
              <label>
                {t("clips.world")}
                <input
                  className="input"
                  value={world}
                  maxLength={60}
                  required
                  placeholder={t("clips.worldExample")}
                  onChange={(e) => setWorld(e.target.value)}
                  onKeyDown={onEnter}
                />
              </label>
            </div>
          )}
          {pubg && replayBits.length > 0 && (
            <p className="clip-sub clip-replay-meta" role="note">
              <Icon name="info" size={13} />{" "}
              {t("clips.replayMeta", {
                details: replayBits.join(" · "),
              })}
            </p>
          )}
          <p className="clip-sub">{t("clips.public")}</p>
          <div className="clip-edit-line">
            <Button variant="ghost" onClick={() => setChanging(true)}>
              {t("clips.change")}
            </Button>
            <Button
              variant="primary"
              disabled={duplicate || !ready}
              onClick={submit}
            >
              {t(duplicate ? "clips.queued" : "clips.publish")}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}

export function ClipConnection({ close }: { close: () => void }) {
  const { t } = useT();
  const [connected, setConnected] = useState(false);
  useEffect(() => {
    void connection()
      .then(setConnected)
      .catch(() => {});
  }, []);
  return (
    <Modal open title={t("clips.connectTitle")} onClose={close} width={470}>
      <Connect replace={connected} onSave={close} />
    </Modal>
  );
}

function ShareLink({ url }: { url: string }) {
  const { toast } = useStore();
  const { t } = useT();
  const link = useRef<HTMLInputElement>(null);
  async function copy(discord: boolean) {
    try {
      await navigator.clipboard.writeText(url);
    } catch {
      link.current?.focus();
      toast("info", t("clips.copyManual"));
      return;
    }
    if (discord) {
      try {
        await openExternal("https://discord.com/channels/@me");
      } catch {
        toast("info", t("clips.copied"));
        return;
      }
    }
    toast("success", t(discord ? "clips.paste" : "clips.copied"));
  }
  return (
    <>
      <input
        ref={link}
        aria-label={t("clips.shareLink")}
        readOnly
        value={url}
        className="input clip-url"
        onFocus={(e) => e.target.select()}
      />
      <IconButton
        icon="external"
        label={t("clips.viewPost")}
        onClick={() =>
          void openExternal(url).catch(() =>
            toast("error", t("clips.linkError")),
          )
        }
      />
      <Button size="sm" icon="copy" onClick={() => void copy(false)}>
        {t("clips.copyLink")}
      </Button>
      <Button size="sm" variant="primary" onClick={() => void copy(true)}>
        Discord
      </Button>
    </>
  );
}

/* A 400/415 rejection is deterministic, so the row keeps its stored job and
   lets the player fix the editable metadata instead of dismissing it. */
function EditUpload({ job, cancel }: { job: Job; cancel: () => void }) {
  const { t } = useT();
  const pubg = job.publication.game === "pubg";
  const [title, setTitle] = useState(job.publication.title);
  const [server, setServer] = useState(job.publication.server);
  const [world, setWorld] = useState(job.publication.world);
  const [map, setMap] = useState(job.publication.map ?? "");
  const [gameMode, setGameMode] = useState(job.publication.gameMode ?? "");
  const fields = {
    server: server.trim(),
    world: world.trim(),
    title: title.trim(),
    map: map.trim(),
    gameMode: gameMode.trim(),
  };
  const before = {
    server: job.publication.server.trim(),
    world: job.publication.world.trim(),
    map: (job.publication.map ?? "").trim(),
    gameMode: (job.publication.gameMode ?? "").trim(),
    title: job.publication.title.trim(),
  };
  const changed =
    fields.server !== before.server ||
    fields.world !== before.world ||
    fields.map !== before.map ||
    fields.gameMode !== before.gameMode ||
    fields.title !== before.title;
  const ready = changed && validFields(fields, pubg ? "pubg" : "minecraft");
  function submit() {
    if (!ready) return;
    if (uploads.retry(job, fields)) cancel();
  }
  function onEnter(e: ReactKeyboardEvent<HTMLInputElement>) {
    // Hangul IME composition owns Enter until the syllable is committed.
    if (composing(e) || e.key !== "Enter") return;
    if (!ready) return;
    e.preventDefault();
    submit();
  }
  return (
    <div className="clip-job-edit">
      <label>
        {t("clips.headline")}
        <input
          className="input"
          value={title}
          maxLength={80}
          autoFocus
          placeholder={t("clips.autoTitle")}
          onChange={(e) => setTitle(e.target.value)}
          onKeyDown={onEnter}
        />
      </label>
      {pubg ? (
        <div className="clip-places">
          <label>
            {t("clips.map")}
            <input
              className="input"
              value={map}
              maxLength={60}
              required
              placeholder={t("clips.mapExample")}
              onChange={(e) => setMap(e.target.value)}
              onKeyDown={onEnter}
            />
          </label>
          <label>
            {t("clips.gameMode")}
            <input
              className="input"
              value={gameMode}
              maxLength={40}
              required
              placeholder={t("clips.modeExample")}
              onChange={(e) => setGameMode(e.target.value)}
              onKeyDown={onEnter}
            />
          </label>
        </div>
      ) : (
        <div className="clip-places">
          <label>
            {t("clips.server")}
            <input
              className="input"
              value={server}
              maxLength={40}
              required
              onChange={(e) => setServer(e.target.value)}
              onKeyDown={onEnter}
            />
          </label>
          <label>
            {t("clips.world")}
            <input
              className="input"
              value={world}
              maxLength={60}
              required
              onChange={(e) => setWorld(e.target.value)}
              onKeyDown={onEnter}
            />
          </label>
        </div>
      )}
      <div className="clip-edit-line">
        <Button size="sm" variant="ghost" onClick={cancel}>
          {t("common.cancel")}
        </Button>
        <Button
          size="sm"
          variant="primary"
          disabled={!ready}
          onClick={submit}
        >
          {t("clips.saveRetry")}
        </Button>
      </div>
    </div>
  );
}

export function UploadQueue({ jobs }: { jobs: Job[] }) {
  const { t } = useT();
  const { game } = useStore();
  const [retry, setRetry] = useState<Job>();
  const [editing, setEditing] = useState<string>();
  const [now, setNow] = useState(() => Date.now());
  const anyCooling = jobs.some((j) => cooldownRemaining(j, now) > 0);
  useEffect(() => {
    if (!anyCooling) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [anyCooling]);
  if (!jobs.length) return null;
  return (
    <section className="clip-queue card">
      <h2>{t("clips.posts")}</h2>
      {jobs.map((j) => {
        const { server, world, map, gameMode, title, edit } = j.publication;
        const jobGame = j.publication.game ?? "minecraft";
        const place =
          jobGame === "pubg"
            ? `${map ?? ""} · ${gameMode ?? ""}`
            : `${server} · ${world}`;
        const active = j.state === "working";
        const waiting =
          active && !j.percent && ["starting", "running"].includes(game.state);
        const reconnect = j.error === "token" || j.error === "vault";
        const retrySmall = j.error === "limit" && edit.cap > 8;
        const exhausted = limitExhausted(j);
        const rejected = metadataRejected(j);
        const wait = cooldownRemaining(j, now);
        const cooling = wait > 0;
        const blocked = exhausted;
        const statusKey = clipJobStatusKey(j, game.state, cooling);
        return (
          <div className="clip-job" key={j.id} data-state={j.state}>
            <div className="clip-job-info">
              <strong>
                <Badge tone={jobGame === "pubg" ? "info" : "accent"}>
                  {clipGameLabel(t, jobGame)}
                </Badge>{" "}
                {title || place}
              </strong>
              <span role="status">
                {t(
                  statusKey,
                  cooling ? { seconds: Math.ceil(wait / 1000) } : undefined,
                )}{" "}
                {active && j.percent > 0 ? `${j.percent}%` : ""}
              </span>
              {active && !waiting && (
                <progress
                  max={100}
                  value={j.percent || undefined}
                  aria-label={t("clips.sending")}
                />
              )}
            </div>
            {pending(j) ? (
              <Button
                size="sm"
                variant="outline"
                disabled={j.state === "stopping"}
                onClick={() => uploads.cancel(j)}
              >
                {t("common.cancel")}
              </Button>
            ) : (
              <>
                {j.url ? (
                  <ShareLink url={j.url} />
                ) : rejected ? (
                  editing === j.id ? null : (
                    <Button size="sm" onClick={() => setEditing(j.id)}>
                      {t("clips.editFields")}
                    </Button>
                  )
                ) : blocked ? null : cooling ? (
                  <Button size="sm" disabled>
                    {t("clips.tryAgain")}
                  </Button>
                ) : (
                  <Button
                    size="sm"
                    onClick={() => (reconnect ? setRetry(j) : uploads.retry(j))}
                  >
                    {t(
                      reconnect
                        ? "clips.reconnect"
                        : retrySmall
                          ? "clips.smaller"
                          : "clips.tryAgain",
                    )}
                  </Button>
                )}
                <IconButton
                  icon="x"
                  label={t("clips.dismiss")}
                  onClick={() => uploads.dismiss(j)}
                />
                {editing === j.id && !j.url && (
                  <EditUpload
                    job={j}
                    cancel={() => setEditing(undefined)}
                  />
                )}
              </>
            )}
          </div>
        );
      })}
      {retry && (
        <Modal
          open
          title={t("clips.reconnect")}
          onClose={() => setRetry(undefined)}
        >
          <Connect
            onSave={() => {
              uploads.retry(retry);
              setRetry(undefined);
            }}
          />
        </Modal>
      )}
    </section>
  );
}
