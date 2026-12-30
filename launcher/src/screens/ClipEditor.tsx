import { useEffect, useRef, useState } from "react";
import { PublishForm } from "./ClipSocial";
import { clipKindLabel } from "./clipLabels";
import { Modal, Button } from "../components/ui";
import { useT } from "../i18n";
import { core, isRealCore } from "../core/client";
import type { Clip } from "../core/bindings";
import { exportCopy, preview, previewProxy, type Edit } from "../core/video";
import { useStore } from "../state/store";
import BRAND from "../brand";
import { ClipStudio } from "./ClipStudio";

type PreviewPhase = "native" | "proxy" | "failed";

export function ClipEditor({
  clip,
  close,
  refresh,
}: {
  clip: Clip;
  close: () => void;
  refresh: () => void;
}) {
  const { t } = useT();
  const { game, toast } = useStore();
  const video = useRef<HTMLVideoElement>(null);
  const [src, setSrc] = useState("");
  const [phase, setPhase] = useState<PreviewPhase>("native");
  const proxyTried = useRef(false);
  const proxySrc = useRef(false);
  const [length, setLength] = useState(clip.durationSec ?? 0);
  const [start, setStart] = useState(0);
  const [end, setEnd] = useState(length);
  const [cap, setCap] = useState(10);
  const [codec, setCodec] = useState<Edit["codec"]>("h264");
  const [publish, setPublish] = useState<Edit | null>(null);
  const [studio, setStudio] = useState(false);
  const [busy, setBusy] = useState(false);
  const playing = ["starting", "running"].includes(game.state);
  const edit = { id: clip.id, start, end, cap, codec };
  /* Both local copy and SNS publish share the core's 0.25..600 s edit bound. */
  const validRange = length > 0 && end - start >= 0.25 && end - start <= 600;
  useEffect(() => {
    if (!isRealCore || phase === "failed") return;
    let live = true;
    if (phase === "proxy") setSrc("");
    void (phase === "proxy" ? previewProxy(clip.id) : preview(clip.id))
      .then((url) => {
        if (live) {
          if (phase === "proxy") proxySrc.current = true;
          setSrc(url);
        }
      })
      .catch(() => {
        if (live) setPhase(phase === "native" ? "proxy" : "failed");
      });
    return () => {
      live = false;
    };
  }, [clip.id, phase]);
  useEffect(
    () => () => {
      if (src.startsWith("blob:")) URL.revokeObjectURL(src);
    },
    [src],
  );
  function seek(value: number) {
    if (video.current) video.current.currentTime = value;
  }
  async function save() {
    setBusy(true);
    try {
      await exportCopy(edit);
      toast("success", t("clips.exported"));
      refresh();
    } catch {
      toast("error", t("clips.exportError"));
    } finally {
      setBusy(false);
    }
  }
  const kindLabel = (kind: string) => clipKindLabel(t, kind);
  const replayBits = clip.replay
    ? [
        clip.replay.map,
        clip.replay.gameMode,
        clip.replay.kills !== null
          ? t("clips.replayKills", { n: clip.replay.kills })
          : "",
        clip.replay.rank !== null
          ? t("clips.replayRank", { n: clip.replay.rank })
          : "",
      ].filter(Boolean)
    : [];
  if (studio)
    return (
      <ClipStudio
        clip={clip}
        close={() => setStudio(false)}
        refresh={refresh}
        onShare={(rendered) => {
          refresh();
          setStudio(false);
          setPublish({
            id: rendered.id,
            start: 0,
            end: rendered.durationSec ?? length ?? 1,
            cap: 300,
            codec: "h264",
          });
        }}
      />
    );
  if (publish)
    return (
      <Modal open onClose={close} title={t("clips.share")} width={520}>
        <PublishForm
          edit={publish}
          clip={clip}
          back={() => setPublish(null)}
          close={close}
        />
      </Modal>
    );
  return (
    <Modal open onClose={close} title={t("clips.edit")} width={720}>
      <div className="clip-editor">
        {!isRealCore && (
          <input
            aria-label={t("clips.open")}
            type="file"
            accept="video/*"
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (file) {
                setPhase("native");
                setSrc(URL.createObjectURL(file));
              }
            }}
          />
        )}
        <div className="clip-video-frame">
          {phase === "failed" ? (
            <div className="clip-preview-failed" role="alert">
              <p>{t("clips.previewError")}</p>
              <Button
                icon="external"
                onClick={() => {
                  void core.clips_open(clip.id).catch(() => {
                    toast("error", t("clips.openError"));
                  });
                }}
              >
                {t("clips.external")}
              </Button>
            </div>
          ) : (
            <>
              <video
                ref={video}
                src={src || undefined}
                controls
                playsInline
                preload="metadata"
                aria-busy={phase === "proxy" && !src}
                onError={() => {
                  if (!src) return;
                  if (phase === "native") {
                    if (isRealCore && !proxyTried.current) {
                      proxyTried.current = true;
                      proxySrc.current = false;
                      setSrc("");
                      setPhase("proxy");
                    } else if (!isRealCore) {
                      setPhase("failed");
                    }
                  } else if (phase === "proxy" && proxySrc.current) {
                    setPhase("failed");
                  }
                }}
                onLoadedMetadata={({ currentTarget: v }) => {
                  if (Number.isFinite(v.duration)) {
                    setLength(v.duration);
                    setEnd((old) => (old ? Math.min(old, v.duration) : v.duration));
                    v.currentTime = start;
                  }
                }}
                onPlay={({ currentTarget: v }) => {
                  if (v.currentTime < start || v.currentTime >= end)
                    v.currentTime = start;
                }}
                onTimeUpdate={({ currentTarget: v }) => {
                  if (!v.paused && v.currentTime >= end) {
                    v.pause();
                    v.currentTime = start;
                  }
                }}
              />
              {phase === "proxy" && !src && (
                <span className="clip-preview-loading" role="status">
                  <span className="spinner" />
                  <span>{t("clips.preparingPreview")}</span>
                </span>
              )}
            </>
          )}
        </div>
        {clip.game === "pubg" && replayBits.length > 0 && (
          <p className="clip-sub clip-replay-meta" role="note">
            {t("clips.replayMeta", { details: replayBits.join(" · ") })}
          </p>
        )}
        <div className="clip-edit-line">
          <strong>{t("clips.trim")}</strong>
          <span className="num">
            {start.toFixed(2)} – {end.toFixed(2)} · {(end - start).toFixed(2)} s
          </span>
        </div>
        <div className="clip-track">
          <div
            style={{
              left: `${(start / (length || 1)) * 100}%`,
              width: `${((end - start) / (length || 1)) * 100}%`,
            }}
          />
          {clip.events?.map((m, i) => (
            <button
              key={i}
              title={kindLabel(m.kind)}
              aria-label={`${kindLabel(m.kind)} ${m.offsetS.toFixed(1)}`}
              style={{
                left: `${Math.min(100, (m.offsetS / (length || 1)) * 100)}%`,
              }}
              onClick={() => seek(m.offsetS)}
            />
          ))}
        </div>
        <label>
          {t("clips.from")}
          <input
            type="range"
            min={0}
            max={length}
            step={0.05}
            value={start}
            onChange={(e) => {
              const at = Math.max(0, Math.min(+e.target.value, end - 0.25));
              setStart(at);
              seek(at);
            }}
          />
        </label>
        <label>
          {t("clips.to")}
          <input
            type="range"
            min={0}
            max={length}
            step={0.05}
            value={end}
            onChange={(e) => {
              const at = Math.min(
                length,
                Math.max(+e.target.value, start + 0.25),
              );
              setEnd(at);
              seek(at);
            }}
          />
        </label>
        <div className="clip-edit-line">
          <select
            className="input"
            value={cap}
            aria-label={t("clips.limit")}
            onChange={(e) => setCap(+e.target.value)}
          >
            {[8, 10, 25, 300].map((n) => (
              <option key={n} value={n}>
                {n === 300 ? BRAND.name : "Discord"} · {n} MB
              </option>
            ))}
          </select>
          <select
            className="input"
            aria-label={t("clips.format")}
            value={codec}
            onChange={(e) => setCodec(e.target.value as Edit["codec"])}
          >
            <option value="h264">{t("clips.codecs.h264")}</option>
            <option value="hevc">{t("clips.codecs.hevc")}</option>
            <option value="av1">{t("clips.codecs.av1")}</option>
          </select>
          <Button
            variant="soft"
            loading={busy}
            disabled={!isRealCore || !validRange}
            onClick={() => void save()}
          >
            {t("clips.copy")}
          </Button>
          <Button
            variant="primary"
            disabled={busy || !isRealCore || !validRange}
            onClick={() => setPublish(edit)}
          >
            {t("clips.share")}
          </Button>
        </div>
        <div className="clip-studio-entry">
          <div>
            <strong>{t("studio.title")}</strong>
            <span>{t("studio.openHint")}</span>
          </div>
          <Button
            variant="soft"
            icon="clips"
            onClick={() => setStudio(true)}
            data-clip-studio-open
          >
            {t("studio.open")}
          </Button>
        </div>
        <p className="clip-sub" role="status">
          {t(playing ? "clips.deferred" : "clips.preserve")}
        </p>
      </div>
    </Modal>
  );
}
