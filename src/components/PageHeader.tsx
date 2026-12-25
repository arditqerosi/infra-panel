import { ReactNode } from "react";

interface Props {
  title: ReactNode;
  /** Next to the title. */
  tags?: ReactNode;
  note?: ReactNode;
  /** Buttons on the right. */
  children?: ReactNode;
}

/** The top of a page: what it is, and what can be done with it. */
export function PageHeader({ title, tags, note, children }: Props) {
  return (
    <header className="mb-8 flex flex-wrap items-start justify-between gap-x-6 gap-y-4">
      <div className="min-w-0">
        <div className="flex flex-wrap items-center gap-3">
          <h1 className="text-3xl font-semibold tracking-tight text-ink break-words">{title}</h1>
          {tags}
        </div>
        {note && <p className="mt-1.5 text-sm text-muted">{note}</p>}
      </div>
      {children && <div className="flex flex-wrap items-center gap-2">{children}</div>}
    </header>
  );
}
