import { useEffect, useRef } from "react";
import type { RefObject } from "react";

const FOCUSABLE = 'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * For a sheet or panel that acts as a modal: focus moves into it when it opens (`first`, or its first control),
 * Tab stays inside, Esc closes it, and focus goes back to what had it before (the button that opened it).
 */
export function useModalFocus(ref: RefObject<HTMLElement | null>, open: boolean, onClose: () => void, first?: RefObject<HTMLElement | null>) {
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    if (!open) return;
    const previous = document.activeElement as HTMLElement | null;
    const node = ref.current;
    (first?.current ?? node?.querySelector<HTMLElement>(FOCUSABLE))?.focus();
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") {
        e.stopPropagation();
        closeRef.current();
      } else if (e.key === "Tab" && node) {
        const items = Array.from(node.querySelectorAll<HTMLElement>(FOCUSABLE));
        if (items.length === 0) return;
        const a = items[0];
        const z = items[items.length - 1];
        if (e.shiftKey && (document.activeElement === a || !node.contains(document.activeElement))) {
          e.preventDefault();
          z.focus();
        } else if (!e.shiftKey && (document.activeElement === z || !node.contains(document.activeElement))) {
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
    // ref and first are stable refs
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);
}
