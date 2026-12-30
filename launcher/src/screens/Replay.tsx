import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { Icon } from "../components/Icon";
import { Button, Empty } from "../components/ui";
import { core } from "../core/client";
import type {
  Clip,
  ReplayCameraPreset,
  ReplayInspection,
  ReplayMarker,
  ReplayMediaItem,
  ReplayStudioHandoff,
} from "../core/bindings";
import { play as cue } from "../core/uiSounds";
import { useT } from "../i18n";
import { useStore } from "../state/store";
import { ClipStudio } from "./ClipStudio";

const PRESETS: Array<{
  id: ReplayCameraPreset;
  labelKey: string;
  descKey: string;
}> = [
  { id: "orbit", labelKey: "replay.presetOrbit", descKey: "replay.presetOrbitDesc" },
  { id: "follow", labelKey: "replay.presetFollow", descKey: "replay.presetFollowDesc" },
  { id: "cinematic-pan", labelKey: "replay.presetCinematicPan", descKey: "replay.presetCinematicPanDesc" },
  { id: "dramatic-zoom", labelKey: "replay.presetSlowZoom", descKey: "replay.presetSlowZoomDesc" },
];

interface CameraNotice {
  tone: "success" | "error" | "info";
  text: string;
}

interface StudioSession {
  handoff: ReplayStudioHandoff;
  clip: Clip;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function pad2(value: number): string {
  return String(Math.floor(value)).padStart(2, "0");
}

function formatTime(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms) || ms < 0) return "--:--";
  const total = Math.floor(ms / 1000);
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  return hours > 0 ? `${hours}:${pad2(minutes)}:${pad2(seconds)}` : `${pad2(minutes)}:${pad2(seconds)}`;
}

function markerPercent(timeMs: number, durationMs: number): number {
  if (!Number.isFinite(timeMs) || !Number.isFinite(durationMs) || durationMs <= 0) return 0;
  return clamp(timeMs / durationMs, 0, 1) * 100;
}

function posterTone(id: string): number {
  let hash = 0;
  for (const char of id) hash = (Math.imul(31, hash) + char.charCodeAt(0)) | 0;
  return Math.abs(hash) % 3;
}

function friendlyError(
  error: unknown,
  fallbackKey: string,
  t: (key: string, vars?: Record<string, string | number>) => string,
): string {
  const raw = String(error ?? "").toLowerCase();
  if (/read.?only|permission|denied|access is denied|not permitted/.test(raw)) {
    return t("replay.readOnly");
  }
  return t(fallbackKey);
}

function useReplayThumbnail(item: ReplayMediaItem | null, preferred: string | null = null): string | null {
  const [url, setUrl] = useState<string | null>(preferred);
  const itemId = item?.id ?? null;
  const hasThumbnail = item?.hasThumbnail ?? false;
  useEffect(() => {
    let live = true;
    if (preferred) {
      setUrl(preferred);
      return () => {
        live = false;
      };
    }
    setUrl(null);
    if (!itemId || !hasThumbnail) {
      return () => {
        live = false;
      };
    }
    void core
      .replaymod_thumbnail(itemId)
      .then((next) => {
        if (live) setUrl(next);
      })
      .catch(() => {
        if (live) setUrl(null);
      });
    return () => {
      live = false;
    };
  }, [itemId, hasThumbnail, preferred]);
  return url;
}

function ReplayPoster({
  item,
  thumb,
  detail = false,
  label,
}: {
  item: ReplayMediaItem;
  thumb: string | null;
  detail?: boolean;
  label?: string;
}) {
  const [failed, setFailed] = useState(false);
  useEffect(() => setFailed(false), [thumb]);
  const showImage = Boolean(thumb) && !failed;
  return (
    <span
      className={`replay-poster ${detail ? "is-detail" : ""}`}
      data-kind={item.kind}
      data-tone={posterTone(item.id)}
      aria-hidden={showImage ? undefined : true}
    >
      {showImage ? (
        <img src={thumb ?? ""} alt={detail ? label ?? "" : ""} onError={() => setFailed(true)} draggable={false} />
      ) : (
        <>
          <span className="replay-poster-gridlines" />
          <span className="replay-poster-moon" />
          <span className="replay-poster-ridge replay-poster-ridge-a" />
          <span className="replay-poster-ridge replay-poster-ridge-b" />
          <span className="replay-poster-ground" />
        </>
      )}
    </span>
  );
}

function ReplayCard({
  item,
  selected,
  sourceText,
  onSelect,
  onKeyDown,
}: {
  item: ReplayMediaItem;
  selected: boolean;
  sourceText: string;
  onSelect: () => void;
  onKeyDown: (event: ReactKeyboardEvent<HTMLButtonElement>) => void;
}) {
  const { t } = useT();
  const thumb = useReplayThumbnail(item);
  const kindText = t(item.kind === "video" ? "replay.kindVideo" : "replay.kindRecording");
  const highlightText = t("replay.highlightCount", { n: item.markerCount });
  return (
    <button
      type="button"
      className={`replay-card ${selected ? "is-selected" : ""} ${item.readable ? "" : "is-unreadable"}`}
      aria-pressed={selected}
      data-replay-card={item.id}
      data-selected={selected ? "true" : undefined}
      onClick={onSelect}
      onKeyDown={onKeyDown}
    >
      <span className="replay-card-thumb">
        <ReplayPoster item={item} thumb={thumb} />
        <span className="replay-card-duration num">{formatTime(item.durationMs)}</span>
        <span className="replay-card-kind">
          <Icon name={item.kind === "video" ? "play" : "replay"} size={10} />
          {kindText}
        </span>
      </span>
      <span className="replay-card-body">
        <span className="replay-card-title">{item.readable ? item.name : t("replay.unreadable")}</span>
        <span className="replay-card-source">{item.readable ? sourceText : t("replay.unreadableHint")}</span>
        <span className="replay-card-foot">
          <Icon name={item.readable ? "star" : "info"} size={11} />
          <span>{item.readable ? highlightText : t("replay.unreadable")}</span>
        </span>
      </span>
    </button>
  );
}

