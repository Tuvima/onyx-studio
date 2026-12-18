import { useEffect, useRef, useState, type ReactNode } from "react";
import { Check } from "lucide-react";
import { cx } from "./cx";

export interface MenuItem {
  id: string;
  label: string;
  onSelect: () => void;
  /** Shows a tick (for "current choice" menus such as Thinking). */
  checked?: boolean;
  danger?: boolean;
}

export interface MenuProps {
  /** Text on the trigger button, e.g. "Thinking: Quick". */
  label: ReactNode;
  /** Accessible name of the trigger when `label` is not enough. */
  ariaLabel?: string;
  items: MenuItem[];
  align?: "left" | "right";
  /** Open upwards (for buttons at the bottom of the screen). */
  up?: boolean;
  className?: string;
  /** Replace the default trigger look (for icon buttons). */
  triggerClassName?: string;
  /** Greys the button out and keeps the menu closed. */
  disabled?: boolean;
}

/** A small button that opens a menu of actions. Esc and clicking outside close it. */
export function Menu({ label, ariaLabel, items, align = "left", up, className, triggerClassName, disabled }: MenuProps) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (root.current && !root.current.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  return (
    <div ref={root} className={cx("relative", className)}>
      <button
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={ariaLabel}
        disabled={disabled}
        onClick={() => setOpen(!open)}
        className={cx("inline-flex min-h-10 cursor-pointer items-center justify-center gap-2 disabled:cursor-not-allowed disabled:opacity-50 rounded-lg border-0 px-3 bg-stone-850 text-stone-200 hover:bg-stone-800", triggerClassName)}
      >
        {label}
      </button>
      {open && !disabled ? (
        <div
          role="menu"
          className={cx(
            "absolute z-20 flex min-w-44 flex-col gap-0.5 rounded-xl border border-stone-700 bg-stone-900 p-1.5 shadow-[0_16px_40px_rgba(0,0,0,0.45)]",
            up ? "bottom-full mb-2" : "top-full mt-2",
            align === "right" ? "right-0" : "left-0",
          )}
        >
          {items.map((item) => (
            <button
              key={item.id}
              type="button"
              role="menuitem"
              onClick={() => {
                setOpen(false);
                item.onSelect();
              }}
              className={cx(
                "flex min-h-9 w-full cursor-pointer items-center gap-2 rounded-md border-0 bg-transparent px-2.5 text-left hover:bg-stone-850",
                item.danger ? "text-error" : "text-stone-200",
              )}
            >
              <span className="flex w-4 justify-center">{item.checked ? <Check size={14} aria-hidden="true" /> : null}</span>
              {item.label}
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}
