import { useEffect, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import { useT } from "../i18n";
import { clamp, transformAt } from "../studio/model.ts";
import type { StudioClip, StudioProject } from "../studio/types.ts";

type HandleKind = "move" | "rotate" | "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";

const HANDLES: Array<{ kind: Exclude<HandleKind, "move" | "rotate">; cursor: string }> = [
  { kind: "nw", cursor: "nwse-resize" },
  { kind: "n", cursor: "ns-resize" },
  { kind: "ne", cursor: "nesw-resize" },
  { kind: "e", cursor: "ew-resize" },
  { kind: "se", cursor: "nwse-resize" },
  { kind: "s", cursor: "ns-resize" },
  { kind: "sw", cursor: "nesw-resize" },
  { kind: "w", cursor: "ew-resize" },
];

export function StudioTransformGizmo({
  stageRef,
  project,
  clip,
  localTime,
  onUpdateClip,
}: {
  stageRef: React.RefObject<HTMLDivElement | null>;
  project: StudioProject;
  clip: StudioClip;
  localTime: number;
  onUpdateClip: (clipId: string, patch: Partial<StudioClip>) => void;
}) {
  const { t } = useT();
  const tr = transformAt(clip, localTime);
  const [boxSize, setBoxSize] = useState<{ w: number; h: number }>({ w: 220, h: 124 });
  const [dragHud, setDragHud] = useState<string | null>(null);
  const [snapX, setSnapX] = useState(false);
  const [snapY, setSnapY] = useState(false);

  useEffect(() => {
    const measure = () => {
      const stage = stageRef.current;
      if (!stage) return;
      const layer = stage.querySelector(`.studio-preview-layer[data-clip-id="${clip.id}"]`) as HTMLElement | null;
      if (!layer) return;
      const w = Math.max(28, layer.offsetWidth * tr.scale);
      const h = Math.max(24, layer.offsetHeight * tr.scale);
      setBoxSize((prev) => (Math.abs(prev.w - w) < 0.5 && Math.abs(prev.h - h) < 0.5 ? prev : { w, h }));
    };
    measure();
    const id = window.requestAnimationFrame(measure);
    window.addEventListener("resize", measure);
    return () => {
      window.cancelAnimationFrame(id);
      window.removeEventListener("resize", measure);
    };
  }, [stageRef, clip.id, clip.kind, clip.text, clip.sticker, tr.scale, project.aspect]);

  const startDrag = (kind: HandleKind) => (event: ReactPointerEvent<HTMLElement>) => {
    event.preventDefault();
    event.stopPropagation();
    const stage = stageRef.current;
    if (!stage) return;
    const stageRect = stage.getBoundingClientRect();
    if (stageRect.width < 10 || stageRect.height < 10) return;

    const startClientX = event.clientX;
    const startClientY = event.clientY;
    const startPosX = clip.posX;
    const startPosY = clip.posY;
    const startScale = clip.scale;
    const startRotation = clip.rotation;

    const centerX = stageRect.left + stageRect.width * (0.5 + startPosX * 0.43);
    const centerY = stageRect.top + stageRect.height * (0.5 + startPosY * 0.43);
    const startDist = Math.max(12, Math.hypot(startClientX - centerX, startClientY - centerY));
    const startAngle = Math.atan2(startClientY - centerY, startClientX - centerX);

    const canvasW = project.aspect === "9:16" ? 1080 : 1920;
    const canvasH = project.aspect === "9:16" ? 1920 : 1080;

    const onMove = (e: PointerEvent) => {
      if (kind === "move") {
        const dx = (e.clientX - startClientX) / (stageRect.width * 0.43);
        const dy = (e.clientY - startClientY) / (stageRect.height * 0.43);
        let nx = clamp(startPosX + dx, -1, 1);
        let ny = clamp(startPosY + dy, -1, 1);
        const sx = !e.altKey && Math.abs(nx) < 0.025;
        const sy = !e.altKey && Math.abs(ny) < 0.025;
        if (sx) nx = 0;
        if (sy) ny = 0;
        setSnapX(sx);
        setSnapY(sy);
        const pxX = Math.round((nx * canvasW) / 2);
        const pxY = Math.round((ny * canvasH) / 2);
        setDragHud(`${pxX > 0 ? "+" : ""}${pxX} px, ${pxY > 0 ? "+" : ""}${pxY} px`);
        onUpdateClip(clip.id, { posX: Number(nx.toFixed(4)), posY: Number(ny.toFixed(4)) });
      } else if (kind === "rotate") {
        const curAngle = Math.atan2(e.clientY - centerY, e.clientX - centerX);
        let deg = startRotation + ((curAngle - startAngle) * 180) / Math.PI;
        while (deg > 180) deg -= 360;
        while (deg < -180) deg += 360;
        if (e.shiftKey) {
          deg = Math.round(deg / 15) * 15;
        } else if (!e.altKey) {
          for (const snap of [-180, -90, 0, 90, 180]) {
            if (Math.abs(deg - snap) < 3) {
              deg = snap;
              break;
            }
          }
        }
        const finalDeg = clamp(Math.round(deg), -180, 180);
        setDragHud(`${finalDeg}°`);
        onUpdateClip(clip.id, { rotation: finalDeg });
      } else {
        const curDist = Math.max(8, Math.hypot(e.clientX - centerX, e.clientY - centerY));
        const nextScale = clamp(startScale * (curDist / startDist), 0.05, 3);
        setDragHud(`${Math.round(nextScale * 100)}%`);
        onUpdateClip(clip.id, { scale: Number(nextScale.toFixed(3)) });
      }
    };

    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      setDragHud(null);
      setSnapX(false);
      setSnapY(false);
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  };

  const gizmoStyle: CSSProperties = {
    left: `${50 + tr.posX * 43}%`,
    top: `${50 + tr.posY * 43}%`,
    width: `${boxSize.w}px`,
    height: `${boxSize.h}px`,
    transform: `translate(-50%, -50%) rotate(${tr.rotation}deg)`,
  };

  return (
    <>
      {snapX && <div className="studio-gizmo-snap-x" aria-hidden="true" />}
      {snapY && <div className="studio-gizmo-snap-y" aria-hidden="true" />}
      <div
        className="studio-gizmo"
        style={gizmoStyle}
        data-studio-gizmo={clip.id}
        onClick={(e) => e.stopPropagation()}
      >
        <div
          className="studio-gizmo-frame"
          onPointerDown={startDrag("move")}
          title={t("studio.gizmoMove")}
        />
        <div className="studio-gizmo-rotate-stem" aria-hidden="true" />
        <button
          type="button"
          className="studio-gizmo-rotate"
          onPointerDown={startDrag("rotate")}
          aria-label={t("studio.gizmoRotate")}
          title={t("studio.gizmoRotateTitle")}
          data-gizmo-handle="rotate"
        />
        {HANDLES.map(({ kind, cursor }) => (
          <button
            key={kind}
            type="button"
            className={`studio-gizmo-handle is-${kind}`}
            style={{ cursor }}
            onPointerDown={startDrag(kind)}
            aria-label={t("studio.gizmoResize", { kind })}
            data-gizmo-handle={kind}
          />
        ))}
        {dragHud && <div className="studio-gizmo-hud num">{dragHud}</div>}
      </div>
    </>
  );
}
