import { useEffect, useState } from "react";
import { Icon } from "../components/Icon";
import { useT } from "../i18n";

export interface TutorialStepDef {
  id: string;
  selector: string;
  fallbackSelector?: string;
  titleKey: string;
  descKey: string;
  actionKey: string;
  completeEvents: Array<"click" | "input" | "keydown">;
}

export const STUDIO_TUTORIAL_STEPS: TutorialStepDef[] = [
  {
    id: "import",
    selector: "[data-studio-import]",
    fallbackSelector: ".studio-media-panel",
    titleKey: "studio.tutorialStep1Title",
    descKey: "studio.tutorialStep1Desc",
    actionKey: "studio.tutorialStep1Action",
    completeEvents: ["click"],
  },
  {
    id: "timeline",
    selector: ".studio-clip",
    fallbackSelector: ".studio-timeline-panel",
    titleKey: "studio.tutorialStep2Title",
    descKey: "studio.tutorialStep2Desc",
    actionKey: "studio.tutorialStep2Action",
    completeEvents: ["click", "keydown"],
  },
  {
    id: "transform",
    selector: ".studio-inspector-panel .studio-range-row input[type=\"range\"]",
    fallbackSelector: ".studio-inspector-panel",
    titleKey: "studio.tutorialStep3Title",
    descKey: "studio.tutorialStep3Desc",
    actionKey: "studio.tutorialStep3Action",
    completeEvents: ["input", "click"],
  },
  {
    id: "preview",
    selector: ".studio-transport",
    fallbackSelector: ".studio-preview-panel",
    titleKey: "studio.tutorialStep4Title",
    descKey: "studio.tutorialStep4Desc",
    actionKey: "studio.tutorialStep4Action",
    completeEvents: ["click", "keydown"],
  },
  {
    id: "export",
    selector: "[data-studio-export]",
    fallbackSelector: ".studio-topbar",
    titleKey: "studio.tutorialStep5Title",
    descKey: "studio.tutorialStep5Desc",
    actionKey: "studio.tutorialStep5Action",
    completeEvents: ["click"],
  },
];

interface Rect {
  top: number;
  left: number;
  width: number;
  height: number;
}

export function StudioTutorial({
  open,
  onClose,
}: {
  open: boolean;
  onClose: () => void;
}) {
  const { t } = useT();
  const [stepIdx, setStepIdx] = useState(0);
  const [completed, setCompleted] = useState<Record<string, boolean>>({});
  const [rect, setRect] = useState<Rect | null>(null);

  const step = STUDIO_TUTORIAL_STEPS[stepIdx] ?? STUDIO_TUTORIAL_STEPS[0];
  const isDone = Boolean(completed[step.id]);
  const isLast = stepIdx === STUDIO_TUTORIAL_STEPS.length - 1;

  useEffect(() => {
    if (!open) {
      setStepIdx(0);
      setCompleted({});
      return;
    }

    const resolveTarget = (): HTMLElement | null => {
      return (
        (document.querySelector(step.selector) as HTMLElement | null) ||
        (step.fallbackSelector ? (document.querySelector(step.fallbackSelector) as HTMLElement | null) : null)
      );
    };

    const measure = () => {
      const el = resolveTarget();
      if (!el) {
        setRect(null);
        return;
      }
      const r = el.getBoundingClientRect();
      setRect({ top: r.top, left: r.left, width: r.width, height: r.height });
    };

    measure();
    const timer = window.setInterval(measure, 300);
    window.addEventListener("resize", measure);

    const markComplete = () => {
      setCompleted((prev) => (prev[step.id] ? prev : { ...prev, [step.id]: true }));
    };

    const onClick = (e: MouseEvent) => {
      const el = resolveTarget();
      if (el && e.target instanceof Node && (el.contains(e.target) || (step.fallbackSelector && document.querySelector(step.fallbackSelector)?.contains(e.target)))) {
        if (step.completeEvents.includes("click")) markComplete();
      }
    };
    const onInput = (e: Event) => {
      const el = document.querySelector(step.fallbackSelector || step.selector);
      if (el && e.target instanceof Node && el.contains(e.target)) {
        if (step.completeEvents.includes("input")) markComplete();
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        onClose();
        return;
      }
      if (step.id === "timeline" && e.key.toLowerCase() === "s") markComplete();
      if (step.id === "preview" && e.code === "Space") markComplete();
    };

    window.addEventListener("click", onClick, true);
    window.addEventListener("input", onInput, true);
    window.addEventListener("keydown", onKeyDown, true);

    return () => {
      window.clearInterval(timer);
      window.removeEventListener("resize", measure);
      window.removeEventListener("click", onClick, true);
      window.removeEventListener("input", onInput, true);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open, step, onClose]);

  if (!open) return null;

  return (
    <>
      {rect && (
        <div
          className="studio-tutorial-spotlight"
          aria-hidden="true"
          style={{
            top: Math.max(2, rect.top - 3),
            left: Math.max(2, rect.left - 3),
            width: rect.width + 6,
            height: rect.height + 6,
          }}
        />
      )}
      <aside className="studio-tutorial-card" role="dialog" aria-label={t("studio.tutorial")} data-studio-tutorial-card>
        <div className="studio-tutorial-head">
          <span className="studio-tutorial-badge num">
            {stepIdx + 1} / {STUDIO_TUTORIAL_STEPS.length}
          </span>
          <strong>{t(step.titleKey)}</strong>
          <button
            className="studio-icon-btn"
            onClick={onClose}
            aria-label={t("studio.tutorialClose")}
            title={t("studio.tutorialClose")}
          >
            <Icon name="x" size={14} />
          </button>
        </div>
        <p className="studio-tutorial-desc">{t(step.descKey)}</p>
        <div className={`studio-tutorial-action ${isDone ? "is-done" : ""}`}>
          <Icon name={isDone ? "check" : "info"} size={13} />
          <span>{isDone ? t("studio.tutorialStepDone") : t(step.actionKey)}</span>
        </div>
        <div className="studio-tutorial-foot">
          <button
            className="studio-tool-btn"
            disabled={stepIdx === 0}
            onClick={() => setStepIdx((i) => Math.max(0, i - 1))}
          >
            {t("studio.tutorialPrev")}
          </button>
          <div className="studio-tutorial-dots" aria-hidden="true">
            {STUDIO_TUTORIAL_STEPS.map((s, idx) => (
              <i key={s.id} className={idx === stepIdx ? "is-active" : completed[s.id] ? "is-done" : ""} />
            ))}
          </div>
          {isLast ? (
            <button className="studio-tutorial-next" onClick={onClose}>
              {t("studio.tutorialFinish")}
            </button>
          ) : (
            <button className="studio-tutorial-next" onClick={() => setStepIdx((i) => Math.min(STUDIO_TUTORIAL_STEPS.length - 1, i + 1))}>
              {t("studio.tutorialNext")}
            </button>
          )}
        </div>
      </aside>
    </>
  );
}
