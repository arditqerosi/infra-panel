import { ReactNode } from "react";

interface Props {
  /** Empty when undefined. */
  value?: string | number;
  onChange: (value: string) => void;
  label?: string;
  hint?: ReactNode;
  type?: "text" | "password" | "number" | "datetime-local";
  placeholder?: string;
  required?: boolean;
  min?: number;
  /** A textarea of this many rows instead of a one-line input. */
  rows?: number;
  mono?: boolean;
  /** For the whole field (width, flex). */
  className?: string;
}

export const fieldLabel = "block text-sm font-medium text-ink mb-1";
export const fieldHint = "mt-1 text-xs text-muted";
const control =
  "field w-full px-4 py-2 rounded-2xl text-sm text-ink placeholder:text-muted";

/** The app's text input: one line, or a textarea when `rows` is given. */
export function TextField({ value, onChange, label, hint, type = "text", rows, mono = false, className = "", ...rest }: Props) {
  const classes = `${control} ${mono ? "font-mono" : ""}`;
  return (
    <label className={`block ${className}`}>
      {label && <span className={fieldLabel}>{label}</span>}
      {rows ? (
        <textarea className={`${classes} text-xs resize-none`} rows={rows} value={value ?? ""} onChange={(e) => onChange(e.target.value)} {...rest} />
      ) : (
        <input className={classes} type={type} value={value ?? ""} onChange={(e) => onChange(e.target.value)} {...rest} />
      )}
      {hint && <span className={`block ${fieldHint}`}>{hint}</span>}
    </label>
  );
}
