interface Props {
  value: string;
  /** Without it the text can only be read. */
  onChange?: (value: string) => void;
  /** Height and other layout. */
  className?: string;
}

export const codeBox = "w-full overflow-auto rounded-2xl p-4 font-mono text-xs leading-5 whitespace-pre";
export const codeColors = { backgroundColor: "#08161c", color: "#cfe3e5" };

/** A block of code or configuration, in the terminal's colors. */
export function CodeArea({ value, onChange, className = "" }: Props) {
  return (
    <textarea
      className={`${codeBox} resize-none outline-none ${className}`}
      style={codeColors}
      spellCheck={false}
      autoCapitalize="off"
      autoCorrect="off"
      readOnly={!onChange}
      value={value}
      onChange={(e) => onChange?.(e.target.value)}
    />
  );
}
