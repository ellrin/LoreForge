import { useEffect, useRef, useState } from "react";
import type { EchoSceneContext } from "../../../contracts/types";
import { api, invokeEcho, messageOf } from "./api";

export interface EchoInlineAskProps {
  /** Full-scene context reported both to L-Echo (`LoreFocus`) and fallback `/api/echo/ask`. */
  context: EchoSceneContext;
  /** Controlled open state (optional); when omitted, EchoInlineAsk manages open/close internally. */
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  /** Called whenever a new oral course skeleton is launched through Echo. */
  onOralCourseCreated?: (programId: string, title: string) => void;
  /** Keyboard shortcut (`Alt+E` by default) to toggle the inline ask bar beside Echo. */
  enableShortcut?: boolean;
}

type EchoPortraitState = "idle" | "listening" | "thinking" | "speaking";

interface EchoFallbackResponse {
  mode: "crs-ask" | "oral-course-draft" | "oral-course-created";
  answer: string;
  draft?: string;
  programId?: string;
  programTitle?: string;
}

/**
 * Shared full-scene `LoreFocus.set` hook for `ModularApp.tsx`.
 * Reports `EchoSceneContext` across campus streets, facilities, study room, and lecture board
 * without stealing keyboard focus or spamming empty focus clears.
 */
export function useEchoFocusContext(context: EchoSceneContext, enabled = true): void {
  const ctxRef = useRef(context);
  ctxRef.current = context;
  const lastKeyRef = useRef("");

  useEffect(() => {
    const focus = (window as unknown as {
      LoreFocus?: { set(o: object): void; now(): void };
    }).LoreFocus;
    if (!focus || !enabled) return;
    focus.set({
      doc: () => {
        const c = ctxRef.current;
        if (!c.scene) return null;
        return {
          doc: c.lesson || c.course || c.facility || c.scene,
          title: c.course || c.facility || "L-Course 數位學院",
          state: {
            scene: c.scene,
            facility: c.facility ?? "",
            course: c.course ?? "",
            lesson: c.lesson ?? "",
            step: c.step ?? "",
            objective: c.objective ?? "",
            board: c.board ?? "",
            error: c.error ?? "",
          },
        };
      },
    });
  }, [enabled]);

  useEffect(() => {
    const focus = (window as unknown as { LoreFocus?: { now(): void } }).LoreFocus;
    if (!focus || !enabled) return;
    const key = JSON.stringify(context);
    if (key === lastKeyRef.current) return;
    lastKeyRef.current = key;
    focus.now();
  }, [context, enabled]);
}

/**
 * Unified inline 1-line Echo ask bar (replaces canned modal popup):
 * - Opens beside Echo on click or `Alt+E` without stealing 3D focus until user types.
 * - Stops WASD / arrow / space propagation while typing so the 3D avatar never drifts.
 * - `Esc` closes cleanly and blurs to hand control right back to the 3D scene.
 * - Seamlessly invokes L-Echo when running; falls back to `/api/echo/ask` (`crs-ask`) when closed.
 */
