import { Button } from "@/components/Button";

interface Props<T extends string> {
  tabs: readonly (readonly [T, string])[];
  value: T;
  onChange: (value: T) => void;
}

/** Views of one page, one at a time. */
export function Tabs<T extends string>({ tabs, value, onChange }: Props<T>) {
  return (
    <div className="inline-flex flex-wrap gap-1 rounded-3xl bg-well p-1">
      {tabs.map(([id, name]) => (
        <Button
          key={id}
          variant="plain"
          aria-pressed={value === id}
          onClick={() => onChange(id)}
          className={`rounded-full px-4 py-2 text-sm ${value === id ? "bg-accent text-onaccent" : "text-muted hover:text-ink"}`}
        >
          {name}
        </Button>
      ))}
    </div>
  );
}
