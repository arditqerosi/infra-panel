import { KeyboardEvent, ReactNode, useEffect, useRef, useState } from "react";
import { FieldLabel } from "@/components/FieldLabel";
import { fieldHint } from "@/components/TextField";

export interface SelectOption {
  value: string;
  label: string;
}

interface Props {
  value: string;
  onChange: (value: string) => void;
  options: SelectOption[];
  /** Shown when `value` matches no option. */
  placeholder?: string;
  label?: string;
  hint?: ReactNode;
  title?: string;
  /** For the whole field (width, flex). */
  className?: string;
}

/** The app's dropdown: a list in the app's own look, in place of the system's select. */
export function Select({ value, onChange, options, placeholder = "Choose…", label, hint, title, className = "" }: Props) {
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  const selected = options.find((option) => option.value === value);

  useEffect(() => {
    if (!open) return;
    const close = (event: MouseEvent) => {
      if (!box.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", close);
    return () => document.removeEventListener("mousedown", close);
  }, [open]);

  function toggle() {
    setActive(Math.max(0, options.findIndex((option) => option.value === value)));
    setOpen(!open);
  }

  function choose(option: SelectOption) {
    onChange(option.value);
    setOpen(false);
  }

  function onKeyDown(event: KeyboardEvent) {
    if (event.key === "Escape") return setOpen(false);
    if (!["ArrowDown", "ArrowUp", "Enter", " "].includes(event.key)) return;
    event.preventDefault();
    if (!open) return toggle();
    if (event.key === "ArrowDown") setActive((index) => Math.min(options.length - 1, index + 1));
    else if (event.key === "ArrowUp") setActive((index) => Math.max(0, index - 1));
    else if (options[active]) choose(options[active]);
  }

  return (
    <div className={className}>
      <FieldLabel label={label} />
      <div ref={box} className="relative">
        <button
          type="button"
          title={title}
          aria-haspopup="listbox"
          aria-expanded={open}
          onClick={toggle}
          onKeyDown={onKeyDown}
          className="field w-full px-4 py-2 rounded-2xl text-sm text-left flex items-center gap-2"
        >
          <span className={`flex-1 truncate ${selected ? "text-ink" : "text-muted"}`}>
            {selected?.label ?? placeholder}
          </span>
          <svg className={`w-4 h-4 shrink-0 text-muted transition-transform ${open ? "rotate-180" : ""}`} fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M19 9l-7 7-7-7" />
          </svg>
        </button>
        {open && (
          <ul role="listbox" className="select-list absolute z-40 mt-1 w-full min-w-max max-h-64 overflow-auto rounded-xl py-1 shadow-2xl">
            {options.map((option, index) => (
              <li
                key={option.value}
                role="option"
                aria-selected={option.value === value}
                onMouseEnter={() => setActive(index)}
                onMouseDown={(event) => {
                  event.preventDefault();
                  choose(option);
                }}
                className={`px-3 py-2 text-sm cursor-pointer flex items-center gap-2 ${
                  index === active ? "bg-accent text-onaccent" : "text-ink"
                }`}
              >
                <span className="flex-1 truncate">{option.label}</span>
                {option.value === value && <span aria-hidden="true">✓</span>}
              </li>
            ))}
            {options.length === 0 && <li className="px-3 py-2 text-sm text-muted">Nothing to choose</li>}
          </ul>
        )}
      </div>
      {hint && <span className={`block ${fieldHint}`}>{hint}</span>}
    </div>
  );
}
