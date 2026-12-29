import type { ReactNode } from "react";

interface Props {
  title: string;
  /** A `Tag` next to the title. */
  tag?: ReactNode;
  children?: ReactNode;
  /** Buttons. */
  right?: ReactNode;
}

/** One line of a list: what it is, how it is, and what can be done about it. */
export function Fact({ title, tag, children, right }: Props) {
  return (
    <li className="flex flex-wrap items-center justify-between gap-3 border-t border-line py-3 first:border-t-0">
      <div className="min-w-0 max-w-2xl">
        <div className="flex flex-wrap items-center gap-2 text-sm font-medium text-ink">
          {title}
          {tag}
        </div>
        {children && <div className="mt-0.5 text-sm text-muted break-words">{children}</div>}
      </div>
      {right && <div className="flex flex-wrap items-center gap-2">{right}</div>}
    </li>
  );
}
