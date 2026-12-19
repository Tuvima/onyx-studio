import { useRef } from "react";
import type { KeyboardEvent, PointerEvent } from "react";
import { SPLIT_DEFAULT, clampSplit } from "./modelFilters";

/** The bar between the list and the model page: drag it, use the arrow keys when it has focus, double-click to reset. */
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
    else return;
    e.preventDefault();
  };
  return (
    <button
      type="button"
      role="separator"
      aria-orientation="vertical"
      aria-valuenow={value}
      aria-label="Resize the list. Drag, or use the left and right arrow keys. Double-click to reset."
      title="Drag to resize · double-click to reset"
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={() => (start.current = null)}
      onDoubleClick={() => onChange(SPLIT_DEFAULT)}
      onKeyDown={onKey}
      className="flex w-3 shrink-0 cursor-col-resize touch-none items-center justify-center border-x border-stone-850 bg-stone-900 p-0 hover:bg-stone-800 focus-visible:bg-stone-800 max-[899px]:hidden"
    >
      <span aria-hidden="true" className="grid grid-cols-2 gap-[3px]">
        {Array.from({ length: 6 }, (_, i) => (
          <span key={i} className="size-[3px] rounded-full bg-text-secondary" />
        ))}
      </span>
    </button>
  );
}
