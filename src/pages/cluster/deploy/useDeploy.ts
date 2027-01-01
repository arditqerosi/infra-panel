import { useEffect, useRef, useState } from "react";
import { IBackend, useService } from "@/di";
import { PAGE_SIZE, usePaged } from "@/lib/usePaged";
import type { Ask } from "@/pages/cluster/deploy/ConfirmRun";
import type { RegistryLogin } from "@/pages/cluster/deploy/SelectedVersion";
import { PipelineService } from "@/services/pipeline.service";
import type { Cluster, ImageCheck, LoadedProfile, LockInfo, PipelineEvent, PipelineRun, PlannedRun, RunDetail, RunKind, Version } from "@/types";

/** The state of the Deploy screen: versions, the lock, the plan, the history and the run that is followed. */
export function useDeploy(cluster: Cluster, profile: LoadedProfile | null) {
  const backend = useService(IBackend);
  const pipelineService = useService(PipelineService);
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
  const [askContinue, setAskContinue] = useState<RunDetail | null>(null);
  const [preview, setPreview] = useState(false);
  const [planned, setPlanned] = useState<PlannedRun | null>(null);
  const [confirmUnlock, setConfirmUnlock] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [registry, setRegistry] = useState<RegistryLogin | null>(null);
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

  function start(version: string, kind: RunKind, onlyStep?: string, skipImageCheck = false) {
    return startWith((runId) => pipelineService.startPipeline(cluster.id, version, kind, onlyStep, skipImageCheck, runId));
  }

  function continueRun(run: PipelineRun) {
    return startWith((runId) => pipelineService.continuePipeline(run, runId));
  }

  async function startWith(begin: (runId: string) => Promise<PipelineRun>) {
    setError(null);
    const runId = crypto.randomUUID();
    try {
      // Listening starts before the run does, so its first line is not missed.
      setDetail(null);
      await subscribe(runId);
      await begin(runId);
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

  function searchRuns(text: string) {
    setRunSearch(text);
    runSearchNow.current = text;
    loadRuns(1);
  }

  async function saveRegistry(login: RegistryLogin) {
    await pipelineService.setRegistryCredentials(cluster.id, login.user, login.token);
    setRegistry(null);
    if (selected) setSelected({ ...selected });
  }

  function cancelPlanned() {
    pipelineService.cancelPlannedRun(cluster.id).then(loadPlanned).catch((e) => setError(String(e)));
  }

  function stop(runId: string) {
    pipelineService.stopPipeline(runId).catch((e) => setError(String(e)));
  }

  function releaseLock() {
    pipelineService.forceReleaseDeployLock(cluster.id).then(loadLock).catch((e) => setError(String(e)));
  }

  return {
    versions,
    versionsError,
    versionPages,
    selected,
    setSelected,
    checks,
    checksError,
    lock,
    runs,
    runTotal,
    runPage,
    runSearch,
    detail,
    setDetail,
    running,
    liveLines,
    openStep,
    setOpenStep,
    logBox,
    ask,
    setAsk,
    askContinue,
    setAskContinue,
    preview,
    setPreview,
    planned,
    confirmUnlock,
    setConfirmUnlock,
    error,
    registry,
    setRegistry,
    loadVersions,
    loadRuns,
    loadPlanned,
    follow,
    start,
    continueRun,
    searchRuns,
    saveRegistry,
    cancelPlanned,
    stop,
    releaseLock,
  };
}
