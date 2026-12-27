import type { ButtonHTMLAttributes } from "react";
import { useFormStatus } from "react-dom";

export type ButtonVariant = "primary" | "secondary" | "danger";

const variantClass: Record<ButtonVariant, string> = {
  primary: "primary-button",
  secondary: "secondary-button",
  danger: "primary-button danger",
};

/** The class list of a button, for links that must look like one. */
function buttonClass(variant: ButtonVariant = "secondary", compact = false, className?: string) {
  return [variantClass[variant], compact && "compact-button", className].filter(Boolean).join(" ");
}

export function Button({ className, compact, disabled, loading, type = "button", variant, ...props }: ButtonHTMLAttributes<HTMLButtonElement> & {
  compact?: boolean;
  /** Blocks a second submit and announces that work is in progress. */
  loading?: boolean;
  variant?: ButtonVariant;
}) {
  const { pending } = useFormStatus();
  // While a form is being saved its submit buttons wait, so a second press cannot save twice.
  const busy = loading || (type === "submit" && pending);
  return <button {...props} aria-busy={busy || undefined} disabled={disabled || busy} className={buttonClass(variant, compact, className)} type={type} />;
}

/** Icon-only button: the name is mandatory because there is no visible text to announce. */
export function IconButton({ className, label, small, title, type = "button", ...props }: Omit<ButtonHTMLAttributes<HTMLButtonElement>, "aria-label"> & {
  label: string;
  small?: boolean;
}) {
  return <button {...props} aria-label={label} className={["icon-button", small && "small", className].filter(Boolean).join(" ")} title={title ?? label} type={type} />;
}
