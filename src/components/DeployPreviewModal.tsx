import { useEffect, useState } from "react";
import { useService } from "@/di";
import { CiService } from "@/services/ci.service";
import { ProjectService } from "@/services/project.service";
import { Button } from "@/components/Button";
import { Spinner } from "@/components/Spinner";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { ChangedFiles, Commits, LostCommits, tonight } from "@/components/infra/VersionChanges";
import { Notice } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import type { CiState, DeployPreview, Project } from "@/types";

interface Props {
  project: Project;
  /** When a deploy is planned. */
  plannedAt?: string;
  onClose: () => void;
  onDeploy: () => void;
  onPlanned: () => void;
}

export function DeployPreviewModal({ project, plannedAt, onClose, onDeploy, onPlanned }: Props) {
  const ciService = useService(CiService);
  const projectService = useService(ProjectService);
  const [preview, setPreview] = useState<DeployPreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [at, setAt] = useState(tonight);
  const [ci, setCi] = useState<Record<string, CiState>>({});
  const [ciError, setCiError] = useState<string | null>(null);
  const hasRepo = !!project.repo_url;
  const byCi = project.deployed_by === "ci";

  useEffect(() => {
    if (!hasRepo) return;
    projectService.previewDeploy(project.id).then(setPreview).catch((e) => setError(String(e)));
  }, [project.id, hasRepo]);

  useEffect(() => {
    if (!preview?.commits.length) return;
    ciService
      .ciStates(project.id, preview.commits.map((commit) => commit.hash))
      .then(setCi)
      .catch((e) => setCiError(String(e)));
  }, [project.id, preview]);

  function plan(time: string | null) {
    setPlanError(null);
    projectService.planDeploy(project.id, time).then(onPlanned).catch((e) => setPlanError(String(e)));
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
            <LostCommits
              text={`These commits are on the server but not on ${project.branch}. The deploy removes them from the server.`}
              commits={preview.dropped}
            />
            <section>
              <h4 className="mb-2 font-semibold text-ink">
                {preview.commits.length === 0 ? "No new commits" : `New commits (${preview.commits.length >= 100 ? "100 newest" : preview.commits.length})`}
              </h4>
              {preview.commits.length === 0 ? (
                <p className="text-sm text-muted">The server already has the newest commit of {project.branch}. A deploy builds and starts it again.</p>
              ) : (
                <Commits commits={preview.commits} ci={ci} />
              )}
              {ciError && <p className="mt-2 text-xs text-muted">CI of these commits is not known. {ciError}</p>}
              {preview.commits.length > 20 && Object.keys(ci).length > 0 && (
                <p className="mt-2 text-xs text-muted">CI is shown for the newest 20.</p>
              )}
            </section>
            <ChangedFiles files={preview.files} more={preview.more_files} />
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
            {!byCi && (
              <>
                <TextField type="datetime-local" label="Deploy later" value={at} onChange={setAt} />
                <Button variant="secondary" disabled={!at} onClick={() => plan(new Date(at).toISOString())}>
                  {plannedAt ? "Change the time" : "Plan"}
                </Button>
              </>
            )}
            <Button className="ml-auto" onClick={onDeploy}>
              {byCi ? "Run CI" : "Deploy now"}
            </Button>
          </div>
          <p className="mt-2 text-xs text-muted">
            {byCi
              ? "CI deploys this project, so this app only starts its run. Another time can be planned in the CI itself."
              : "A planned deploy takes the newest commit of that moment. The app must run and the computer must be awake then; up to 15 minutes late still counts, after that you get a notification instead."}
            {!byCi && project.only_when_ci_passed && " It waits for CI in those 15 minutes, and does not run when CI did not pass."}
          </p>
        </section>
      </div>
    </Modal>
  );
}
