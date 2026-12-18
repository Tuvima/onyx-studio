import type { ReactNode } from "react";
import { cx } from "../../components";

export const STEPS = ["Welcome", "Check this PC", "Where things go", "Your goals", "Your model", "Set up"] as const;

/** Header with the logo and stepper, the step's content, and an optional footer. */
export function SetupShell({ step, children, footer, headerNote }: { step?: number; children: ReactNode; footer?: ReactNode; headerNote?: string }) {
  return (
    <div className="flex min-h-dvh flex-col bg-stone-950 text-stone-200">
      <header className="flex flex-wrap items-center justify-between gap-4 border-b border-stone-850 px-5 py-5 md:px-10">
        <img src="/brand/onyx-studio-wordmark-on-dark.svg" alt="Onyx Studio" className="h-7 w-auto" />
        {step ? (
          <ol aria-label="Setup steps" className="m-0 flex list-none flex-wrap gap-2 p-0 text-[13px]">
            {STEPS.map((label, i) => {
              const n = i + 1;
              const current = n === step;
              return (
                <li
                  key={label}
                  aria-current={current ? "step" : undefined}
                  className={cx("rounded-full px-3 py-1.5", current ? "bg-ember-500 font-semibold text-stone-950" : "text-text-secondary")}
                >
                  {n} {label}
                </li>
              );
            })}
          </ol>
        ) : headerNote ? (
          <span className="text-text-secondary">{headerNote}</span>
        ) : null}
      </header>
      <main className="mx-auto flex w-full max-w-[1200px] flex-1 flex-wrap gap-10 px-5 py-10 md:px-10 md:py-12">{children}</main>
      {footer ? <footer className="flex flex-wrap justify-between gap-4 border-t border-stone-850 px-5 py-5 md:px-10">{footer}</footer> : null}
    </div>
  );
}

export function Title({ children, sub }: { children: ReactNode; sub?: ReactNode }) {
  return (
    <div className="flex flex-col gap-2.5">
      <h1 className="m-0 text-[30px] font-semibold leading-[1.1] text-stone-50 md:text-[38px]">{children}</h1>
      {sub ? <p className="m-0 max-w-[600px] text-base leading-normal text-stone-200">{sub}</p> : null}
    </div>
  );
}

export interface StepProps {
  /** Saves a change to the setup state (after each step). */
  save: (change: Partial<import("./setupApi").SetupState>) => Promise<void>;
  state: import("./setupApi").SetupState;
  go: (step: number) => void;
}
