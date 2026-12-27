interface Props {
  label?: string;
  /** Shown after the label in brackets, such as "optional". */
  note?: string;
}

/** The label above a field; nothing without a `label`. TextField and Select show it themselves. */
export function FieldLabel({ label, note }: Props) {
  if (!label) return null;
  return (
    <span className="block text-sm font-medium text-ink mb-1">
      {label}
      {note && <span className="text-muted"> ({note})</span>}
    </span>
  );
}
