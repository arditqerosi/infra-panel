import { ReactNode } from "react";
import { FieldLabel } from "@/components/FieldLabel";

interface Props {
  /** Empty when undefined. */
  value?: string | number;
  onChange: (value: string) => void;
  label?: string;
  /** After the label in brackets, such as "optional". */
  note?: string;
  hint?: ReactNode;
  type?: "text" | "password" | "number" | "datetime-local";
  placeholder?: string;
  required?: boolean;
  min?: number;
  /** A textarea of this many rows instead of a one-line input. */
  rows?: number;
  /** For names, addresses and keys: macOS must not capitalize or correct them. */
  mono?: boolean;
  /** For the whole field (width, flex). */
  className?: string;
}

const asTyped = { autoCapitalize: "off", autoCorrect: "off", spellCheck: false };
export const fieldHint = "mt-1 text-xs text-muted";
const control =
  "field w-full px-4 py-2 rounded-2xl text-sm text-ink placeholder:text-muted";

/** The app's text input: one line, or a textarea when `rows` is given. */
export function TextField({ value, onChange, label, note, hint, type = "text", rows, mono = false, className = "", ...rest }: Props) {
  const classes = `${control} ${mono ? "font-mono" : ""}`;
  const typing = mono ? asTyped : {};
  return (
    <label className={`block ${className}`}>
      <FieldLabel label={label} note={note} />
      {rows ? (
        <textarea className={`${classes} text-xs resize-none`} rows={rows} value={value ?? ""} onChange={(e) => onChange(e.target.value)} {...typing} {...rest} />
      ) : (
        <input className={classes} type={type} value={value ?? ""} onChange={(e) => onChange(e.target.value)} {...typing} {...rest} />
      )}
      {hint && <span className={`block ${fieldHint}`}>{hint}</span>}
    </label>
  );
}
