import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { PreviewsService } from "@/services/previews.service";
import { Button, Spinner } from "@/components";
import { Form } from "@/components/Form";
import { Select } from "@/components/Select";
import { Tag } from "@/components/Tag";
import { TextField } from "@/components/TextField";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { formatBytes, formatTime } from "@/lib/format";
import { useAction } from "@/lib/useAction";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import { Fact } from "@/pages/cluster/previews/Fact";
import { SubPage } from "@/pages/cluster/SubPage";
import type { PreviewBranch, PreviewPlan } from "@/types";

const TYPING = 500;
const DAYS = [1, 3, 7, 14, 30];

function Checks({ plan }: { plan: PreviewPlan }) {
  const together = plan.memory_others + plan.memory;
  const fits = together <= plan.memory_most && plan.copies < plan.copies_most;
  const missing = plan.images.some((image) => !image.present && !image.error);
  const unknown = plan.images.some((image) => image.error);
  return (
    <ul>
      <Fact title="Address">
        {plan.host}, leads {plan.services.join(", ")}
      </Fact>
      <Fact title="Version">
        {plan.branch.version.slice(0, 10)} by {plan.branch.author}, {formatTime(plan.branch.at)}: {plan.branch.subject}
      </Fact>
      <Fact
        title="Programs for this branch"
        tag={
          plan.images.length === 0 ? (
            <Tag tone="idle">Not checked</Tag>
          ) : missing ? (
            <Tag tone="bad">Missing</Tag>
          ) : unknown ? (
            <Tag tone="warn">Not known</Tag>
          ) : (
            <Tag tone="fine">Ready</Tag>
          )
        }
      >
        {plan.images.length === 0
          ? "The project's file names no images for copies."
          : plan.images.map((image) => `${image.image}:${image.tag}`).join(", ")}
      </Fact>
      <Fact title="Room" tag={fits ? <Tag tone="fine">Fits</Tag> : <Tag tone="bad">Full</Tag>}>
        May use {formatBytes(plan.memory)} and {plan.pods} pods. All copies together then have {formatBytes(together)} of{" "}
        {formatBytes(plan.memory_most)}.
        {plan.free !== null && ` The servers have ${formatBytes(Math.max(0, plan.free))} that nothing reserved.`}
      </Fact>
      <Fact
        title="Files of the project"
        tag={
          plan.files === null ? (
            <Tag tone="idle">Not checked</Tag>
          ) : plan.files.length > 0 ? (
            <Tag tone="warn">{plan.files.length} to change</Tag>
          ) : (
            <Tag tone="fine">Fine</Tag>
          )
        }
      >
        {plan.files === null && 'Name them under "files" in the project\'s file, and the app looks for what a copy would be refused.'}
        {plan.files && plan.files.length > 0 && (
          <>
            These would be refused in a copy:
            <ul className="mt-1 list-disc pl-5">
              {plan.files.map((file) => (
                <li key={file}>{file}</li>
              ))}
            </ul>
          </>
        )}
      </Fact>
    </ul>
  );
}

function CreateForm({ branches }: { branches: PreviewBranch[] }) {
  const previewsService = useService(PreviewsService);
  const navigate = useNavigate();
  const { cluster } = useCluster();
  const [branch, setBranch] = useState("");
  const [name, setName] = useState("");
  /** Empty = what the project or the setup says. */
  const [days, setDays] = useState("");
  const [plan, setPlan] = useState<PreviewPlan | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [looks, setLooks] = useState(0);
  const { busy, error, run } = useAction();

  useEffect(() => {
    setPlan(null);
    setPlanError(null);
    if (!branch) return;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      previewsService
        .plan(cluster.id, branch, name, days ? Number(days) : null)
        .then((found) => !cancelled && setPlan(found))
        .catch((e) => !cancelled && setPlanError(String(e)));
    }, TYPING);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [cluster.id, branch, name, days, looks]);

  function choose(wanted: string) {
    setBranch(wanted);
    setName(branches.find((one) => one.name === wanted)?.suggested ?? "");
  }

  const create = () =>
    run(async () => {
      if (!plan) return;
      const namespace = await previewsService.create(cluster.id, plan);
      navigate(`/clusters/${cluster.id}/previews/copy/${namespace}`, { replace: true });
    });

  return (
    <Form className="flex flex-col gap-8" onSubmit={create} error={error}>
      <div className="flex flex-wrap items-start gap-4">
        <Select
          className="w-72"
          label="Branch"
          value={branch}
          onChange={choose}
          options={branches.map((one) => ({ value: one.name, label: one.name }))}
        />
        <TextField className="w-64" label="Name" value={name} onChange={setName} hint="Small letters, digits and -" />
        <Select
          className="w-44"
          label="Ends after"
          value={days}
          onChange={setDays}
          options={[{ value: "", label: "The usual time" }, ...DAYS.map((n) => ({ value: String(n), label: n === 1 ? "1 day" : `${n} days` }))]}
        />
      </div>
      {!branch ? null : planError ? (
        <Notice kind="error">{planError}</Notice>
      ) : !plan ? (
        <Spinner />
      ) : (
        <>
          <section>
            <SectionTitle
              right={
                <Button size="sm" variant="secondary" onClick={() => setLooks((n) => n + 1)}>
                  Look again
                </Button>
              }
            >
              Before it starts
            </SectionTitle>
            <Checks plan={plan} />
          </section>
          <section className="flex max-w-3xl flex-col gap-3">
            <SectionTitle>What it gets</SectionTitle>
            <p className="text-sm text-ink">
              Its own namespace {plan.namespace}, its own invented secret, and whatever test data your project makes, for{" "}
              {plan.days === 1 ? "1 day" : `${plan.days} days`}. The app gives it no data and no passwords of production.
            </p>
            <p className="text-sm text-ink">
              Inside the cluster it cannot reach production or other copies, take their addresses, or push their programs off a server. The cluster refuses it. What is public on the internet stays reachable, as for everybody.
            </p>
            <Notice kind="warning">
              {`Everyone who may push to this branch can run programs in this copy and read everything in it.${
                plan.shows_registry_token ? " That includes the registry token saved in this app, which the project's file asks for." : ""
              }`}
            </Notice>
          </section>
          {plan.warnings.length > 0 && <Notice kind="warning">{plan.warnings.join("\n")}</Notice>}
          {plan.problems.length > 0 && <Notice kind="error">{plan.problems.join("\n")}</Notice>}
        </>
      )}
      <div>
        <Button type="submit" loading={busy} disabled={!plan || plan.problems.length > 0}>
          {busy ? "Creating…" : "Create"}
        </Button>
      </div>
    </Form>
  );
}

export function PreviewCreatePage() {
  const previewsService = useService(PreviewsService);
  const { cluster } = useCluster();
  const { data, error } = useLoad<PreviewBranch[]>(() => previewsService.branches(cluster.id), [cluster.id]);
  return (
    <SubPage
      title="New environment"
      about="A temporary copy of this project for one branch."
      back="previews"
      readOnly="This cluster is read-only here, so no copy can be made."
    >
      {data ? <CreateForm branches={data} /> : <Loading error={error} />}
    </SubPage>
  );
}
