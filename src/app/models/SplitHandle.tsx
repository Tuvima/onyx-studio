import { useRef } from "react";
import type { KeyboardEvent, PointerEvent } from "react";
import { SPLIT_DEFAULT, SPLIT_MAX, SPLIT_MIN, clampSplit } from "./modelFilters";

/**
 * The bar between the list and the model page (back in 0.9.1): drag it, use the arrow keys when it has focus,
 * double-click to reset. Wide screens only; on narrow ones the list and the page stack.
 */
export function SplitHandle({ value, onChange }: { value: number; onChange: (w: number) => void }) {
  const start = useRef<{ x: number; w: number } | null>(null);
  const onDown = (e: PointerEvent<HTMLButtonElement>) => {
    e.currentTarget.setPointerCapture?.(e.pointerId);
    start.current = { x: e.clientX, w: value };
  };
  const onMove = (e: PointerEvent<HTMLButtonElement>) => {
    if (start.current) onChange(clampSplit(start.current.w + e.clientX - start.current.x));
  };
  const onKey = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key === "ArrowLeft") onChange(clampSplit(value - 24));
    else if (e.key === "ArrowRight") onChange(clampSplit(value + 24));
    else if (e.key === "Home") onChange(SPLIT_MIN);
    else if (e.key === "End") onChange(SPLIT_MAX);
    else return;
    e.preventDefault();
  };
  return (
    <button
      type="button"
      role="separator"
      aria-orientation="vertical"
      aria-valuenow={value}
      aria-valuemin={SPLIT_MIN}
      aria-valuemax={SPLIT_MAX}
      aria-label="Resize the list. Drag, or use the left and right arrow keys. Double-click to reset."
      title="Drag to resize · double-click to reset"
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={() => (start.current = null)}
      onDoubleClick={() => onChange(SPLIT_DEFAULT)}
      onKeyDown={onKey}
      className="flex w-[9px] shrink-0 cursor-col-resize touch-none items-center justify-center border-0 border-l border-stone-850 bg-transparent p-0 hover:bg-stone-850 focus-visible:bg-stone-850 max-[899px]:hidden"
    >
      <span aria-hidden="true" className="h-9 w-[3px] rounded-sm bg-stone-700" />
    </button>
  );
}
