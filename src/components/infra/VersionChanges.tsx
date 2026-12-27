import { CiBadge } from "@/components/ci/CiBadge";
import { Notice } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import type { ChangedFile, CiState, PreviewCommit } from "@/types";

const CHANGES: Record<string, { name: string; className: string }> = {
  A: { name: "added", className: "text-fineink" },
  D: { name: "deleted", className: "text-badink" },
  M: { name: "changed", className: "text-busyink" },
  R: { name: "renamed", className: "text-muted" },
};

export function Commits({ commits, ci = {} }: { commits: PreviewCommit[]; ci?: Record<string, CiState> }) {
  return (
    <ul className="flex flex-col gap-1.5 text-sm">
      {commits.map((commit) => (
        <li key={commit.hash} className="flex gap-3">
          <code className="font-mono text-xs leading-5 text-muted">{commit.hash.slice(0, 7)}</code>
          <span className="min-w-0 flex-1 text-ink">{commit.subject}</span>
          <CiBadge state={ci[commit.hash]} />
          <span className="text-xs leading-5 text-muted" title={formatTime(commit.at)}>
            {commit.author}
          </span>
        </li>
      ))}
    </ul>
  );
}

export function LostCommits({ text, commits }: { text: string; commits: PreviewCommit[] }) {
  if (commits.length === 0) return null;
  return (
    <div>
      <Notice kind="warning">{text}</Notice>
      <div className="mt-3 px-4">
        <Commits commits={commits} />
      </div>
    </div>
  );
}

export function ChangedFiles({ files, more }: { files: ChangedFile[]; more: number }) {
  if (files.length === 0) return null;
  return (
    <section>
      <h4 className="mb-2 font-semibold text-ink">Files ({files.length + more})</h4>
      <ul className="max-h-60 overflow-auto rounded-2xl bg-well px-4 py-3 font-mono text-xs leading-5 text-ink">
        {files.map((file) => (
          <li key={file.path} className="flex gap-3">
            <span className={`w-16 shrink-0 ${CHANGES[file.change]?.className ?? "text-muted"}`}>{CHANGES[file.change]?.name ?? file.change}</span>
            <span className="break-all">{file.path}</span>
          </li>
        ))}
        {more > 0 && <li className="text-muted">and {more} more</li>}
      </ul>
    </section>
  );
}

/** Tomorrow at three, as the field for a time wants it. */
export function tonight(): string {
  const at = new Date();
  at.setDate(at.getDate() + 1);
  const two = (value: number) => String(value).padStart(2, "0");
  return `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}T03:00`;
}
