import { useEffect, useRef, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { useService } from "@/di";
import { PreviewsService } from "@/services/previews.service";
import { Button } from "@/components";
import { CopyButton } from "@/components/CopyButton";
import { StepsLog } from "@/components/StepsLog";
import { Tag } from "@/components/Tag";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { WorkloadsPanel } from "@/components/infra/WorkloadsPanel";
import { formatBytes, formatTime } from "@/lib/format";
import { branchNews, endsIn, isMoving, newsWords, PREVIEW_STATES, took } from "@/lib/previews";
import { shownStep } from "@/lib/shownStep";
import { useAction } from "@/lib/useAction";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { Loading } from "@/pages/cluster/config/useLoad";
import { Fact } from "@/pages/cluster/previews/Fact";
import { useOpenPreview } from "@/pages/cluster/previews/useOpenPreview";
import { SubPage } from "@/pages/cluster/SubPage";
import type { Preview, PreviewDetail, PreviewNews, PreviewPrograms } from "@/types";

const SOON = 2_000;
const LATER = 15_000;
const LONGER = 3;

function ShareSection({ copy }: { copy: Preview }) {
  const previewsService = useService(PreviewsService);
  const { cluster } = useCluster();
  const { busy, error, run } = useAction();
  const [sure, setSure] = useState(false);
  const [done, setDone] = useState<string | null>(null);

  const copyLink = () =>
    run(async () => {
      await navigator.clipboard.writeText(await previewsService.link(cluster.id, copy.namespace));
      setDone("The link is copied.");
    });
  const newPassword = () =>
    run(async () => {
      if (!sure) return setSure(true);
      setSure(false);
      await previewsService.newPassword(cluster.id, copy.namespace);
      setDone("New password made. Copy the link again: the old one does not open the copy any more.");
    });

  return (
    <section>
      <SectionTitle>Share it</SectionTitle>
      <p className="mb-3 max-w-2xl text-sm text-muted">
        The link holds the password. Whoever has it can open this copy, until it ends or you make a new password.
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" variant="secondary" disabled={busy} onClick={copyLink}>
          Copy the link
        </Button>
        {!cluster.read_only && (
          <Button size="sm" variant={sure ? "danger" : "secondary"} disabled={busy} onClick={newPassword}>
            {sure ? "Press again: old links stop" : "New password"}
          </Button>
        )}
        {done && !error && <span className="text-sm text-muted">{done}</span>}
      </div>
      {error && (
        <div className="mt-3">
          <Notice kind="error">{error}</Notice>
        </div>
      )}
    </section>
  );
}

function AddressFact({ copy }: { copy: Preview }) {
  const previewsService = useService(PreviewsService);
  const { cluster } = useCluster();
  const [answer, setAnswer] = useState<{ ok: boolean; text: string } | null>(null);
  const [asked, setAsked] = useState(0);
  useEffect(() => {
    let cancelled = false;
    setAnswer(null);
    previewsService
      .checkAddress(cluster.id, copy.namespace)
      .then((text) => !cancelled && setAnswer({ ok: true, text }))
      .catch((e) => !cancelled && setAnswer({ ok: false, text: String(e) }));
    return () => {
      cancelled = true;
    };
  }, [cluster.id, copy.namespace, copy.version, asked]);
  return (
    <Fact
      title="Address"
      tag={!answer ? <Tag tone="busy">Asking</Tag> : answer.ok ? <Tag tone="fine">Answers</Tag> : <Tag tone="warn">Not yet</Tag>}
      right={
        <Button size="sm" variant="secondary" disabled={!answer} onClick={() => setAsked((n) => n + 1)}>
          Ask again
        </Button>
      }
    >
      {copy.host}. {answer?.text}
    </Fact>
  );
}

function Programs({ copy }: { copy: Preview }) {
  const previewsService = useService(PreviewsService);
  const { cluster, live } = useCluster();
  const [programs, setPrograms] = useState<PreviewPrograms | null>(null);
  const [error, setError] = useState<string | null>(null);
  // The cluster's own view changes with every pod, so it says when to look again.
  useEffect(() => {
    let cancelled = false;
    previewsService
      .programs(cluster.id, copy.namespace)
      .then((found) => {
        if (cancelled) return;
        setPrograms(found);
        setError(null);
      })
      .catch((e) => !cancelled && setError(String(e)));
    return () => {
      cancelled = true;
    };
  }, [cluster.id, copy.namespace, live.snapshot?.at]);
  return (
    <section>
      <SectionTitle>Programs</SectionTitle>
      {!programs ? (
        <Loading error={error} />
      ) : programs.snapshot.workloads.length === 0 ? (
        <p className="text-sm text-muted">None yet.</p>
      ) : (
        <WorkloadsPanel
          scope={{ kind: "cluster", id: cluster.id }}
          snapshot={programs.snapshot}
          metrics={programs.metrics}
          readOnly={cluster.read_only}
        />
      )}
    </section>
  );
}

export function PreviewDetailPage() {
  const previewsService = useService(PreviewsService);
  const navigate = useNavigate();
  const { cluster } = useCluster();
  const namespace = useParams<{ namespace: string }>().namespace!;
  const [detail, setDetail] = useState<PreviewDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [news, setNews] = useState<PreviewNews | null>(null);
  const [openStep, setOpenStep] = useState<string | null>(null);
  const [logs, setLogs] = useState<Record<string, string>>({});
  const [asked, setAsked] = useState(0);
  const [wantsToken, setWantsToken] = useState(false);
  const logBox = useRef<HTMLPreElement>(null);
  const open = useOpenPreview();
  const { busy, error: actionError, run } = useAction();
  const copy = detail?.copy;
  const steps = detail?.steps ?? [];
  const shown = shownStep(steps, openStep);

  useEffect(() => {
    let timer: number | undefined;
    let cancelled = false;
    const load = () =>
      previewsService
        .details(cluster.id, namespace)
        .then((found) => {
          if (cancelled) return;
          setDetail(found);
          setError(null);
          timer = window.setTimeout(load, isMoving(found.copy.state) ? SOON : LATER);
        })
        .catch((e) => {
          if (cancelled) return;
          setError(String(e));
          timer = window.setTimeout(load, LATER);
        });
    void load();
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [cluster.id, namespace, asked]);

  useEffect(() => {
    if (!shown || shown.status === "pending" || shown.status === "skipped") return;
    const id = shown.step_id;
    let cancelled = false;
    previewsService
      .log(cluster.id, namespace, id)
      .then((text) => !cancelled && setLogs((all) => ({ ...all, [id]: text })))
      .catch((e) => !cancelled && setLogs((all) => ({ ...all, [id]: String(e) })));
    return () => {
      cancelled = true;
    };
  }, [detail, shown?.step_id]);

  useEffect(() => {
    if (logBox.current) logBox.current.scrollTop = logBox.current.scrollHeight;
  }, [logs, shown?.step_id]);

  useEffect(() => {
    if (!cluster.repo_path) return;
    // Without an answer the page only says nothing about newer versions.
    previewsService.news(cluster.id).then(setNews).catch(() => setNews(null));
  }, [cluster.id, copy?.version]);

  if (!copy) {
    return (
      <SubPage title={namespace} back="previews">
        <Loading error={error} />
      </SubPage>
    );
  }

  const found = branchNews(copy, news);
  const canWrite = !cluster.read_only && copy.state !== "removing";
  const again = () => setAsked((n) => n + 1);
  const update = (giveToken: boolean) =>
    run(async () => {
      const started = await previewsService.update(cluster.id, namespace, giveToken);
      setWantsToken(!started);
      if (!started) return;
      setLogs({});
      setOpenStep(null);
      again();
    });
  const failed = copy.state === "failed";
  return (
    <SubPage
      title={
        <span className="flex flex-wrap items-center gap-3">
          <span className="break-all">{copy.name}</span>
          <Tag tone={PREVIEW_STATES[copy.state].tone}>{PREVIEW_STATES[copy.state].text}</Tag>
        </span>
      }
      about={copy.host}
      back="previews"
    >
      {[error, actionError, open.error].filter(Boolean).map((text) => (
        <Notice key={text} kind="error">
          {text}
        </Notice>
      ))}
      {copy.problem && <Notice kind={failed ? "error" : "warning"}>{copy.problem}</Notice>}
      {found === "gone" && <Notice kind="warning">The branch is gone, so this copy cannot get a newer version or be made again.</Notice>}
      {typeof found === "object" && <Notice>{`${newsWords(found)}. Update brings the newest version into this copy.`}</Notice>}
      <div className="flex flex-wrap items-center gap-2">
        {copy.state === "ready" && (
          <Button size="sm" loading={open.busy} onClick={() => open.run(namespace)}>
            Open
          </Button>
        )}
        {canWrite && (
          <>
            <Button size="sm" variant={failed ? "primary" : "secondary"} loading={busy} disabled={found === "gone"} onClick={() => update(false)}>
              {failed ? "Try again" : isMoving(copy.state) ? "Start again" : "Update"}
            </Button>
            {copy.until && (
              <Button
                size="sm"
                variant="secondary"
                disabled={busy}
                onClick={() =>
                  run(async () => {
                    await previewsService.keep(cluster.id, namespace, LONGER);
                    again();
                  })
                }
              >
                Keep {LONGER} days longer
              </Button>
            )}
            <Button size="sm" variant="danger" onClick={() => navigate(`/clusters/${cluster.id}/previews/copy/${namespace}/remove`)}>
              Remove
            </Button>
          </>
        )}
      </div>
      {wantsToken && (
        <Notice kind="warning">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span className="max-w-2xl">
              The branch now asks for the registry token saved in this app (image_secret). Everyone who may push to it could then read the token.
              Nothing was changed yet.
            </span>
            <Button size="sm" variant="danger" disabled={busy} onClick={() => update(true)}>
              Update and give it the token
            </Button>
          </div>
        </Notice>
      )}
      <section>
        <SectionTitle right={shown && logs[shown.step_id] ? <CopyButton text={logs[shown.step_id]}>Copy the log</CopyButton> : undefined}>
          Steps
        </SectionTitle>
        {steps.length === 0 ? (
          <p className="text-sm text-muted">{failed ? "They did not start." : copy.state === "ready" ? "They succeeded. Their logs went with the server they ran on." : "They start in a moment."}</p>
        ) : (
          <StepsLog
            steps={steps}
            openStep={openStep}
            log={(id) => logs[id] ?? ""}
            logBox={logBox}
            onOpenStep={setOpenStep}
          >
            {(step) => <p className="mt-2 text-xs text-muted">{took(step.started_at, step.finished_at)}</p>}
          </StepsLog>
        )}
        {failed && (
          <p className="mt-3 max-w-3xl text-sm text-muted">
            If the log says "forbidden", the step wanted something outside this copy, for example a fixed namespace. The cluster refused it and
            nothing happened there. Take it out of the file in the branch {copy.branch}, push it, then press Try again. The steps get the right
            namespace in PREVIEW_NAMESPACE. What was made before stays, so you can look at it.
          </p>
        )}
      </section>
      {copy.state === "ready" && <ShareSection copy={copy} />}
      <section>
        <SectionTitle>About it</SectionTitle>
        <ul>
          {copy.state === "ready" && <AddressFact copy={copy} />}
          <Fact title="Branch">
            {copy.branch}, version {copy.version.slice(0, 10)}
          </Fact>
          <Fact title="Ends">
            {endsIn(copy.until)}
            {copy.until && `, ${formatTime(copy.until)}`}
          </Fact>
          <Fact title="Made">
            {formatTime(copy.created)}
            {copy.by && ` by ${copy.by}`}
          </Fact>
          <Fact title="Memory">May use {formatBytes(copy.memory)}</Fact>
        </ul>
      </section>
      {copy.state !== "removing" && <Programs copy={copy} />}
    </SubPage>
  );
}
