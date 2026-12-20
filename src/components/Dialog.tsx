import { useEffect, useId, useRef, type ReactNode } from "react";
import { X } from "lucide-react";
import { isMobile } from "../lib/api";
import { Button } from "./Button";
import { cx } from "./cx";

export interface DialogProps {
  open: boolean;
  onClose: () => void;
  title: string;
  /** Plain-language line under the title. */
  description?: string;
  children?: ReactNode;
  /** Buttons, right-aligned; put the one primary action last. */
  footer?: ReactNode;
  /** A wide dialog (for example a picture shown full size) instead of the usual narrow one. */
  wide?: boolean;
}

const FOCUSABLE = 'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** A modal dialog: Esc and the backdrop close it, Tab stays inside, focus returns to where it was. */
export function Dialog({ open, onClose, title, description, children, footer, wide }: DialogProps) {
  const ref = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const descId = useId();
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useEffect(() => {
    if (!open) return;
    const previous = document.activeElement as HTMLElement | null;
    const node = ref.current;
    const first = node?.querySelector<HTMLElement>("input, textarea, select") ?? node?.querySelector<HTMLElement>(FOCUSABLE);
    first?.focus();
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") {
        e.stopPropagation();
        closeRef.current();
      } else if (e.key === "Tab" && node) {
        const items = Array.from(node.querySelectorAll<HTMLElement>(FOCUSABLE));
        if (items.length === 0) return;
        const a = items[0];
        const z = items[items.length - 1];
        if (e.shiftKey && document.activeElement === a) {
          e.preventDefault();
          z.focus();
        } else if (!e.shiftKey && document.activeElement === z) {
          e.preventDefault();
          a.focus();
        }
      }
    }
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
      previous?.focus?.();
    };
  }, [open]);

  if (!open) return null;
  // On a phone a dialog is a sheet that slides up from the bottom edge, above the home bar.
  const sheet = isMobile();
  return (
    <div className={cx("fixed inset-0 z-50 flex justify-center bg-black/60", sheet ? "items-end" : "items-center p-4")} onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={description ? descId : undefined}
        className={cx(
          "flex max-h-full w-full flex-col gap-4 overflow-auto border border-stone-700 bg-stone-900 p-5 shadow-[0_16px_40px_rgba(0,0,0,0.45)]",
          sheet ? "max-h-[90dvh] rounded-t-2xl border-b-0 pb-[max(1.25rem,env(safe-area-inset-bottom))]" : cx(wide ? "max-w-[min(1100px,95vw)]" : "max-w-md", "rounded-xl"),
        )}
      >
        <div className="flex items-start justify-between gap-3">
          <div className="flex flex-col gap-1">
            <h2 id={titleId} className="m-0 text-lg font-semibold text-stone-50">
              {title}
            </h2>
            {description ? (
              <p id={descId} className="m-0 text-text-secondary">
                {description}
              </p>
            ) : null}
          </div>
          <Button variant="secondary" size="sm" iconOnly aria-label="Close" onClick={onClose}>
            <X size={16} aria-hidden="true" />
          </Button>
        </div>
        {children}
        {footer ? <div className="flex flex-wrap justify-end gap-2">{footer}</div> : null}
      </div>
    </div>
  );
}
