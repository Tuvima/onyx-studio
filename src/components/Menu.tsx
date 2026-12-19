import { Fragment, useEffect, useRef, useState, type ReactNode } from "react";
import { Check } from "lucide-react";
import { cx } from "./cx";

export interface MenuItem {
  id: string;
  label: string;
  onSelect: () => void;
  /** Shows a tick (for "current choice" menus such as Thinking). */
  checked?: boolean;
  danger?: boolean;
  /** A small icon before the label (menus with icons leave out the tick column). */
  icon?: ReactNode;
  /** A quiet one-line explanation under the label. */
  description?: string;
  /** Draws a thin rule above this item. */
  separatorBefore?: boolean;
  /** Greys the item out; the reason shows in place of the description. */
  disabledReason?: string;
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
  /** Extra classes for the open list (width, etc.). */
  menuClassName?: string;
}

/** A small button that opens a menu of actions. Esc and clicking outside close it. */
export function Menu({ label, ariaLabel, items, align = "left", up, className, triggerClassName, disabled, menuClassName }: MenuProps) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  // Opening with the keyboard lands on the first item; arrows move, Escape gives focus back to the button.
  useEffect(() => {
    if (open) list.current?.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
  }, [open]);
  const trigger = () => root.current?.querySelector<HTMLElement>("button[aria-haspopup]");
  function onListKey(e: React.KeyboardEvent) {
    if (e.key === "Tab") {
      // Focus goes back to the button first, so Tab carries on from there instead of falling to the page.
      trigger()?.focus();
      setOpen(false);
      return;
    }
    const all = Array.from(list.current?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? []);
    if (all.length === 0) return;
    const at = all.indexOf(document.activeElement as HTMLElement);
    let next: number;
    if (e.key === "ArrowDown") next = (at + 1) % all.length;
    else if (e.key === "ArrowUp") next = (at - 1 + all.length) % all.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = all.length - 1;
    else return;
    e.preventDefault();
    all[next].focus();
  }
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (root.current && !root.current.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      setOpen(false);
      trigger()?.focus();
    };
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
        className={cx("inline-flex cursor-pointer items-center justify-center gap-2 rounded-lg disabled:cursor-not-allowed disabled:opacity-50", triggerClassName ?? "min-h-10 border-0 bg-stone-850 px-3 text-stone-200 hover:bg-stone-800")}
      >
        {label}
      </button>
      {open && !disabled ? (
        <div
          ref={list}
          role="menu"
          onKeyDown={onListKey}
          className={cx(
            "absolute z-20 flex min-w-44 flex-col gap-0.5 rounded-xl border border-stone-700 bg-stone-900 p-1.5 shadow-[0_16px_40px_rgba(0,0,0,0.45)]",
            up ? "bottom-full mb-2" : "top-full mt-2",
            align === "right" ? "right-0" : "left-0",
            menuClassName,
          )}
        >
          {items.map((item) => (
            <Fragment key={item.id}>
              {item.separatorBefore ? <div role="separator" className="mx-1 my-1 h-px bg-stone-800" /> : null}
              <button
                type="button"
                role="menuitem"
                aria-disabled={item.disabledReason ? true : undefined}
                onClick={() => {
                  if (item.disabledReason) return;
                  setOpen(false);
                  // Focus goes back to the button first, so a dialog opened by the item returns it there.
                  trigger()?.focus();
                  item.onSelect();
                }}
                className={cx(
                  "flex w-full cursor-pointer gap-2 rounded-md border-0 bg-transparent px-2.5 text-left hover:bg-stone-850 focus-visible:bg-stone-850",
                  item.description || item.disabledReason ? "items-start py-2" : "min-h-9 items-center",
                  item.disabledReason ? "cursor-not-allowed text-stone-500" : item.danger ? "text-error" : "text-stone-200",
                )}
              >
                {item.icon ? (
                  <span aria-hidden="true" className={cx("flex w-4 shrink-0 justify-center", (item.description || item.disabledReason) && "mt-0.5")}>{item.icon}</span>
                ) : (
                  <span className="flex w-4 justify-center">{item.checked ? <Check size={14} aria-hidden="true" /> : null}</span>
                )}
                <span className="flex min-w-0 flex-col gap-0.5">
                  <span>{item.label}</span>
                  {item.disabledReason ?? item.description ? (
                    <span className="text-xs leading-snug text-text-secondary">{item.disabledReason ?? item.description}</span>
                  ) : null}
                </span>
              </button>
            </Fragment>
          ))}
        </div>
      ) : null}
    </div>
  );
}
