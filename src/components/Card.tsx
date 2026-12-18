import type { HTMLAttributes, ReactNode } from "react";
import { cx } from "./cx";

export interface CardProps extends Omit<HTMLAttributes<HTMLElement>, "title"> {
  /** Renders an `<h2>` at the top of the card. */
  title?: ReactNode;
  /** Plain-language line under the title. */
  description?: ReactNode;
}

/** A panel on `stone-900` with a 12 px radius, as used by Projects and Settings. */
export function Card({ title, description, className, children, ...rest }: CardProps) {
  return (
    <section className={cx("flex flex-col gap-3 rounded-xl border border-stone-850 bg-stone-900 p-5", className)} {...rest}>
      {title ? <h2 className="m-0 text-base font-semibold text-stone-50">{title}</h2> : null}
      {description ? <p className="m-0 text-text-secondary">{description}</p> : null}
      {children}
    </section>
  );
}
