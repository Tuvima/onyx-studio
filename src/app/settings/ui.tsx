import type { ReactNode } from "react";
import { Switch } from "../../components";
import { cx } from "../../components";

/** A title + help line on the left and a control on the right, with a rule above (as in the mockups). */
export function SettingRow({ title, description, control, first }: { title: string; description?: ReactNode; control: ReactNode; first?: boolean }) {
  return (
    <div className={cx("flex items-center gap-4 text-[13px]", !first && "border-t border-stone-850 pt-3")}>
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="font-medium text-stone-50">{title}</span>
        {description ? <span className="text-xs leading-snug text-text-secondary">{description}</span> : null}
      </div>
      {control}
    </div>
  );
}

export function SwitchRow({ title, description, checked, onChange, disabled, first }: { title: string; description?: ReactNode; checked: boolean; onChange: (v: boolean) => void; disabled?: boolean; first?: boolean }) {
  return <SettingRow first={first} title={title} description={description} control={<Switch label={title} checked={checked} onChange={onChange} disabled={disabled} />} />;
}

/** A row of choices where exactly one is on (Conversation length, Thinking). */
export function Choice<T extends string>({ label, value, options, onChange }: { label: string; value: T; options: { value: T; label: string }[]; onChange: (v: T) => void }) {
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex flex-wrap gap-0.5 rounded-[9px] border border-stone-800 bg-stone-950 p-[3px]">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          onClick={() => onChange(o.value)}
          className={cx(
            "min-h-7 cursor-pointer rounded-[7px] border-0 px-3 text-xs",
            o.value === value ? "bg-ember-500 font-semibold text-stone-950" : "bg-transparent text-stone-200 hover:bg-stone-850",
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

/** A quiet note with an icon-free, bordered look, for "what this means" lines. */
export function Note({ children, tone = "neutral" }: { children: ReactNode; tone?: "neutral" | "ok" | "warn" }) {
  return (
    <p role="status" className={cx("m-0 rounded-[10px] bg-stone-950 px-4 py-3.5 leading-normal", tone === "ok" && "text-ok", tone === "warn" && "text-ember-300", tone === "neutral" && "text-stone-200")}>
      {children}
    </p>
  );
}

export const inputClass = "min-h-11 w-full rounded-lg border border-stone-800 bg-stone-950 px-3.5 text-stone-50";
