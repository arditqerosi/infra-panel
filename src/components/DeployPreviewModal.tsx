import { useEffect, useState } from "react";
import { api } from "@/api";
import { Button } from "@/components/Button";
import { Spinner } from "@/components/Spinner";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import type { DeployPreview, PreviewCommit, Project } from "@/types";

const CHANGES: Record<string, { name: string; className: string }> = {
  A: { name: "added", className: "text-fineink" },
  D: { name: "deleted", className: "text-badink" },
  M: { name: "changed", className: "text-busyink" },
  R: { name: "renamed", className: "text-muted" },
};

interface Props {
  project: Project;
  /** When a deploy is planned. */
  plannedAt?: string;
  onClose: () => void;
  onDeploy: () => void;
  onPlanned: () => void;
}

function Commits({ commits }: { commits: PreviewCommit[] }) {
  return (
    <ul className="flex flex-col gap-1.5 text-sm">
      {commits.map((commit) => (
        <li key={commit.hash} className="flex gap-3">
          <code className="font-mono text-xs leading-5 text-muted">{commit.hash.slice(0, 7)}</code>
          <span className="min-w-0 flex-1 text-ink">{commit.subject}</span>
          <span className="text-xs leading-5 text-muted" title={formatTime(commit.at)}>
            {commit.author}
          </span>
        </li>
      ))}
    </ul>
  );
}

/** Tomorrow at three, as the field for a time wants it. */
function tonight(): string {
  const at = new Date();
  at.setDate(at.getDate() + 1);
  const two = (value: number) => String(value).padStart(2, "0");
  return `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}T03:00`;
}

export function DeployPreviewModal({ project, plannedAt, onClose, onDeploy, onPlanned }: Props) {
  const [preview, setPreview] = useState<DeployPreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [at, setAt] = useState(tonight);
  const hasRepo = !!project.repo_url;

  useEffect(() => {
    if (!hasRepo) return;
    api.previewDeploy(project.id).then(setPreview).catch((e) => setError(String(e)));
  }, [project.id, hasRepo]);

  function plan(time: string | null) {
    setPlanError(null);
    api.planDeploy(project.id, time).then(onPlanned).catch((e) => setPlanError(String(e)));
  }

  return (
    <Modal title={`Next deploy · ${project.name}`} onClose={onClose} wide>
      <div className="flex flex-col gap-6">
        {!hasRepo && <Notice>This project has no repository, so there is nothing to compare. A deploy pulls newer images and builds what is on the server.</Notice>}
        {error && <Notice kind="error">{error}</Notice>}
        {hasRepo && !preview && !error && <Spinner />}
        {preview && (
          <>
            {preview.overwritten.length > 0 && (
              <Notice kind="warning">
                {`These files were edited on the server. The deploy overwrites them:\n${preview.overwritten.join("\n")}`}
              </Notice>
            )}
            {preview.dropped.length > 0 && (
              <div>
                <Notice kind="warning">These commits are on the server but not on {project.branch}. The deploy removes them from the server.</Notice>
                <div className="mt-3 px-4">
                  <Commits commits={preview.dropped} />
                </div>
              </div>
            )}
            <section>
              <h4 className="mb-2 font-semibold text-ink">
                {preview.commits.length === 0 ? "No new commits" : `New commits (${preview.commits.length >= 100 ? "100 newest" : preview.commits.length})`}
              </h4>
              {preview.commits.length === 0 ? (
                <p className="text-sm text-muted">The server already has the newest commit of {project.branch}. A deploy builds and starts it again.</p>
              ) : (
                <Commits commits={preview.commits} />
              )}
            </section>
            {preview.files.length > 0 && (
              <section>
                <h4 className="mb-2 font-semibold text-ink">Files ({preview.files.length + preview.more_files})</h4>
                <ul className="max-h-60 overflow-auto rounded-2xl bg-well px-4 py-3 font-mono text-xs leading-5 text-ink">
                  {preview.files.map((file) => (
                    <li key={file.path} className="flex gap-3">
                      <span className={`w-16 shrink-0 ${CHANGES[file.change]?.className ?? "text-muted"}`}>{CHANGES[file.change]?.name ?? file.change}</span>
                      <span className="break-all">{file.path}</span>
                    </li>
                  ))}
                  {preview.more_files > 0 && <li className="text-muted">and {preview.more_files} more</li>}
                </ul>
              </section>
            )}
          </>
        )}

        <section className="border-t border-line pt-5">
          {plannedAt && (
            <div className="mb-4 flex flex-wrap items-center gap-3">
              <p className="flex-1 text-sm text-ink">Planned for {formatTime(plannedAt)}.</p>
              <Button size="sm" variant="danger" onClick={() => plan(null)}>
                Cancel the plan
              </Button>
            </div>
          )}
          {planError && (
            <div className="mb-3">
              <Notice kind="error">{planError}</Notice>
            </div>
          )}
          <div className="flex flex-wrap items-end gap-3">
            <TextField type="datetime-local" label="Deploy later" value={at} onChange={setAt} />
            <Button variant="secondary" disabled={!at} onClick={() => plan(new Date(at).toISOString())}>
              {plannedAt ? "Change the time" : "Plan"}
            </Button>
            <Button className="ml-auto" onClick={onDeploy}>
              Deploy now
            </Button>
          </div>
          <p className="mt-2 text-xs text-muted">
            A planned deploy takes the newest commit of that moment. The app must run and the computer must be awake then;
            up to 15 minutes late still counts, after that you get a notification instead.
          </p>
        </section>
      </div>
    </Modal>
  );
}
