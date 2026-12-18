import type { SelectHTMLAttributes } from "react";
import { ChevronDown } from "lucide-react";
import { cx } from "./cx";

export interface SelectOption {
  value: string;
  label: string;
  disabled?: boolean;
}

export interface SelectProps extends Omit<SelectHTMLAttributes<HTMLSelectElement>, "onChange" | "value"> {
  value: string;
  onChange: (value: string) => void;
  options: SelectOption[];
  /** Accessible name (always required). Set `hideLabel` to keep it off screen. */
  label: string;
  hideLabel?: boolean;
}

/** A native select styled for the dark theme (keeps keyboard and screen-reader behaviour for free). */
export function Select({ value, onChange, options, label, hideLabel, className, id, ...rest }: SelectProps) {
  const selectId = id ?? `select-${label.toLowerCase().replace(/\W+/g, "-")}`;
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={selectId} className={cx("text-[13px] text-text-secondary", hideLabel && "sr-only")}>
        {label}
      </label>
      <div className="relative">
        <select
          id={selectId}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          className={cx(
            "min-h-10 w-full cursor-pointer appearance-none rounded-lg border border-stone-700 bg-stone-950 py-0 pl-3 pr-9 text-stone-50 disabled:cursor-not-allowed disabled:text-stone-600",
            className,
          )}
          {...rest}
        >
          {options.map((o) => (
            <option key={o.value} value={o.value} disabled={o.disabled}>
              {o.label}
            </option>
          ))}
        </select>
        <ChevronDown aria-hidden="true" size={14} className="pointer-events-none absolute right-3 top-1/2 -translate-y-1/2 text-text-secondary" />
      </div>
    </div>
  );
}