export function EchoInlineAsk({
  context,
  open: controlledOpen,
  onOpenChange,
  onOralCourseCreated,
  enableShortcut = true,
}: EchoInlineAskProps) {
  const [internalOpen, setInternalOpen] = useState(false);
  const isOpen = controlledOpen ?? internalOpen;
  const setOpen = (next: boolean) => {
    if (controlledOpen === undefined) setInternalOpen(next);
    onOpenChange?.(next);
  };

  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [portraitState, setPortraitState] = useState<EchoPortraitState>("idle");
  const [reply, setReply] = useState<{
    text: string;
    draft?: string;
    viaEcho?: boolean;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (!enableShortcut) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.altKey && (e.code === "KeyE" || e.key.toLowerCase() === "e")) {
        e.preventDefault();
        setOpen(!isOpen);
      } else if (e.key === "Escape" && isOpen) {
        e.preventDefault();
        inputRef.current?.blur();
        setOpen(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [enableShortcut, isOpen]);

  const submit = async (raw: string, confirmOralCourse = false) => {
    const q = raw.trim();
    if (!q || busy) return;
    setBusy(true);
    setError(null);
    setPortraitState("thinking");

    try {
      // 1. If L-Echo desktop app is running and this isn't a local oral-course confirmation, invoke it directly
      if (!confirmOralCourse) {
        const sentToEcho = await invokeEcho({ function: "ask", prompt: q, launch: false }).catch(
          () => false,
        );
        if (sentToEcho) {
          setInput("");
          setPortraitState("speaking");
          setReply({ text: "已交給 L-Echo 視窗即時回覆。", viaEcho: true });
          setBusy(false);
          return;
        }
      }

      // 2. Seamless fallback via L-Course server `/api/echo/ask` (`crs-ask`)
      const res = await api<EchoFallbackResponse>("/api/echo/ask", "POST", {
        question: q,
        context,
        confirmOralCourse,
      });
      setInput("");
      setPortraitState("speaking");
      setReply({
        text: res.answer,
        draft: res.mode === "oral-course-draft" ? res.draft : undefined,
      });
      if (res.mode === "oral-course-created" && res.programId) {
        onOralCourseCreated?.(res.programId, res.programTitle ?? res.programId);
      }
    } catch (e) {
      setPortraitState("idle");
      setError(messageOf(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <aside
      className={`echo-inline-dock${isOpen ? " is-open" : ""}`}
      data-scene={context.scene}
      aria-label="Echo 隨行學伴"
    >
      <button
        type="button"
        className="echo-inline-trigger"
        aria-expanded={isOpen}
        title="問 Echo（Alt+E）"
        onClick={() => setOpen(!isOpen)}
      >
        <img
          className="echo-inline-avatar"
          src={`/api/echo/avatar/${portraitState}`}
          alt="Echo"
          width={34}
          height={34}
        />
        <span>Echo</span>
      </button>

      {isOpen && (
        <div className="echo-inline-panel">
          <form
            className="echo-inline-form"
            onSubmit={(e) => {
              e.preventDefault();
              void submit(input);
            }}
          >
            <input
              ref={inputRef}
              type="text"
              className="echo-inline-input"
              value={input}
              disabled={busy}
              placeholder={busy ? "Echo 思考中…" : "問這一步、記筆記，或說「幫我開一門課…」"}
              aria-label="向 Echo 提問"
              onFocus={() => setPortraitState("listening")}
              onBlur={() => {
                if (!busy) setPortraitState("idle");
              }}
              onChange={(e) => setInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  e.preventDefault();
                  e.currentTarget.blur();
                  setOpen(false);
                  return;
                }
                // Stop WASD / Space / Arrow keys from moving the 3D avatar while typing
                e.stopPropagation();
              }}
              onKeyUp={(e) => e.stopPropagation()}
            />
            <button type="submit" className="echo-inline-send" disabled={busy || !input.trim()}>
              {busy ? "…" : "問"}
            </button>
            <button
              type="button"
              className="echo-inline-close"
              aria-label="關閉 Echo 輸入列"
              onClick={() => {
                inputRef.current?.blur();
                setOpen(false);
              }}
            >
              ×
            </button>
          </form>

          {!reply && !busy && (
            <div className="echo-quick-chips">
              <button type="button" className="echo-quick-chip" onClick={() => void submit("這一步的重點是什麼？")}>
                這一步重點？
              </button>
              <button type="button" className="echo-quick-chip" onClick={() => void submit("幫我開一門 Physical AI 課")}>
                口述開課：Physical AI
              </button>
            </div>
          )}

          {reply && (
            <div className="echo-inline-reply" role="status">
              <p>{reply.text}</p>
              {reply.draft && (
                <div className="echo-inline-draft-actions">
                  <button
                    type="button"
                    className="echo-inline-confirm"
                    disabled={busy}
                    onClick={() => void submit(reply.draft!, true)}
                  >
                    確認啟動骨架生成
                  </button>
                </div>
              )}
            </div>
          )}
          {error && (
            <p className="echo-inline-error" role="alert">
              {error}
            </p>
          )}
        </div>
      )}
    </aside>
  );
}
