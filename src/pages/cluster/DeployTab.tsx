import { useEffect, useRef, useState } from "react";
import { IBackend, useService } from "@/di";
import { PipelineService } from "@/services/pipeline.service";
import { Button, Card, ConfirmModal, Pagination, Spinner, TextField } from "@/components";
import { codeColors } from "@/components/CodeArea";
import { SearchInput } from "@/components/SearchInput";
import { Notice, SectionTitle, StatusBadge, td, th } from "@/components/infra/bits";
import { VersionPreviewModal } from "@/components/infra/VersionPreviewModal";
import { formatAge, formatTime } from "@/lib/format";
import { PAGE_SIZE, pagerOf, usePaged } from "@/lib/usePaged";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import type { ImageCheck, LockInfo, PipelineEvent, PipelineRun, PlannedRun, RunDetail, RunKind, Version } from "@/types";

const STEP_BAR: Record<string, string> = {
  success: "bg-fine",
  running: "bg-busy animate-pulse",
  failed: "bg-bad",
};

interface Ask {
  version: Version;
  kind: RunKind;
  skipImageCheck: boolean;
}

export function DeployTab() {
  const backend = useService(IBackend);
  const pipelineService = useService(PipelineService);
  const { cluster, profile, profileError } = useCluster();
  const pipeline = profile?.profile.pipeline;
  const [versions, setVersions] = useState<Version[] | null>(null);
  const [versionsError, setVersionsError] = useState<string | null>(null);
  const [selected, setSelected] = useState<Version | null>(null);
  const [checks, setChecks] = useState<ImageCheck[] | null>(null);
  const [checksError, setChecksError] = useState<string | null>(null);
  const [lock, setLock] = useState<LockInfo | null>(null);
  const [runs, setRuns] = useState<PipelineRun[]>([]);
  const [runTotal, setRunTotal] = useState(0);
  const [runPage, setRunPage] = useState(1);
  const [runSearch, setRunSearch] = useState("");
  // Also in a ref: the listener of a running deploy reloads the list long after it was set up.
  const runSearchNow = useRef("");
  const versionPages = usePaged(versions ?? [], 15);
  const [detail, setDetail] = useState<RunDetail | null>(null);
  const [liveLines, setLiveLines] = useState<Record<string, string[]>>({});
  const [openStep, setOpenStep] = useState<string | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [preview, setPreview] = useState(false);
  const [planned, setPlanned] = useState<PlannedRun | null>(null);
  const [confirmUnlock, setConfirmUnlock] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [registry, setRegistry] = useState<{ user: string; token: string } | null>(null);
  const logBox = useRef<HTMLPreElement>(null);

  const running = detail?.run.status === "running";

  function loadVersions() {
    setVersions(null);
    setVersionsError(null);
    pipelineService.listVersions(cluster.id).then(setVersions).catch((e) => setVersionsError(String(e)));
  }

  /** Page 1 holds the newest runs: where a run that just started or ended shows up. */
  function loadRuns(page = 1) {
    setRunPage(page);
    return pipelineService.listPipelineRuns(cluster.id, PAGE_SIZE, (page - 1) * PAGE_SIZE, runSearchNow.current).then((found) => {
      setRuns(found.runs);
      setRunTotal(found.total);
      return found.runs;
    });
  }

  function loadLock() {
    pipelineService.deployLockStatus(cluster.id).then(setLock).catch(() => setLock(null));
  }

  function loadPlanned() {
    pipelineService.plannedRun(cluster.id).then(setPlanned).catch(() => setPlanned(null));
  }

  // A plan starts without this window: look for it while the tab is open.
  const now = useRef(() => {});
  now.current = () => {
    loadPlanned();
    if (!detail) loadRuns().then((list) => {
      const active = list.find((run) => run.status === "running");
      if (active) follow(active.id);
    });
  };
  useEffect(() => {
    if (!planned) return;
    const timer = setInterval(() => now.current(), 20_000);
    return () => clearInterval(timer);
  }, [planned]);

  useEffect(() => {
    if (!profile) return;
    loadPlanned();
    setDetail(null);
    setSelected(null);
    loadLock();
    loadRuns().then((list) => {
      // A run that is still going (this tab was left and opened again): show it.
      const active = list.find((run) => run.status === "running");
      if (active) follow(active.id);
    });
    if (profile.profile.versions) loadVersions();
  }, [cluster.id, profile]);

  useEffect(() => {
    if (!selected) return;
    let cancelled = false;
    setChecks(null);
    setChecksError(null);
    pipelineService
      .checkVersionImages(cluster.id, selected.id)
      .then((result) => !cancelled && setChecks(result))
      .catch((e) => !cancelled && setChecksError(String(e)));
    return () => {
      cancelled = true;
    };
  }, [cluster.id, selected]);

  // The steps and log of one run, pushed by the backend while it runs.
  const stopFollowing = useRef<(() => void) | null>(null);
  const following = useRef(0);
  useEffect(
    () => () => {
      following.current += 1;
      stopFollowing.current?.();
    },
    [],
  );

  async function subscribe(runId: string) {
    // Two calls can overlap (listening starts asynchronously): only the latest keeps its listener.
    const mine = ++following.current;
    stopFollowing.current?.();
    stopFollowing.current = null;
    setLiveLines({});
    const stop = await backend.listen<PipelineEvent>(`pipeline:${runId}`, ({ payload }) => {
      const stepId = payload.step_id;
      if (stepId && payload.line != null) {
        setLiveLines((old) => ({ ...old, [stepId]: [...(old[stepId] ?? []), payload.line!] }));
      }
      if (stepId && payload.status) {
        if (payload.status === "running") setOpenStep(stepId);
        setDetail((old) =>
          old && { ...old, steps: old.steps.map((s) => (s.step_id === stepId ? { ...s, status: payload.status! } : s)) },
        );
      }
      if (payload.done) {
        pipelineService.getPipelineRun(runId).then(setDetail);
        loadRuns();
        loadLock();
        if (profile?.profile.versions) loadVersions();
      }
    });
    if (mine !== following.current) {
      stop();
      return;
    }
    stopFollowing.current = stop;
  }

  async function follow(runId: string) {
    await subscribe(runId);
    setDetail(await pipelineService.getPipelineRun(runId));
  }

  async function start(version: string, kind: RunKind, onlyStep?: string, skipImageCheck = false) {
    setError(null);
    const runId = crypto.randomUUID();
    try {
      // Listening starts before the run does, so its first line is not missed.
      setDetail(null);
      await subscribe(runId);
      await pipelineService.startPipeline(cluster.id, version, kind, onlyStep, skipImageCheck, runId);
      setDetail(await pipelineService.getPipelineRun(runId));
      loadRuns();
      loadLock();
    } catch (e) {
      stopFollowing.current?.();
      setError(String(e));
    }
  }

  useEffect(() => {
    if (logBox.current) logBox.current.scrollTop = logBox.current.scrollHeight;
  }, [liveLines, openStep]);

  if (profileError) return <Notice kind="warning">Deploys need the stack's profile: {profileError}</Notice>;
  if (!profile) return <Spinner />;
  if (!pipeline) return <Notice>The profile has no pipeline, so there is nothing to deploy from here.</Notice>;

  const currentIndex = versions?.findIndex((v) => v.current) ?? -1;
  const selectedIndex = selected && versions ? versions.findIndex((v) => v.id === selected.id) : -1;
  // The list is newest first: a version below the current one is older.
  const isRollback = currentIndex >= 0 && selectedIndex > currentIndex;
  const missing = checks?.filter((c) => !c.present) ?? [];
  const keptSteps = pipeline.steps.filter((s) => s.rollback === "none");
  const canWrite = !cluster.read_only;

  const shownLog = (stepId: string) => {
    const step = detail?.steps.find((s) => s.step_id === stepId);
    return liveLines[stepId]?.join("\n") ?? step?.log ?? "";
  };

  const steps = detail?.steps ?? [];
  // Until a step is chosen: the one that runs, else the one that failed, else the last.
  const shownStep =
    steps.find((s) => s.step_id === openStep) ??
    steps.find((s) => s.status === "running") ??
    steps.find((s) => s.status === "failed") ??
    steps[steps.length - 1];

  return (
    <div className="flex flex-col gap-10">
      {lock && (
        <Notice kind={lock.expired ? "warning" : "info"}>
          <div className="flex items-center gap-3">
            <span>
              Deploy lock held by <b>{lock.holder}</b> since {formatTime(lock.since)}
              {lock.expired ? " — it has expired (its holder stopped renewing it)." : "."}
            </span>
            {canWrite && !running && (
              <Button size="sm" variant="danger" className="ml-auto" onClick={() => setConfirmUnlock(true)}>
                Release by force
              </Button>
            )}
          </div>
        </Notice>
      )}
      {error && <Notice kind="error">{error}</Notice>}
      {planned && (
        <Notice>
          <div className="flex items-center gap-3">
            <span>
              {planned.kind === "rollback" ? "Rollback to" : "Deploy of"}{" "}
              <b>{versions?.find((v) => v.id === planned.version)?.label ?? planned.version.slice(0, 12)}</b> planned for {formatTime(planned.at)}.
            </span>
            <Button size="sm" variant="danger" className="ml-auto" onClick={() => pipelineService.cancelPlannedRun(cluster.id).then(loadPlanned).catch((e) => setError(String(e)))}>
              Cancel the plan
            </Button>
          </div>
        </Notice>
      )}

      {detail && (
        <Card flat>
          <SectionTitle
            right={
              <div className="flex items-center gap-2">
                <StatusBadge status={detail.run.status} />
                {running && canWrite && (
                  <Button size="sm" variant="danger" onClick={() => pipelineService.stopPipeline(detail.run.id).catch((e) => setError(String(e)))} title="The step that is running finishes; the next ones are skipped">
                    Stop after this step
                  </Button>
                )}
                {!running && (
                  <Button size="sm" variant="secondary" onClick={() => setDetail(null)}>
                    Close
                  </Button>
                )}
              </div>
            }
          >
            {detail.run.kind === "rollback" ? "Rollback to" : detail.run.kind === "step" ? "One step on" : "Deploy of"}{" "}
            <span className="font-mono text-base">{detail.run.version.slice(0, 12)}</span>
          </SectionTitle>
          {detail.run.error && <Notice kind="error">{detail.run.error}</Notice>}
          <div className="mt-3 flex flex-wrap gap-2">
            {detail.steps.map((step) => (
              <Button
                key={step.step_id}
                variant="plain"
                aria-pressed={shownStep?.step_id === step.step_id}
                onClick={() => setOpenStep(step.step_id)}
                className={`flex-[1_1_9rem] rounded-3xl p-4 text-left ${shownStep?.step_id === step.step_id ? "bg-soft" : "bg-well hover:bg-soft"}`}
              >
                <span className={`mb-3 block h-2.5 rounded-full ${STEP_BAR[step.status] ?? "bg-line"}`} />
                <span className="mb-1 block text-sm font-medium text-ink">{step.name}</span>
                <StatusBadge status={step.status} />
              </Button>
            ))}
          </div>
          {shownStep && (
            <div className="mt-3">
              <pre
                ref={logBox}
                className="min-h-28 max-h-80 overflow-auto rounded-3xl p-5 font-mono text-xs leading-5 whitespace-pre-wrap break-all"
                style={codeColors}
              >
                {shownLog(shownStep.step_id) ||
                  (shownStep.status === "pending" ? "Not started." : shownStep.status === "skipped" ? "Skipped." : "No output.")}
              </pre>
              {shownStep.status === "failed" && !running && canWrite && !["checkout", "panel-backup"].includes(shownStep.step_id) && (
                <Button size="sm" variant="secondary" className="mt-3" onClick={() => start(detail.run.version, "step", shownStep.step_id)}>
                  Run this step again
                </Button>
              )}
            </div>
          )}
        </Card>
      )}

      <Card flat className="-m-1 overflow-x-auto p-1">
        <SectionTitle
          right={
            profile.profile.versions && (
              <div className="flex items-center gap-2">
                <SearchInput className="w-56" placeholder="Search versions" value={versionPages.search} onChange={versionPages.setSearch} />
                <Button size="sm" variant="secondary" onClick={loadVersions}>
                  Reload
                </Button>
              </div>
            )
          }
        >
          Versions
        </SectionTitle>
        {!profile.profile.versions ? (
          <Notice>The profile has no `versions` section, so the panel cannot list what can be deployed.</Notice>
        ) : versionsError ? (
          <Notice kind="error">{versionsError}</Notice>
        ) : !versions ? (
          <Spinner />
        ) : (
          <div>
            <table className="w-full">
              <tbody>
                {versionPages.shown.map((version) => (
                  <tr
                    key={version.id}
                    className={`border-t border-line cursor-pointer ${selected?.id === version.id ? "bg-soft" : "hover:bg-well"}`}
                    onClick={() => setSelected(version)}
                  >
                    <td className={`${td} font-mono text-xs whitespace-nowrap`}>{version.label}</td>
                    <td className={td}>
                      {version.subject}
                      {version.current && <span className="ml-2 text-xs px-2 py-0.5 rounded-full bg-tag text-tagink">checked out</span>}
                    </td>
                    <td className={`${td} whitespace-nowrap`}>{version.author}</td>
                    <td className={`${td} whitespace-nowrap`}>{formatAge(version.at)} ago</td>
                  </tr>
                ))}
              </tbody>
            </table>
            <Pagination {...versionPages.pager} />
          </div>
        )}

        {selected && (
          <div className="mt-4 pt-4 border-t border-line flex flex-col gap-3">
            <p className="text-sm text-ink">
              <span className="font-mono">{selected.label}</span> · {selected.subject}
            </p>
            {checksError ? (
              <Notice kind="error">{checksError}</Notice>
            ) : !checks ? (
              <p className="text-sm text-muted">Asking the registry for this version's images…</p>
            ) : checks.length === 0 ? (
              <p className="text-sm text-muted">The profile names no images to check.</p>
            ) : missing.length === 0 ? (
              <p className="text-sm text-fineink">All {checks.length} images are in the registry.</p>
            ) : (
              <Notice kind="warning">
                {missing.length} of {checks.length} images{" "}
                {missing.every((c) => c.error) ? "could not be checked" : "are missing or could not be checked"} for this version:
                {"\n"}
                {missing.map((c) => `${c.image}${c.error ? ` — ${c.error}` : ""}`).join("\n")}
              </Notice>
            )}
            {missing.some((c) => c.error) && (
              <div>
                {registry ? (
                  <div className="flex gap-2">
                    <TextField className="flex-1" placeholder="Registry user" value={registry.user} onChange={(user) => setRegistry({ ...registry, user })} />
                    <TextField className="flex-1" type="password" placeholder="Read-only token" value={registry.token} onChange={(token) => setRegistry({ ...registry, token })} />
                    <Button
                      onClick={async () => {
                        await pipelineService.setRegistryCredentials(cluster.id, registry.user, registry.token);
                        setRegistry(null);
                        setSelected({ ...selected });
                      }}
                    >
                      Save
                    </Button>
                  </div>
                ) : (
                  <Button size="sm" variant="secondary" onClick={() => setRegistry({ user: "", token: "" })}>
                    Set a registry token (private images)
                  </Button>
                )}
              </div>
            )}
            <div>
              <Button size="sm" variant="secondary" onClick={() => setPreview(true)}>
                {canWrite ? "What changes, or deploy later" : "What changes"}
              </Button>
            </div>
            {canWrite ? (
              <div className="flex gap-2">
                <Button
                  disabled={running || !checks || missing.length > 0}
                  variant={isRollback ? "danger" : "primary"}
                  onClick={() => setAsk({ version: selected, kind: isRollback ? "rollback" : "deploy", skipImageCheck: false })}
                >
                  {isRollback ? "Roll back to this version" : "Deploy this version"}
                </Button>
                {checks && missing.length > 0 && (
                  <Button
                    variant="secondary"
                    disabled={running}
                    onClick={() => setAsk({ version: selected, kind: isRollback ? "rollback" : "deploy", skipImageCheck: true })}
                    title="For a registry the panel cannot ask. The rollout fails if an image really is missing."
                  >
                    Run without the image check
                  </Button>
                )}
              </div>
            ) : (
              <Notice>This cluster is read-only: deploys are off.</Notice>
            )}
          </div>
        )}
      </Card>

      <Card flat className="-m-1 overflow-x-auto p-1">
        <SectionTitle
          right={
            <SearchInput
              className="w-64"
              placeholder="Search version, kind, result"
              value={runSearch}
              onChange={(text) => {
                setRunSearch(text);
                runSearchNow.current = text;
                loadRuns(1);
              }}
            />
          }
        >
          History
        </SectionTitle>
        {runTotal === 0 ? (
          <p className="text-sm text-muted">{runSearch ? "Nothing matches the search." : "Nothing was run from this panel yet."}</p>
        ) : (
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>When</th>
                <th className={th}>What</th>
                <th className={th}>Version</th>
                <th className={th}>Result</th>
              </tr>
            </thead>
            <tbody>
              {runs.map((run) => (
                <tr key={run.id} className="border-t border-line cursor-pointer hover:bg-well" onClick={() => follow(run.id)}>
                  <td className={`${td} whitespace-nowrap`}>{formatTime(run.started_at)}</td>
                  <td className={td}>{run.kind}</td>
                  <td className={`${td} font-mono text-xs`}>{run.version.slice(0, 12)}</td>
                  <td className={td}>
                    <StatusBadge status={run.status} detail={run.error} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <Pagination {...pagerOf(runPage, runTotal, PAGE_SIZE, loadRuns)} />
      </Card>

      {preview && selected && (
        <VersionPreviewModal
          clusterId={cluster.id}
          version={selected}
          kind={isRollback ? "rollback" : "deploy"}
          canPlan={canWrite}
          onClose={() => setPreview(false)}
          onPlanned={() => {
            setPreview(false);
            loadPlanned();
          }}
        />
      )}
      {ask && (
        <ConfirmModal
          open
          danger={ask.kind === "rollback" || cluster.environment === "production"}
          title={`${ask.kind === "rollback" ? "Roll back" : "Deploy"} ${cluster.name} ${ask.kind === "rollback" ? "to" : "with"} ${ask.version.label}?`}
          message={
            (ask.kind === "rollback"
              ? `The pipeline runs again with the older version. ${
                  keptSteps.length > 0
                    ? `It does NOT undo: ${keptSteps.map((s) => s.name ?? s.id).join(", ")}. The database keeps the newer schema, so the older code must be able to run on it.`
                    : "Steps that change data are not undone."
                }`
              : `${pipeline.steps.length} steps run in order and stop at the first that fails.`) +
            (cluster.environment === "production" ? " This is PRODUCTION." : "")
          }
          confirmText={ask.kind === "rollback" ? "Roll back" : "Deploy"}
          onConfirm={() => {
            start(ask.version.id, ask.kind, undefined, ask.skipImageCheck);
            setAsk(null);
          }}
          onCancel={() => setAsk(null)}
        />
      )}
      <ConfirmModal
        open={confirmUnlock}
        danger
        title="Release the deploy lock by force?"
        message={`Only do this when ${lock?.holder ?? "its holder"} is certainly not deploying any more. Two deploys at once can leave the cluster half on each version.`}
        confirmText="Release"
        onConfirm={() => {
          setConfirmUnlock(false);
          pipelineService.forceReleaseDeployLock(cluster.id).then(loadLock).catch((e) => setError(String(e)));
        }}
        onCancel={() => setConfirmUnlock(false)}
      />
    </div>
  );
}
