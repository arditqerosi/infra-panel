import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { PreviewsService } from "@/services/previews.service";
import { Button } from "@/components";
import { CopyButton } from "@/components/CopyButton";
import { Form } from "@/components/Form";
import { Select } from "@/components/Select";
import { Tag } from "@/components/Tag";
import { TextField } from "@/components/TextField";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { formatBytes } from "@/lib/format";
import { useAction } from "@/lib/useAction";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import { Fact } from "@/pages/cluster/previews/Fact";
import { SubPage } from "@/pages/cluster/SubPage";
import type { PreviewCertificate, PreviewSetup, PreviewState, VpnDnsPlan } from "@/types";

const CERTIFICATES: { value: PreviewCertificate; label: string; about: string }[] = [
  {
    value: "each",
    label: "One for each copy, from Let's Encrypt",
    about:
      "Free, and needs no DNS token. Visitors from the internet must reach the cluster on port 80. Let's Encrypt makes at most 50 new ones a week for a domain, and the names of copies become public in its lists.",
  },
  {
    value: "wildcard",
    label: "One for all, with a Cloudflare token",
    about:
      "Free. Works also when the internet does not reach the cluster. The token can change all DNS records of its domain, so best use a second domain only for copies.",
  },
  {
    value: "secret",
    label: "One for all, that I have already",
    about: "A Secret with the certificate. The app does not renew it.",
  },
  { value: "none", label: "None", about: "Only for a try: browsers warn before they open a copy." },
];

const words = (state: PreviewState) => <Tag tone={state.ok ? "fine" : "warn"}>{state.ok ? "Works" : "Not ready"}</Tag>;

/** The DNS record `*.domain`: where it leads, and adding it. */
function DnsRecord({ domain, addresses }: { domain: string; addresses: string[] }) {
  const previewsService = useService(PreviewsService);
  const { cluster } = useCluster();
  const [target, setTarget] = useState(addresses[0] ?? "");
  const [found, setFound] = useState<string[] | null>(null);
  const [plans, setPlans] = useState<VpnDnsPlan[] | null>(null);
  const { busy, error, run } = useAction();
  const line = `*.${domain}  A  ${target}`;

  const check = () => run(async () => setFound(await previewsService.resolve(domain)));
  const look = () => run(async () => setPlans(await previewsService.planDns(domain, target)));
  const add = (plan: VpnDnsPlan) =>
    run(async () => {
      await previewsService.addDns(cluster.id, domain, target, plan.provider_id, plan.zone, plan.now);
      setPlans(null);
      setFound(null);
    });

  const leads = found?.includes(target);
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-start gap-4">
        <TextField
          className="w-64"
          label="Visitors reach this cluster at"
          value={target}
          onChange={(value) => {
            setTarget(value);
            setPlans(null);
          }}
          hint="The public address of the server, or of what stands in front of it"
        />
      </div>
      <ul>
        <Fact
          title="DNS record"
          tag={
            found && (
              <Tag tone={leads ? "fine" : "warn"}>{leads ? "Works" : found.length === 0 ? "Missing" : "Leads elsewhere"}</Tag>
            )
          }
          right={
            <>
              <Button size="sm" variant="secondary" disabled={busy || !domain} onClick={check}>
                Check
              </Button>
              <CopyButton text={line}>Copy the line</CopyButton>
              {!cluster.read_only && (
                <Button size="sm" variant="secondary" disabled={busy || !domain || !target} onClick={look}>
                  Add it for me
                </Button>
              )}
            </>
          }
        >
          <span className="font-mono text-xs">{line}</span>
          {found && found.length > 0 && !leads && <span className="block">Names under it lead to {found.join(", ")} now.</span>}
        </Fact>
      </ul>
      {plans?.length === 0 && <Notice>No DNS account in this app has this domain. Add the line where your domain is managed.</Notice>}
      {plans?.map((plan) => (
        <Notice key={plan.provider_id} kind={plan.now.length > 0 ? "warning" : "info"}>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span>
              {plan.now.length > 0
                ? `${plan.provider_name} has this record already: ${plan.now.map((r) => `${r.record_type} ${r.data}`).join(", ")}. It would be replaced.`
                : `The record is added to ${plan.zone} at ${plan.provider_name}.`}
            </span>
            <Button size="sm" variant={plan.now.length > 0 ? "danger" : "primary"} disabled={busy} onClick={() => add(plan)}>
              {plan.now.length > 0 ? "Replace it" : "Add it"}
            </Button>
          </div>
        </Notice>
      ))}
      {error && <Notice kind="error">{error}</Notice>}
    </div>
  );
}

