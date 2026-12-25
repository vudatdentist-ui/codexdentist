import type { ButtonHTMLAttributes } from "react";

export type ButtonVariant = "primary" | "secondary" | "danger";

const variantClass: Record<ButtonVariant, string> = {
  primary: "primary-button",
  secondary: "secondary-button",
  danger: "primary-button danger",
};

/** The class list of a button, for links that must look like one. */
export function buttonClass(variant: ButtonVariant = "secondary", compact = false, className?: string) {
  return [variantClass[variant], compact && "compact-button", className].filter(Boolean).join(" ");
}

export function Button({ className, compact, disabled, loading, type = "button", variant, ...props }: ButtonHTMLAttributes<HTMLButtonElement> & {
  compact?: boolean;
  /** Blocks a second submit and announces that work is in progress. */
  loading?: boolean;
  variant?: ButtonVariant;
}) {
  return <button {...props} aria-busy={loading || undefined} disabled={disabled || loading} className={buttonClass(variant, compact, className)} type={type} />;
}

/** Icon-only button: the name is mandatory because there is no visible text to announce. */
export function IconButton({ className, label, small, title, type = "button", ...props }: Omit<ButtonHTMLAttributes<HTMLButtonElement>, "aria-label"> & {
  label: string;
  small?: boolean;
}) {
  return <button {...props} aria-label={label} className={["icon-button", small && "small", className].filter(Boolean).join(" ")} title={title ?? label} type={type} />;
}
