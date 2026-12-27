import { Fragment, useEffect, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useService } from "@/di";
import { CiService } from "@/services/ci.service";
import { Button } from "@/components/Button";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Pagination } from "@/components/Pagination";
import { Spinner } from "@/components/Spinner";
import { CiJobs } from "@/components/ci/CiJobs";
import { CiStatus } from "@/components/ci/CiStatus";
import { ScanStep } from "@/components/ci/ScanStep";
import { StartCiModal } from "@/components/ci/StartCiModal";
import { Modal } from "@/components/infra/Modal";
import { Notice, td, th } from "@/components/infra/bits";
import { formatAge, formatTime } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import type { CiRun, Project } from "@/types";

const WHILE_IT_RUNS = 10_000;
/** A host shows what was just started a moment later. */
const AFTER_A_CHANGE = 3_000;

interface Props {
  project: Project;
  onClose: () => void;
}

export function CiRunsModal({ project, onClose }: Props) {
  const ciService = useService(CiService);
  const [runs, setRuns] = useState<CiRun[] | null>(null);
  const [allBranches, setAllBranches] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [look, setLook] = useState(0);
  const [openId, setOpenId] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [scan, setScan] = useState(false);
  const [asked, setAsked] = useState<{ run: CiRun; action: "rerun" | "cancel" } | null>(null);
  const pages = usePaged(runs ?? [], 10);

  useEffect(() => {
    let gone = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    ciService
      .listCiRuns(project.id, allBranches)
      .then((found) => {
        if (gone) return;
        setRuns(found);
        if (found.some((run) => run.state === "running")) timer = setTimeout(() => setLook((n) => n + 1), WHILE_IT_RUNS);
      })
      .catch((e) => {
        if (!gone) setError(String(e));
      });
    return () => {
      gone = true;
      clearTimeout(timer);
    };
  }, [project.id, allBranches, look]);

  function changed() {
    setTimeout(() => setLook((n) => n + 1), AFTER_A_CHANGE);
  }

  function confirmed() {
    if (!asked) return;
    const call = asked.action === "rerun" ? ciService.rerunCiRun : ciService.cancelCiRun;
    setError(null);
    call(project.id, asked.run.id).then(changed).catch((e) => setError(String(e)));
    setAsked(null);
  }

  return (
    <Modal title={`CI · ${project.name}`} onClose={onClose} wide>
      <div className="flex flex-col gap-5">
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" onClick={() => setStarting(true)}>
            Start a run
          </Button>
          <Button
            size="sm"
            variant="secondary"
            active={allBranches}
            aria-pressed={allBranches}
            onClick={() => {
              setRuns(null);
              setError(null);
              setAllBranches(!allBranches);
            }}
          >
            All branches and tags
          </Button>
          <Button size="sm" variant="secondary" active={scan} aria-pressed={scan} onClick={() => setScan(!scan)}>
            Image scan step
          </Button>
        </div>
        {scan && <ScanStep />}
        {error && <Notice kind="error">{error}</Notice>}
        {!runs && !error && <Spinner />}
        {runs?.length === 0 && (
          <p className="text-sm text-muted">{allBranches ? "No CI has run for this repository." : `No CI has run on ${project.branch}.`}</p>
        )}
        {runs && runs.length > 0 && (
          <div>
            <table className="w-full">
              <thead>
                <tr>
                  <th className={th}>Status</th>
                  <th className={th}>Run</th>
                  <th className={th}>Commit</th>
                  <th className={th}>Started</th>
                  <th className={th} />
                </tr>
              </thead>
              <tbody>
                {pages.shown.map((run) => (
                  <Fragment key={run.id}>
                    <tr className="border-t border-line">
                      <td className={td}>
                        <CiStatus state={run.state} detail={run.detail} />
                      </td>
                      <td className={td}>
                        {run.name} <span className="text-muted">#{run.number}</span>
                        {allBranches && <span className="text-muted"> · {run.branch}</span>}
                      </td>
                      <td className={td}>
                        <code className="font-mono text-xs text-muted">{run.commit.slice(0, 7)}</code> {run.title}
                      </td>
                      <td className={td} title={formatTime(run.started_at)}>
                        {formatAge(run.started_at)} ago
                      </td>
                      <td className={td}>
                        <div className="flex flex-wrap justify-end gap-2">
                          <Button size="sm" variant="secondary" active={openId === run.id} onClick={() => setOpenId(openId === run.id ? null : run.id)}>
                            Jobs
                          </Button>
                          {run.can_rerun && (
                            <Button size="sm" variant="secondary" onClick={() => setAsked({ run, action: "rerun" })}>
                              Run again
                            </Button>
                          )}
                          {run.can_cancel && (
                            <Button size="sm" variant="danger" onClick={() => setAsked({ run, action: "cancel" })}>
                              Cancel
                            </Button>
                          )}
                          {run.url.startsWith("https://") && (
                            <Button size="sm" variant="secondary" onClick={() => openUrl(run.url).catch((e) => setError(String(e)))}>
                              Open
                            </Button>
                          )}
                        </div>
                      </td>
                    </tr>
                    {openId === run.id && (
                      <tr>
                        <td colSpan={5} className="px-3 pb-3">
                          <CiJobs projectId={project.id} run={run} look={look} onChanged={changed} />
                        </td>
                      </tr>
                    )}
                  </Fragment>
                ))}
              </tbody>
            </table>
            <Pagination {...pages.pager} />
          </div>
        )}
      </div>

      <ConfirmModal
        open={!!asked}
        danger={asked?.action === "cancel"}
        title={asked?.action === "cancel" ? `Cancel run #${asked.run.number}?` : `Run #${asked?.run.number ?? ""} again?`}
        message={
          asked?.action === "cancel"
            ? "Its jobs are stopped where they are. A deploy that is under way may be left half done."
            : `It takes the code of commit ${asked?.run.commit.slice(0, 7) ?? ""}. If jobs failed, only those run again where the host can do that. If this run deploys, that commit is deployed.`
        }
        confirmText={asked?.action === "cancel" ? "Cancel the run" : "Run again"}
        cancelText="Back"
        onConfirm={confirmed}
        onCancel={() => setAsked(null)}
      />

      {starting && (
        <StartCiModal
          project={project}
          onClose={() => setStarting(false)}
          onStarted={() => {
            setStarting(false);
            changed();
          }}
        />
      )}
    </Modal>
  );
}
