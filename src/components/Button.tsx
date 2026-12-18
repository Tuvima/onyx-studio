import type { ButtonHTMLAttributes, ReactNode } from "react";
import { cx } from "./cx";

export type ButtonVariant = "primary" | "secondary" | "ghost" | "danger";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** `primary` is the one orange button per screen area. */
  variant?: ButtonVariant;
  /** `sm` is 32 px tall, `md` 40 px, `lg` 42 px. */
  size?: "sm" | "md" | "lg";
  /** Icon-only buttons must set `aria-label`; this makes them square. */
  iconOnly?: boolean;
  leading?: ReactNode;
}

const variants: Record<ButtonVariant, string> = {
  primary: "bg-ember-500 text-stone-950 font-semibold hover:bg-ember-400 active:bg-ember-600",
  secondary: "bg-stone-850 text-stone-200 hover:bg-stone-800",
  ghost: "border border-stone-700 bg-transparent text-stone-200 hover:bg-stone-850",
  danger: "border border-error/60 bg-transparent text-error hover:bg-error/10",
};

const sizes = { sm: "min-h-8 px-3 text-[13px]", md: "min-h-10 px-3.5", lg: "min-h-[42px] px-[18px]" } as const;

export function Button({ variant = "secondary", size = "md", iconOnly, leading, className, type = "button", children, ...rest }: ButtonProps) {
  return (
    <button
      type={type}
      className={cx(
        "inline-flex cursor-pointer items-center justify-center gap-2 rounded-lg transition-colors disabled:cursor-not-allowed disabled:bg-stone-800 disabled:text-stone-600 disabled:hover:bg-stone-800",
        variants[variant],
        sizes[size],
        iconOnly && "w-10 px-0",
        iconOnly && size === "sm" && "w-8",
        className,
      )}
      {...rest}
    >
      {leading}
      {children}
    </button>
  );
}
