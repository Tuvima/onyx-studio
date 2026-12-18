import type { ReactNode } from "react";

/** Full-page frame (logo header, content, sticky footer) used by the Connect screen. */
export function LaunchShell({ children, footer, headerNote }: { children: ReactNode; footer?: ReactNode; headerNote?: string }) {
  return (
    <div className="flex h-dvh flex-col bg-stone-950 text-stone-200">
      <header className="flex flex-wrap items-center justify-between gap-4 border-b border-stone-850 px-5 py-4 md:px-10">
        <img src="/brand/onyx-studio-wordmark-on-dark.svg" alt="Onyx Studio" className="h-7 w-auto" />
        {headerNote ? <span className="text-text-secondary">{headerNote}</span> : null}
      </header>
      <main className="min-h-0 flex-1 overflow-auto">
        <div className="mx-auto flex w-full max-w-[1200px] flex-wrap gap-10 px-5 py-8 md:px-10 md:py-10">{children}</div>
      </main>
      {footer ? <footer className="flex flex-wrap justify-between gap-4 border-t border-stone-850 px-5 py-4 md:px-10">{footer}</footer> : null}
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