function TakeBack() {
  const previewsService = useService(PreviewsService);
  const navigate = useNavigate();
  const { cluster } = useCluster();
  const { busy, error, run } = useAction();
  const [sure, setSure] = useState(false);
  const remove = () =>
    run(async () => {
      if (!sure) return setSure(true);
      setSure(false);
      await previewsService.removeSetup(cluster.id);
      navigate(`/clusters/${cluster.id}/previews`);
    });
  return (
    <section className="flex flex-col items-start gap-3">
      <SectionTitle>Remove the setup</SectionTitle>
      <p className="max-w-2xl text-sm text-muted">
        Deletes the login page, the settings, and the certificate and token that this app made. Only possible when no copy is left. The DNS
        record stays: remove it where your domain is managed.
      </p>
      <Button size="sm" variant="danger" loading={busy} onClick={remove}>
        {sure ? "Press again to remove the setup" : "Remove the setup"}
      </Button>
      {error && <Notice kind="error">{error}</Notice>}
    </section>
  );
}

function SetupForm({ setup }: { setup: PreviewSetup }) {
  const previewsService = useService(PreviewsService);
  const navigate = useNavigate();
  const { cluster } = useCluster();
  const { settings, traefik } = setup;
  const [domain, setDomain] = useState(settings?.domain ?? "");
  const [memory, setMemory] = useState(String(settings?.memory ?? 4));
  const [copies, setCopies] = useState(String(settings?.copies ?? 5));
  const [days, setDays] = useState(String(settings?.days ?? 7));
  const [certificate, setCertificate] = useState<PreviewCertificate>(settings?.certificate ?? "each");
  const [secret, setSecret] = useState(settings?.secret ?? "");
  const [token, setToken] = useState("");
  const { busy, error, run } = useAction();
  const wanted = domain.trim().toLowerCase();
  const needsManager = certificate === "each" || certificate === "wildcard";
  const tooMuch = setup.free !== null && Number(memory) * 1024 ** 3 > setup.free;

  const save = () =>
    run(async () => {
      await previewsService.setUp(
        cluster.id,
        {
          domain: wanted,
          memory: Number(memory),
          copies: Number(copies),
          days: Number(days),
          certificate,
          secret: certificate === "secret" ? secret.trim() : null,
        },
        certificate === "wildcard" ? token : "",
      );
      navigate(`/clusters/${cluster.id}/previews`);
    });

  if (!traefik) {
    return (
      <Notice kind="warning">
        Preview environments need Traefik, the program that leads web addresses to services. It was not found in this cluster. k3s brings it.
      </Notice>
    );
  }
  return (
    <Form className="flex flex-col gap-10" onSubmit={save} error={error}>
      {setup.errors.length > 0 && <Notice kind="warning">{setup.errors.join("\n")}</Notice>}
      {traefik.external_names && (
        <Notice kind="error">
          Traefik allows Services that point to another name (allowExternalNameServices). A copy could use one to show a program of production.
          Switch it off first.
        </Notice>
      )}
      <section className="flex flex-col gap-4">
        <SectionTitle>Address</SectionTitle>
        <TextField
          className="max-w-md"
          label="Copies get addresses under"
          placeholder="preview.example.com"
          value={domain}
          onChange={setDomain}
          hint={`A copy is then at login-fix.${wanted || "preview.example.com"}. With a second domain only for copies, they cannot set cookies for your real one.`}
        />
        {wanted && <DnsRecord domain={wanted} addresses={setup.addresses} />}
      </section>
      <section className="flex flex-col gap-4">
        <SectionTitle>Certificate</SectionTitle>
        <Select
          className="max-w-md"
          label="Where it comes from"
          value={certificate}
          onChange={(value) => setCertificate(value as PreviewCertificate)}
          options={CERTIFICATES}
          hint={CERTIFICATES.find((one) => one.value === certificate)?.about}
        />
        {needsManager && (
          <ul>
            <Fact
              title="cert-manager"
              tag={setup.cert_manager ? <Tag tone="fine">Installed</Tag> : <Tag tone="warn">Missing</Tag>}
              right={
                !setup.cert_manager && (
                  <Button size="sm" variant="secondary" onClick={() => navigate(`/clusters/${cluster.part_of ?? cluster.id}/packages/install`)}>
                    Install it
                  </Button>
                )
              }
            >
              Gets and renews certificates
            </Fact>
          </ul>
        )}
        {certificate === "wildcard" && (
          <TextField
            className="max-w-md"
            type="password"
            label="Cloudflare token"
            note={settings?.certificate === "wildcard" ? "empty keeps the saved one" : undefined}
            value={token}
            onChange={setToken}
            hint="With the right Zone, DNS, Edit. Kept as a Secret in the cluster, for renewing. This app does not keep it."
          />
        )}
        {certificate === "secret" && (
          <TextField
            className="max-w-md"
            label="Name of the Secret"
            value={secret}
            onChange={setSecret}
            hint={`In the namespace ${setup.store ?? "previews"}, with the certificate for *.${wanted || "preview.example.com"}`}
          />
        )}
      </section>
      <section className="flex flex-col gap-4">
        <SectionTitle>Room for copies</SectionTitle>
        <div className="flex flex-wrap items-start gap-4">
          <TextField
            className="w-56"
            type="number"
            min={1}
            label="Memory of all copies, GB"
            value={memory}
            onChange={setMemory}
            hint={setup.free === null ? undefined : `The servers have ${formatBytes(Math.max(0, setup.free))} that nothing reserved`}
          />
          <TextField className="w-40" type="number" min={1} label="Copies at once" value={copies} onChange={setCopies} />
          <TextField className="w-40" type="number" min={1} label="Days until one ends" value={days} onChange={setDays} />
        </div>
        {tooMuch && <Notice kind="warning">That is more than the servers have free. Full copies could then take memory from production.</Notice>}
      </section>
      <section>
        <SectionTitle>What it adds to the cluster</SectionTitle>
        <ul>
          <Fact title="Namespace previews" tag={setup.gate ? undefined : <Tag tone="busy">New</Tag>}>
            Holds the login page, these settings and the passwords of copies
          </Fact>
          <Fact title="Login page" tag={setup.gate ? words(setup.gate) : <Tag tone="busy">New</Tag>}>
            {setup.gate?.text ?? "A small program that asks for the password of a copy, about 10 MB of memory"}
          </Fact>
          {setup.certificate && (
            <Fact title="Certificate now" tag={words(setup.certificate)}>
              {setup.certificate.text}
            </Fact>
          )}
          {(certificate === "wildcard" || certificate === "secret") && (
            <Fact title="Certificate list of Traefik" tag={<Tag tone="warn">Changes</Tag>}>
              Gets one more certificate. The certificates of your other addresses stay.
            </Fact>
          )}
        </ul>
      </section>
      {!cluster.read_only && (
        <div>
          <Button type="submit" loading={busy} disabled={!wanted || traefik.external_names}>
            {busy ? "Setting up…" : settings ? "Save" : "Set up"}
          </Button>
        </div>
      )}
    </Form>
  );
}

export function PreviewSetupPage() {
  const previewsService = useService(PreviewsService);
  const { cluster } = useCluster();
  const { data, error } = useLoad<PreviewSetup>(() => previewsService.setup(cluster.id), [cluster.id]);
  return (
    <SubPage title="Set up preview environments" about="Once for the whole cluster. Nothing changes for the projects in it." back="previews">
      {data ? <SetupForm setup={data} /> : <Loading error={error} />}
      {data?.settings && !cluster.read_only && <TakeBack />}
    </SubPage>
  );
}