function PresetGlyph({ id }: { id: ReplayCameraPreset }) {
  if (id === "orbit") {
    return (
      <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
        <path d="M19.8 11.6a7.8 7.8 0 1 1-2.28-5.52" />
        <path d="M19.6 4.2v3.8h-3.8" />
        <circle cx="12" cy="12" r="2.1" />
        <path d="M12 6.8v1.1M12 16.1v1.1M6.8 12h1.1M16.1 12h1.1" />
      </svg>
    );
  }
  if (id === "follow") {
    return (
      <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
        <path d="M4 13.4 9.2 8l4 3.5 6.8-5.6" />
        <path d="M15.6 5.9H20v4.5" />
        <circle cx="9.2" cy="8" r="1.8" fill="currentColor" stroke="none" />
        <path d="M4.6 18.4h14.8" />
      </svg>
    );
  }
  if (id === "cinematic-pan") {
    return (
      <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
        <rect x="4" y="6.4" width="16" height="11.2" rx="1.2" />
        <path d="M8.2 12h7.6M8.2 12l2.4-2.4M8.2 12l2.4 2.4M15.8 12l-2.4-2.4M15.8 12l-2.4 2.4" />
      </svg>
    );
  }
  return (
    <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <rect x="4" y="6.4" width="16" height="11.2" rx="1.2" />
      <path d="M9 12h6M9 12l2.1-2.1M9 12l2.1 2.1M15 12l-2.1-2.1M15 12l-2.1 2.1" />
      <circle cx="12" cy="12" r="1.2" fill="currentColor" stroke="none" />
    </svg>
  );
}

