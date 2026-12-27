import { useEffect, useState } from "react";
import { useService } from "@/di";
import { CiService } from "@/services/ci.service";
import { Button } from "@/components/Button";
import { Select } from "@/components/Select";
import { Spinner } from "@/components/Spinner";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import { formatAge } from "@/lib/format";
import type { CiRun, CiWorkflow, Project } from "@/types";

interface Props {
  project: Project;
  onClose: () => void;
  onStarted: () => void;
}

/** Asks what to start before anything runs. */
export function StartCiModal({ project, onClose, onStarted }: Props) {
  const ciService = useService(CiService);
  const [workflows, setWorkflows] = useState<CiWorkflow[] | null>(null);
  const [runs, setRuns] = useState<CiRun[]>([]);
  const [workflow, setWorkflow] = useState("");
  const [busy, setBusy] = useState<"start" | "rerun" | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    Promise.all([ciService.listCiWorkflows(project.id), ciService.listCiRuns(project.id, false)])
      .then(([found, runs]) => {
        setWorkflows(found);
        setRuns(runs);
        const deploys = found.find((one) => /deploy|release/i.test(`${one.name} ${one.path}`));
        setWorkflow((deploys ?? found[0])?.id ?? "");
      })
      .catch((e) => setError(String(e)));
  }, [project.id]);

  const last = runs.find((run) => run.workflow === workflow);

  async function run(what: "start" | "rerun", action: () => Promise<void>) {
    setBusy(what);
    setError(null);
    try {
      await action();
      onStarted();
    } catch (e) {
      setError(String(e));
      setBusy(null);
    }
  }

  return (
    <Modal title={`Run CI · ${project.name}`} onClose={onClose}>
      <div className="flex flex-col gap-5">
        {project.deployed_by === "ci" && <p className="text-sm text-ink">CI deploys this project. This app only starts it.</p>}
        <p className="text-sm text-muted">
          What a run does, such as a test or a deploy, is decided by the repository. It takes the code of {project.branch}.
        </p>
        {error && <Notice kind="error">{error}</Notice>}
        {!workflows && !error && <Spinner />}
        {workflows && (
          <>
            {workflows.length > 0 && (
              <Select
                label="Workflow"
                value={workflow}
                onChange={setWorkflow}
                options={workflows.map((one) => ({ value: one.id, label: `${one.name} (${one.path.replace(".github/workflows/", "")})` }))}
              />
            )}
            {last && (
              <p className="text-sm text-muted">
                Last run: #{last.number}, commit {last.commit.slice(0, 7)}, {last.detail.replace(/_/g, " ")}, {formatAge(last.started_at)} ago.
                {last.can_rerun && " Running it again takes the code of that commit, and when jobs failed only those."}
              </p>
            )}
            <div className="flex flex-wrap justify-end gap-3">
              <Button variant="secondary" onClick={onClose}>
                Cancel
              </Button>
              {last?.can_rerun && (
                <Button variant="secondary" loading={busy === "rerun"} disabled={!!busy} onClick={() => run("rerun", () => ciService.rerunCiRun(project.id, last.id))}>
                  Run #{last.number} again
                </Button>
              )}
              <Button loading={busy === "start"} disabled={!!busy} onClick={() => run("start", () => ciService.startCiRun(project.id, workflow || undefined))}>
                Start a new run
              </Button>
            </div>
          </>
        )}
      </div>
    </Modal>
  );
}
