import type { ReactNode } from "react";

export interface EmptyStateProps {
  icon?: ReactNode;
  title: string;
  /** One or two plain sentences saying what goes here and what to do. */
  description?: string;
  /** Usually one `Button`. */
  action?: ReactNode;
}

/** What a list shows when it has nothing in it yet. */
export function EmptyState({ icon, title, description, action }: EmptyStateProps) {
  return (
    <div className="flex flex-col items-center gap-2 px-4 py-10 text-center">
      {icon ? <div className="mb-1 text-stone-500">{icon}</div> : null}
      <h2 className="m-0 text-base font-semibold text-stone-50">{title}</h2>
      {description ? <p className="m-0 max-w-sm text-text-secondary">{description}</p> : null}
      {action ? <div className="mt-2">{action}</div> : null}
    </div>
  );
}