export function ReplayScreen() {
  const { t } = useT();
  const { toast } = useStore();
  const [items, setItems] = useState<ReplayMediaItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [inspection, setInspection] = useState<ReplayInspection | null>(null);
  const [inspectionLoading, setInspectionLoading] = useState(false);
  const [inspectionError, setInspectionError] = useState(false);
  const [inspectionNonce, setInspectionNonce] = useState(0);
  const [playheadMs, setPlayheadMs] = useState(0);
  const [activeMarkerIndex, setActiveMarkerIndex] = useState(-1);
  const [presetBusy, setPresetBusy] = useState<ReplayCameraPreset | null>(null);
  const [appliedPreset, setAppliedPreset] = useState<ReplayCameraPreset | null>(null);
  const [cameraNotice, setCameraNotice] = useState<CameraNotice | null>(null);
  const [srNotice, setSrNotice] = useState("");
  const [restoring, setRestoring] = useState(false);
  const [studioBusy, setStudioBusy] = useState(false);
  const [revealing, setRevealing] = useState(false);
  const [studioSession, setStudioSession] = useState<StudioSession | null>(null);
  const [bridgeHighlights, setBridgeHighlights] = useState(0);
  const [bridgeBusy, setBridgeBusy] = useState(false);
  const [rangeStartMs, setRangeStartMs] = useState<number | null>(null);
  const [rangeEndMs, setRangeEndMs] = useState<number | null>(null);
  const [rangeOpen, setRangeOpen] = useState(false);
  const [rangeDraftStartMs, setRangeDraftStartMs] = useState(0);
  const [rangeDraftEndMs, setRangeDraftEndMs] = useState(0);
  const inspectSeq = useRef(0);
  const bridgeSeq = useRef(0);
  const listRef = useRef<HTMLDivElement>(null);
  const rangeRef = useRef<HTMLSpanElement>(null);
  const rangeTriggerRef = useRef<HTMLButtonElement>(null);
  const rangeStartRef = useRef<HTMLInputElement>(null);
  const scrubRef = useRef(false);

  const selectedItem = useMemo(
    () => items.find((item) => item.id === selectedId) ?? null,
    [items, selectedId],
  );
  const viewItem = inspection?.item ?? selectedItem;
  const markers = inspection?.markers ?? [];
  const durationMs = viewItem?.durationMs ?? 0;
  const activeMarker: ReplayMarker | null =
    activeMarkerIndex >= 0 && activeMarkerIndex < markers.length ? markers[activeMarkerIndex] : null;
  const playheadPct = durationMs > 0 ? clamp(playheadMs / durationMs, 0, 1) * 100 : 0;
  const rangeActive =
    rangeStartMs !== null &&
    rangeEndMs !== null &&
    durationMs > 0 &&
    (rangeStartMs > 0 || rangeEndMs < durationMs);
  const rangeStartValue = rangeStartMs ?? 0;
  const rangeEndValue = rangeEndMs ?? durationMs;
  const rangeStartPct = rangeActive ? markerPercent(rangeStartValue, durationMs) : 0;
  const rangeEndPct = rangeActive ? markerPercent(rangeEndValue, durationMs) : 100;
  const rangeStep = Math.max(100, Math.min(1000, Math.floor(Math.max(0, durationMs) / 10))) || 1000;
  const rangeDraftStartPct = durationMs > 0 ? clamp(rangeDraftStartMs / durationMs, 0, 1) * 100 : 0;
  const rangeDraftEndPct = durationMs > 0 ? clamp(rangeDraftEndMs / durationMs, 0, 1) * 100 : 0;
  const detailThumb = useReplayThumbnail(viewItem, inspection?.thumbnailDataUrl ?? null);
  const showDetail = Boolean(viewItem) && !inspectionLoading && !inspectionError;

  const sourceText = useCallback(
    (item: ReplayMediaItem): string => {
      if (item.kind === "video") return t("replay.sourceVideo");
      if (item.serverName) return t("replay.sourceServer", { server: item.serverName });
      if (inspection?.item.id === item.id && inspection.metadata?.singleplayer) return t("replay.sourceSingle");
      return t("replay.sourceLocal");
    },
    [inspection?.item.id, inspection?.metadata?.singleplayer, t],
  );

  const loadList = useCallback(
    async (announce = false) => {
      setLoading(true);
      try {
        const list = await core.replaymod_list();
        setItems(list);
        setLoadError(false);
        setSelectedId((previous) => {
          if (previous && list.some((item) => item.id === previous)) return previous;
          return list.find((item) => item.readable)?.id ?? list[0]?.id ?? null;
        });
        setInspectionNonce((value) => value + 1);
      } catch {
        setLoadError(true);
        if (announce) toast("error", t("replay.loadError"));
      } finally {
        setLoading(false);
      }
    },
    [t, toast],
  );

  useEffect(() => {
    void loadList();
  }, [loadList]);

  useEffect(() => {
    const seq = ++inspectSeq.current;
    setInspection(null);
    setInspectionError(false);
    setAppliedPreset(null);
    setCameraNotice(null);
    setSrNotice("");
    setActiveMarkerIndex(-1);
    setPlayheadMs(0);
    setRangeStartMs(null);
    setRangeEndMs(null);
    setRangeOpen(false);
    if (!selectedItem) {
      setInspectionLoading(false);
      return;
    }
    if (!selectedItem.readable) {
      setInspectionLoading(false);
      return;
    }
    setInspectionLoading(true);
    void core
      .replaymod_inspect(selectedItem.id)
      .then((next) => {
        if (seq !== inspectSeq.current) return;
        setInspection(next);
        const firstMarker = next.markers[0];
        setActiveMarkerIndex(firstMarker ? 0 : -1);
        setPlayheadMs(firstMarker?.timeMs ?? 0);
        setInspectionError(false);
      })
      .catch(() => {
        if (seq !== inspectSeq.current) return;
        setInspection(null);
        setInspectionError(true);
      })
      .finally(() => {
        if (seq === inspectSeq.current) setInspectionLoading(false);
      });
  }, [selectedItem?.id, selectedItem?.readable, inspectionNonce]);

  useEffect(() => {
    const seq = ++bridgeSeq.current;
    setBridgeHighlights(0);
    if (!selectedItem || selectedItem.kind !== "recording" || !selectedItem.readable) return;
    void core
      .replaymod_bridge_status()
      .then((snapshot) => {
        if (seq !== bridgeSeq.current) return;
        const count = snapshot.active
          ? snapshot.events.filter((event) => event.type === "highlight").length
          : 0;
        setBridgeHighlights(count);
      })
      .catch(() => {
        if (seq === bridgeSeq.current) setBridgeHighlights(0);
      });
  }, [inspectionNonce, selectedItem?.id, selectedItem?.kind, selectedItem?.readable]);

  useEffect(() => {
    if (!rangeOpen) return;
    const closeOutside = (event: PointerEvent) => {
      if (!rangeRef.current?.contains(event.target as Node)) setRangeOpen(false);
    };
    document.addEventListener("pointerdown", closeOutside);
    return () => document.removeEventListener("pointerdown", closeOutside);
  }, [rangeOpen]);

  useEffect(() => {
    if (rangeOpen) requestAnimationFrame(() => rangeStartRef.current?.focus());
  }, [rangeOpen]);

  const patchItem = useCallback((id: string, patch: Partial<ReplayMediaItem>) => {
    setItems((previous) => previous.map((item) => (item.id === id ? { ...item, ...patch } : item)));
    setInspection((previous) =>
      previous && previous.item.id === id
        ? { ...previous, item: { ...previous.item, ...patch } }
        : previous,
    );
  }, []);

  const scrubTo = useCallback(
    (rawMs: number) => {
      const next = clamp(rawMs, 0, Math.max(0, durationMs));
      setPlayheadMs(next);
      if (!markers.length) {
        setActiveMarkerIndex(-1);
        return;
      }
      let nearest = -1;
      let best = Number.POSITIVE_INFINITY;
      markers.forEach((marker, index) => {
        const distance = Math.abs(marker.timeMs - next);
        if (distance < best) {
          best = distance;
          nearest = index;
        }
      });
      const tolerance = Math.max(1500, durationMs * 0.025);
      setActiveMarkerIndex(best <= tolerance ? nearest : -1);
    },
    [durationMs, markers],
  );

  const jumpToMarker = useCallback((index: number) => {
    const marker = markers[index];
    if (!marker) return;
    cue("confirm");
    setPlayheadMs(clamp(marker.timeMs, 0, Math.max(0, durationMs)));
    setActiveMarkerIndex(index);
    setSrNotice(t("replay.markerJumped", { label: marker.label }));
  }, [durationMs, markers, t]);

  const seekFromPointer = useCallback(
    (event: ReactPointerEvent<HTMLDivElement>) => {
      const rect = event.currentTarget.getBoundingClientRect();
      if (rect.width <= 0) return;
      const pct = clamp((event.clientX - rect.left) / rect.width, 0, 1);
      scrubTo(pct * durationMs);
    },
    [durationMs, scrubTo],
  );

  const handleTimelineKey = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      if (!durationMs) return;
      if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
        event.preventDefault();
        scrubTo(playheadMs + (event.key === "ArrowLeft" ? -1000 : 1000));
      } else if (event.key === "Home") {
        event.preventDefault();
        scrubTo(0);
      } else if (event.key === "End") {
        event.preventDefault();
        scrubTo(durationMs);
      }
    },
    [durationMs, playheadMs, scrubTo],
  );

  const openRangePicker = useCallback(() => {
    if (!durationMs) return;
    setRangeDraftStartMs(rangeStartMs ?? 0);
    setRangeDraftEndMs(rangeEndMs ?? durationMs);
    setRangeOpen(true);
  }, [durationMs, rangeEndMs, rangeStartMs]);

  const closeRangePicker = useCallback((returnFocus = true) => {
    setRangeOpen(false);
    if (returnFocus) requestAnimationFrame(() => rangeTriggerRef.current?.focus());
  }, []);

  const changeDraftStart = useCallback(
    (value: number) => {
      setRangeDraftStartMs(clamp(value, 0, Math.max(0, rangeDraftEndMs - rangeStep)));
    },
    [rangeDraftEndMs, rangeStep],
  );

  const changeDraftEnd = useCallback(
    (value: number) => {
      setRangeDraftEndMs(clamp(value, Math.min(durationMs, rangeDraftStartMs + rangeStep), durationMs));
    },
    [durationMs, rangeDraftStartMs, rangeStep],
  );

  const resetRange = useCallback(() => {
    setRangeStartMs(null);
    setRangeEndMs(null);
    setRangeDraftStartMs(0);
    setRangeDraftEndMs(durationMs);
    setCameraNotice({ tone: "info", text: t("replay.rangeCleared") });
    closeRangePicker();
  }, [closeRangePicker, durationMs, t]);

  const confirmRange = useCallback(() => {
    const maxStart = Math.max(0, durationMs - rangeStep);
    const start = clamp(Math.round(rangeDraftStartMs), 0, maxStart);
    const end = clamp(Math.round(rangeDraftEndMs), Math.min(durationMs, start + rangeStep), durationMs);
    if (start <= 0 && end >= durationMs) {
      setRangeStartMs(null);
      setRangeEndMs(null);
      setCameraNotice({ tone: "info", text: t("replay.rangeCleared") });
    } else {
      setRangeStartMs(start);
      setRangeEndMs(end);
      setCameraNotice({
        tone: "info",
        text: t("replay.rangeChosen", { start: formatTime(start), end: formatTime(end) }),
      });
    }
    closeRangePicker();
  }, [closeRangePicker, durationMs, rangeDraftEndMs, rangeDraftStartMs, rangeStep, t]);

  const applyPreset = useCallback(
    async (preset: ReplayCameraPreset) => {
      if (!viewItem || viewItem.kind !== "recording" || !viewItem.readable || presetBusy || restoring || bridgeBusy) return;
      cue("confirm");
      setPresetBusy(preset);
      setRangeOpen(false);
      setCameraNotice({ tone: "info", text: t("replay.applying") });
      try {
        const result = await core.replaymod_apply_preset({
          id: viewItem.id,
          preset,
          ...(rangeActive && rangeStartMs !== null && rangeEndMs !== null
            ? { startMs: rangeStartMs, endMs: rangeEndMs }
            : {}),
        });
        const label = t(PRESETS.find((entry) => entry.id === preset)?.labelKey ?? "replay.cameraReady");
        setAppliedPreset(preset);
        patchItem(viewItem.id, {
          hasBackup: viewItem.hasBackup || result.backupPath !== null,
          cameraKeyframeCount: result.cameraKeyframes,
          markerCount: viewItem.markerCount + result.markersAdded,
        });
        setCameraNotice({
          tone: "success",
          text: rangeActive
            ? t("replay.appliedRange", {
                name: label,
                start: formatTime(rangeStartValue),
                end: formatTime(rangeEndValue),
              })
            : t("replay.applied", { name: label }),
        });
      } catch (error) {
        setCameraNotice({ tone: "error", text: friendlyError(error, "replay.presetError", t) });
      } finally {
        setPresetBusy(null);
      }
    },
    [
      bridgeBusy,
      patchItem,
      presetBusy,
      rangeActive,
      rangeEndMs,
      rangeEndValue,
      rangeStartMs,
      rangeStartValue,
      restoring,
      t,
      viewItem,
    ],
  );

  const restoreCamera = useCallback(async () => {
    if (!viewItem || viewItem.kind !== "recording" || !viewItem.readable || restoring || presetBusy || bridgeBusy) return;
    cue("confirm");
    setRestoring(true);
    setCameraNotice({ tone: "info", text: t("replay.restoring") });
    try {
      const result = await core.replaymod_restore_camera(viewItem.id);
      setAppliedPreset(null);
      patchItem(viewItem.id, { cameraKeyframeCount: result.cameraKeyframes });
      setCameraNotice({ tone: "success", text: t("replay.restored") });
    } catch (error) {
      setCameraNotice({ tone: "error", text: friendlyError(error, "replay.restoreError", t) });
    } finally {
      setRestoring(false);
    }
  }, [bridgeBusy, patchItem, presetBusy, restoring, t, viewItem]);

  const loadBridgeHighlights = useCallback(async () => {
    if (
      !viewItem ||
      viewItem.kind !== "recording" ||
      !viewItem.readable ||
      bridgeBusy ||
      presetBusy ||
      restoring
    ) {
      return;
    }
    cue("confirm");
    setBridgeBusy(true);
    setCameraNotice({ tone: "info", text: t("replay.bridgeApplying") });
    try {
      const result = await core.replaymod_bridge_apply(viewItem.id);
      patchItem(viewItem.id, {
        hasBackup: viewItem.hasBackup || result.backupPath !== null,
        markerCount: viewItem.markerCount + result.highlightsAdded,
        ...(result.preset ? { cameraKeyframeCount: result.cameraKeyframes } : {}),
      });
      if (result.preset) setAppliedPreset(result.preset);
      const refreshed = await core.replaymod_inspect(viewItem.id);
      setInspection(refreshed);
      const firstMarker = refreshed.markers[0];
      setActiveMarkerIndex(firstMarker ? 0 : -1);
      setPlayheadMs(firstMarker?.timeMs ?? 0);
      setCameraNotice({
        tone: "success",
        text:
          result.highlightsAdded > 0 && result.preset
            ? t("replay.bridgeAppliedCamera", { n: result.highlightsAdded })
            : result.highlightsAdded > 0
              ? t("replay.bridgeApplied", { n: result.highlightsAdded })
              : result.preset
                ? t("replay.bridgeAppliedCameraOnly")
                : t("replay.bridgeAppliedAll"),
      });
    } catch (error) {
      setCameraNotice({ tone: "error", text: friendlyError(error, "replay.bridgeError", t) });
    } finally {
      setBridgeBusy(false);
    }
  }, [bridgeBusy, patchItem, presetBusy, restoring, t, viewItem]);

  const openFolder = useCallback(async () => {
    if (revealing) return;
    setRevealing(true);
    try {
      await core.replaymod_reveal(selectedItem?.id ?? null);
    } catch {
      toast("error", t("replay.revealError"));
    } finally {
      setRevealing(false);
    }
  }, [revealing, selectedItem?.id, t, toast]);

  const sendToStudio = useCallback(async () => {
    if (!viewItem || !viewItem.readable || studioBusy) return;
    cue("confirm");
    setStudioBusy(true);
    try {
      const handoff = await core.replaymod_send_to_studio({ id: viewItem.id });
      if (handoff.item.kind === "video" && handoff.mediaBin.assets.length === 0) {
        throw new Error("media bin was empty");
      }
      const clip: Clip = {
        id: `replay-${handoff.item.id}`,
        path: handoff.item.path,
        game: "minecraft",
        thumbnailPath: null,
        createdAt: new Date(handoff.item.recordedAtMs ?? Date.now()).toISOString(),
        durationSec: (handoff.item.durationMs ?? 0) / 1000,
        sizeBytes: handoff.item.sizeBytes,
        events: handoff.markers.map((marker) => ({ kind: marker.kind, offsetS: marker.time })),
        replay: null,
      };
      setStudioSession({ handoff, clip });
    } catch {
      toast("error", t("replay.sendError"));
    } finally {
      setStudioBusy(false);
    }
  }, [studioBusy, t, toast, viewItem]);

  const moveCardFocus = useCallback((event: ReactKeyboardEvent<HTMLButtonElement>) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const cards = [...(listRef.current?.querySelectorAll<HTMLButtonElement>("[data-replay-card]") ?? [])];
    const index = cards.indexOf(event.currentTarget);
    if (index < 0) return;
    const next = event.key === "ArrowDown" ? index + 1 : index - 1;
    if (next >= 0 && next < cards.length) cards[next].focus();
  }, []);

  const restoreAvailable = Boolean(viewItem?.hasBackup);
  const noHighlights = markers.length === 0;
  const stageMomentText = activeMarker
    ? activeMarker.label
    : viewItem?.kind === "video"
      ? t("replay.playhead")
      : noHighlights
        ? t("replay.noHighlights")
        : t("replay.selectedMoment");

  return (
    <div className="screen-pad replay-screen" data-replay-root>
      <p className="sr-only" role="status" aria-live="polite" aria-atomic="true" data-replay-sr-status>
        {srNotice}
      </p>
      <header className="replay-head">
        <div className="replay-head-copy">
          <h1 className="replay-title">{t("replay.title")}</h1>
          <p className="replay-sub">{t("replay.subtitle")}</p>
        </div>
        <div className="replay-head-actions">
          <Button variant="ghost" icon="folder" loading={revealing} onClick={() => void openFolder()}>
            {t("replay.openFolder")}
          </Button>
          <Button variant="soft" icon="refresh" loading={loading} onClick={() => void loadList(true)}>
            {t("replay.refresh")}
          </Button>
        </div>
      </header>

      {loading && items.length === 0 ? (
        <div className="replay-state-panel" role="status">
          <span className="spinner" />
          <p>{t("replay.loading")}</p>
        </div>
      ) : loadError && items.length === 0 ? (
        <div className="replay-state-panel">
          <Empty
            icon="info"
            title={t("replay.loadError")}
            action={<Button variant="soft" icon="refresh" onClick={() => void loadList(true)}>{t("replay.emptyRetry")}</Button>}
          />
        </div>
      ) : items.length === 0 ? (
        <div className="replay-state-panel">
          <Empty
            icon="replay"
            title={t("replay.emptyTitle")}
            hint={t("replay.emptyHint")}
            action={<Button variant="soft" icon="refresh" onClick={() => void loadList(true)}>{t("replay.emptyRetry")}</Button>}
          />
        </div>
      ) : (
        <div className="replay-layout">
          <aside className="replay-library" aria-label={t("replay.library")}>
            <div className="replay-panel-head">
              <span className="replay-panel-title">
                <Icon name="replay" size={14} />
                <strong>{t("replay.library")}</strong>
              </span>
              <span className="replay-count num">{t("replay.count", { n: items.length })}</span>
            </div>
            <div className="replay-card-list" ref={listRef}>
              {items.map((item) => (
                <ReplayCard
                  key={item.id}
                  item={item}
                  selected={item.id === selectedId}
                  sourceText={sourceText(item)}
                  onSelect={() => {
                    if (item.id !== selectedId) cue("tab");
                    setSelectedId(item.id);
                  }}
                  onKeyDown={moveCardFocus}
                />
              ))}
            </div>
          </aside>

          <section className="replay-detail" aria-label={t("replay.detailLabel")} data-replay-detail>
            {!viewItem ? (
              <div className="replay-detail-state">
                <Empty icon="replay" title={t("replay.library")} hint={t("replay.subtitle")} />
              </div>
            ) : !viewItem.readable ? (
              <div className="replay-detail-state">
                <Empty
                  icon="info"
                  title={t("replay.unreadable")}
                  hint={t("replay.unreadableHint")}
                  action={<Button variant="soft" icon="refresh" onClick={() => void loadList(true)}>{t("replay.emptyRetry")}</Button>}
                />
              </div>
            ) : inspectionLoading ? (
              <div className="replay-detail-state" role="status">
                <span className="spinner" />
                <p>{t("replay.loading")}</p>
              </div>
            ) : inspectionError ? (
              <div className="replay-detail-state">
                <Empty
                  icon="info"
                  title={t("replay.loadError")}
                  action={<Button variant="soft" icon="refresh" onClick={() => setInspectionNonce((value) => value + 1)}>{t("replay.emptyRetry")}</Button>}
                />
              </div>
            ) : showDetail ? (
              <>
                <div className="replay-stage" data-replay-stage>
                  <ReplayPoster item={viewItem} thumb={detailThumb} detail label={t("replay.previewAlt", { name: viewItem.name })} />
                  <div className="replay-stage-top">
                    <span className="replay-stage-pill">
                      <Icon name={viewItem.kind === "video" ? "play" : "replay"} size={12} />
                      {t(viewItem.kind === "video" ? "replay.kindVideo" : "replay.kindRecording")}
                    </span>
                    <span className="replay-stage-pill">
                      <Icon name="star" size={12} />
                      {t("replay.highlightCount", { n: markers.length })}
                    </span>
                    {bridgeHighlights > 0 && (
                      <button
                        type="button"
                        className="replay-stage-pill replay-stage-action"
                        data-replay-bridge
                        data-replay-bridge-load
                        title={t("replay.bridgeHint", { n: bridgeHighlights })}
                        aria-busy={bridgeBusy || undefined}
                        disabled={Boolean(presetBusy || restoring || bridgeBusy)}
                        onClick={() => void loadBridgeHighlights()}
                      >
                        {bridgeBusy ? (
                          <span className="spinner" />
                        ) : (
                          <Icon name="download" size={12} />
                        )}
                        <span>{t("replay.bridgeApply")}</span>
                        <span className="replay-stage-action-count num">{bridgeHighlights}</span>
                      </button>
                    )}
                  </div>
                  <div className="replay-stage-copy">
                    <div className="replay-stage-title-wrap">
                      <h2 className="replay-stage-title">{viewItem.name}</h2>
                      <p className="replay-stage-source">{sourceText(viewItem)}</p>
                    </div>
                    <div className="replay-stage-moment" aria-label={t("replay.playhead")}>
                      <span className="replay-stage-moment-time num">{formatTime(playheadMs)}</span>
                      <span className="replay-stage-moment-copy">{stageMomentText}</span>
                    </div>
                  </div>
                </div>

                <div className="replay-timeline" data-replay-timeline>
                  <div className="replay-timeline-head">
                    <span className="replay-section-label">
                      <Icon name="clock" size={13} />
                      {t("replay.highlightBar")}
                    </span>
                    <span className="replay-timeline-hint" id="replay-timeline-hint">
                      {t(viewItem.kind === "video" ? "replay.videoBarHint" : "replay.barHint")}
                    </span>
                    {viewItem.kind === "recording" && durationMs > 0 && (
                      <span className="replay-range" ref={rangeRef}>
                        <button
                          type="button"
                          className={`replay-range-trigger ${rangeActive ? "is-active" : ""}`}
                          ref={rangeTriggerRef}
                          aria-haspopup="dialog"
                          aria-expanded={rangeOpen}
                          aria-controls="replay-range-pop"
                          onClick={() => (rangeOpen ? closeRangePicker(false) : openRangePicker())}
                          data-replay-range-open
                        >
                          <Icon name="clock" size={11} />
                          <span>
                            {rangeActive
                              ? `${formatTime(rangeStartValue)}–${formatTime(rangeEndValue)}`
                              : t("replay.rangeAll")}
                          </span>
                        </button>
                        {rangeOpen && (
                          <div
                            className="replay-range-pop"
                            id="replay-range-pop"
                            role="dialog"
                            aria-labelledby="replay-range-title"
                            aria-describedby="replay-range-hint"
                            onKeyDown={(event) => {
                              if (event.key === "Escape") {
                                event.preventDefault();
                                closeRangePicker();
                                return;
                              }
                              if (event.key !== "Tab") return;
                              // Keep keyboard focus inside the popover while it is open;
                              // Escape and the close button return focus to the trigger.
                              const focusable = Array.from(
                                event.currentTarget.querySelectorAll<HTMLElement>(
                                  'button:not([disabled]), input:not([disabled]), [href], [tabindex]:not([tabindex="-1"])',
                                ),
                              );
                              if (!focusable.length) return;
                              const first = focusable[0];
                              const last = focusable[focusable.length - 1];
                              if (event.shiftKey && document.activeElement === first) {
                                event.preventDefault();
                                last.focus();
                              } else if (!event.shiftKey && document.activeElement === last) {
                                event.preventDefault();
                                first.focus();
                              }
                            }}
                          >
                            <div className="replay-range-head">
                              <strong id="replay-range-title">{t("replay.rangeTitle")}</strong>
                              <button
                                type="button"
                                className="replay-range-close"
                                aria-label={t("common.close")}
                                onClick={() => closeRangePicker()}
                              >
                                <Icon name="x" size={12} />
                              </button>
                            </div>
                            <p className="replay-range-hint" id="replay-range-hint">{t("replay.rangeHint")}</p>
                            <label className="replay-range-field">
                              <span className="replay-range-label">
                                <span>{t("replay.rangeStart")}</span>
                                <em className="num">{formatTime(rangeDraftStartMs)}</em>
                              </span>
                              <input
                                ref={rangeStartRef}
                                type="range"
                                min={0}
                                max={durationMs}
                                step={rangeStep}
                                value={rangeDraftStartMs}
                                aria-label={t("replay.rangeStart")}
                                aria-valuetext={formatTime(rangeDraftStartMs)}
                                style={{ "--replay-range-fill": `${rangeDraftStartPct}%` } as CSSProperties}
                                onChange={(event) => changeDraftStart(Number(event.currentTarget.value))}
                              />
                            </label>
                            <label className="replay-range-field">
                              <span className="replay-range-label">
                                <span>{t("replay.rangeEnd")}</span>
                                <em className="num">{formatTime(rangeDraftEndMs)}</em>
                              </span>
                              <input
                                type="range"
                                min={0}
                                max={durationMs}
                                step={rangeStep}
                                value={rangeDraftEndMs}
                                aria-label={t("replay.rangeEnd")}
                                aria-valuetext={formatTime(rangeDraftEndMs)}
                                style={{ "--replay-range-fill": `${rangeDraftEndPct}%` } as CSSProperties}
                                onChange={(event) => changeDraftEnd(Number(event.currentTarget.value))}
                              />
                            </label>
                            <div className="replay-range-actions">
                              <button type="button" className="replay-range-reset" onClick={resetRange}>
                                {t("replay.rangeReset")}
                              </button>
                              <button
                                type="button"
                                className="replay-range-set"
                                onClick={confirmRange}
                                data-replay-range-set
                              >
                                {t("replay.rangeSet")}
                              </button>
                            </div>
                          </div>
                        )}
                      </span>
                    )}
                    <span className="replay-timeline-readout num" aria-live="polite" aria-atomic="true">
                      {formatTime(playheadMs)} / {formatTime(durationMs)}
                    </span>
                  </div>
                  <div
                    className="replay-timeline-rail"
                    style={{ "--replay-progress": `${playheadPct}%` } as CSSProperties}
                    role="group"
                    tabIndex={0}
                    aria-label={t("replay.highlightBar")}
                    aria-describedby="replay-timeline-hint"
                    onKeyDown={handleTimelineKey}
                    onPointerDown={(event) => {
                      if ((event.target as HTMLElement).closest("[data-replay-marker]")) return;
                      scrubRef.current = true;
                      event.currentTarget.setPointerCapture(event.pointerId);
                      seekFromPointer(event);
                    }}
                    onPointerMove={(event) => {
                      if (scrubRef.current) seekFromPointer(event);
                    }}
                    onPointerUp={(event) => {
                      scrubRef.current = false;
                      if (event.currentTarget.hasPointerCapture(event.pointerId)) {
                        event.currentTarget.releasePointerCapture(event.pointerId);
                      }
                    }}
                    onPointerCancel={() => {
                      scrubRef.current = false;
                    }}
                  >
                    {rangeActive && (
                      <span
                        className="replay-rail-range"
                        style={{
                          left: `${rangeStartPct}%`,
                          width: `${Math.max(0, rangeEndPct - rangeStartPct)}%`,
                        }}
                        aria-hidden
                      />
                    )}
                    <span className="replay-rail-line" />
                    {[0, 25, 50, 75, 100].map((pct) => (
                      <span key={pct} className="replay-rail-tick" style={{ left: `${pct}%` }} aria-hidden />
                    ))}
                    {markers.map((marker, index) => (
                      <button
                        key={`${marker.label}-${marker.timeMs}-${index}`}
                        type="button"
                        className={`replay-rail-marker ${index === activeMarkerIndex ? "is-active" : ""}`}
                        style={{ left: `${markerPercent(marker.timeMs, durationMs)}%` }}
                        data-replay-marker={index}
                        aria-label={t("replay.markerJump", { label: marker.label })}
                        aria-pressed={index === activeMarkerIndex}
                        title={`${formatTime(marker.timeMs)} · ${marker.label}`}
                        onPointerDown={(event) => event.stopPropagation()}
                        onClick={(event) => {
                          event.stopPropagation();
                          jumpToMarker(index);
                        }}
                      >
                        <span className="replay-marker-pin" />
                      </button>
                    ))}
                    <span className="replay-rail-playhead" style={{ left: `${playheadPct}%` }} aria-hidden />
                  </div>
                  <div className="replay-rail-times" aria-hidden>
                    {[0, 25, 50, 75, 100].map((pct) => (
                      <span key={pct} style={{ left: `${pct}%` }}>
                        {formatTime((durationMs * pct) / 100)}
                      </span>
                    ))}
                  </div>
                  {noHighlights ? (
                    <p className="replay-no-highlights">
                      <Icon name="info" size={12} />
                      <span>{t(viewItem.kind === "video" ? "replay.videoBarHint" : "replay.noHighlightsHint")}</span>
                    </p>
                  ) : (
                    <div className="replay-jumps" aria-label={t("replay.highlights")}>
                      {markers.map((marker, index) => (
                        <button
                          key={`jump-${marker.label}-${marker.timeMs}-${index}`}
                          type="button"
                          className={`replay-jump ${index === activeMarkerIndex ? "is-active" : ""}`}
                          data-replay-jump={index}
                          aria-pressed={index === activeMarkerIndex}
                          onClick={() => jumpToMarker(index)}
                        >
                          <span className="replay-jump-time num">{formatTime(marker.timeMs)}</span>
                          <span className="replay-jump-label">{marker.label}</span>
                        </button>
                      ))}
                    </div>
                  )}
                </div>

                {viewItem.kind === "recording" ? (
                  <div className="replay-camera">
                    <div className="replay-camera-head">
                      <div>
                        <h3 className="replay-section-title">{t("replay.cameraTitle")}</h3>
                        <p className="replay-section-hint">{t("replay.cameraHint")}</p>
                      </div>
                      {restoreAvailable && (
                        <Button
                          size="sm"
                          variant="ghost"
                          icon="restore"
                          loading={restoring}
                          disabled={Boolean(presetBusy || bridgeBusy)}
                          title={t("replay.restoreHint")}
                          onClick={() => void restoreCamera()}
                          data-replay-restore
                        >
                          {t("replay.restore")}
                        </Button>
                      )}
                    </div>
                    <div className="replay-presets" role="group" aria-label={t("replay.cameraTitle")}>
                      {PRESETS.map((preset) => {
                        const active = appliedPreset === preset.id;
                        return (
                          <button
                            key={preset.id}
                            type="button"
                            className={`replay-preset ${active ? "is-active" : ""}`}
                            data-replay-preset={preset.id}
                            aria-pressed={active}
                            aria-busy={presetBusy === preset.id || undefined}
                            disabled={Boolean(presetBusy || restoring || bridgeBusy)}
                            onClick={() => void applyPreset(preset.id)}
                          >
                            <span className="replay-preset-art"><PresetGlyph id={preset.id} /></span>
                            <span className="replay-preset-copy">
                              <strong>{t(preset.labelKey)}</strong>
                              <span title={t(preset.descKey)}>{t(preset.descKey)}</span>
                            </span>
                            <span className="replay-preset-check" aria-hidden>
                              {presetBusy === preset.id ? <span className="spinner" /> : active ? <Icon name="check" size={14} /> : null}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                    <p
                      className="replay-camera-status"
                      data-tone={cameraNotice?.tone ?? "idle"}
                      role={cameraNotice?.tone === "error" ? "alert" : "status"}
                      aria-live="polite"
                    >
                      {cameraNotice?.text ?? (viewItem.cameraKeyframeCount > 0 ? t("replay.cameraReady") : "")}
                    </p>
                  </div>
                ) : (
                  <div className="replay-finished-note">
                    <Icon name="info" size={14} />
                    <span>{t("replay.finishedVideoNote")}</span>
                  </div>
                )}

                <div className="replay-cta">
                  <div className="replay-cta-copy">
                    <strong>{t(viewItem.kind === "video" ? "replay.editVideoCta" : "replay.editRecordingCta")}</strong>
                    <span>{t(viewItem.kind === "video" ? "replay.sendVideoHint" : "replay.makeVideoHint")}</span>
                  </div>
                  <Button
                    variant="primary"
                    icon="clips"
                    loading={studioBusy}
                    onClick={() => void sendToStudio()}
                    data-replay-send
                  >
                    {t(viewItem.kind === "video" ? "replay.sendVideo" : "replay.makeVideo")}
                  </Button>
                </div>
              </>
            ) : null}
          </section>
        </div>
      )}

      {studioSession && (
        <ClipStudio
          clip={studioSession.clip}
          replayHandoff={studioSession.handoff}
          close={() => setStudioSession(null)}
          refresh={() => {}}
        />
      )}
    </div>
  );
}
