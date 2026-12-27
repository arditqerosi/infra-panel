import { useEffect, useState } from "react";
import { useService } from "@/di";
import { CiService } from "@/services/ci.service";
import { Button } from "@/components/Button";
import { codeColors } from "@/components/CodeArea";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Spinner } from "@/components/Spinner";
import { CiStatus } from "@/components/ci/CiStatus";
import { Notice } from "@/components/infra/bits";
import type { CiJob, CiLog, CiRun } from "@/types";

interface Props {
  projectId: string;
  run: CiRun;
  /** Grows when the runs were read again. */
  look: number;
  onChanged: () => void;
}

/** The jobs of one run, with their steps and logs. */
export function CiJobs({ projectId, run, look, onChanged }: Props) {
  const ciService = useService(CiService);
  const [jobs, setJobs] = useState<CiJob[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [log, setLog] = useState<{ job: string; log?: CiLog } | null>(null);
  const [asked, setAsked] = useState<CiJob | null>(null);

  useEffect(() => {
    let gone = false;
    ciService
      .listCiJobs(projectId, run.id)
      .then((found) => {
        if (!gone) setJobs(found);
      })
      .catch((e) => {
        if (!gone) setError(String(e));
      });
    return () => {
      gone = true;
    };
  }, [projectId, run.id, look]);

  function showLog(job: CiJob) {
    if (log?.job === job.id) return setLog(null);
    setError(null);
    setLog({ job: job.id });
    ciService
      .ciJobLog(projectId, run.id, job.id)
      // Another log may have been opened meanwhile.
      .then((text) => setLog((open) => (open?.job === job.id ? { job: job.id, log: text } : open)))
      .catch((e) => {
        setError(String(e));
        setLog((open) => (open?.job === job.id ? null : open));
      });
  }

  function start(job: CiJob) {
    setAsked(null);
    setError(null);
    ciService
      .runCiJob(projectId, run.id, job.id, job.action!)
      .then(onChanged)
      .catch((e) => setError(String(e)));
  }

  return (
    <div className="flex flex-col gap-3 rounded-2xl border border-line p-4">
      {error && <Notice kind="error">{error}</Notice>}
      {!jobs && !error && <Spinner />}
      {jobs?.length === 0 && <p className="text-sm text-muted">This run has no jobs.</p>}
      {jobs?.map((job) => (
        <div key={job.id} className="flex flex-col gap-2">
          <div className="flex flex-wrap items-center gap-3">
            <CiStatus state={job.state} detail={job.detail} />
            <span className="min-w-0 flex-1 text-sm text-ink">
              {job.name}
              {job.stage && <span className="text-muted"> · {job.stage}</span>}
            </span>
            {job.has_log && (
              <Button size="sm" variant="secondary" active={log?.job === job.id} onClick={() => showLog(job)}>
                Log
              </Button>
            )}
            {job.action && (
              <Button size="sm" variant="secondary" onClick={() => setAsked(job)}>
                {job.action === "start" ? "Start" : "Run again"}
              </Button>
            )}
          </div>
          {job.steps.length > 0 && (
            <ul className="flex flex-col gap-1 pl-5">
              {job.steps.map((step, index) => (
                <li key={index} className="flex gap-3 text-xs">
                  <CiStatus state={step.state} detail={step.detail} small />
                  <span className="text-muted">{step.name}</span>
                </li>
              ))}
            </ul>
          )}
          {log?.job === job.id &&
            (log.log ? (
              <>
                {log.log.cut && <p className="text-xs text-muted">This is the end of a long log. The whole one is at the git host.</p>}
                <pre className="max-h-96 overflow-auto rounded-2xl p-4 font-mono text-xs leading-5 whitespace-pre-wrap" style={codeColors}>
                  {log.log.text || "The log is empty."}
                </pre>
              </>
            ) : (
              <Spinner />
            ))}
        </div>
      ))}
      <ConfirmModal
        open={!!asked}
        title={asked?.action === "start" ? `Start ${asked.name}?` : `Run ${asked?.name ?? ""} again?`}
        message={`It runs with the code of commit ${run.commit.slice(0, 7)}. If this job deploys, that commit is deployed.`}
        confirmText={asked?.action === "start" ? "Start" : "Run again"}
        onConfirm={() => asked && start(asked)}
        onCancel={() => setAsked(null)}
      />
    </div>
  );
}
