import { useEffect, useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { useService } from "@/di";
import { ProjectService } from "@/services/project.service";
import { VpnService } from "@/services/vpn.service";
import { Button, Card, PageHeader } from "@/components";
import { Form } from "@/components/Form";
import { Loading } from "@/components/Loading";
import { Select } from "@/components/Select";
import { Steps } from "@/components/Steps";
import { TextField } from "@/components/TextField";
import { Notice } from "@/components/infra/bits";
import { useAction } from "@/lib/useAction";
import { DOMAIN_STEPS, LookResult, RuleStep } from "@/pages/vpn/domain/DomainSteps";
import type { Project, VpnDomainLook, VpnGateway } from "@/types";

/** Looks at what leads to a domain, shows what to change, and puts it on the list. */
export function DomainAddPage() {
  const vpnService = useService(VpnService);
  const projectService = useService(ProjectService);
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const gatewayId = params.get("gateway") ?? "";
  const [gateway, setGateway] = useState<VpnGateway | null>(null);
  const [projects, setProjects] = useState<Project[]>([]);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [domain, setDomain] = useState("");
  const [project, setProject] = useState(params.get("project") ?? "");
  const [look, setLook] = useState<VpnDomainLook | null>(null);
  const [showRule, setShowRule] = useState(false);
  const { busy, error, run } = useAction();

  useEffect(() => {
    vpnService
      .listGateways()
      .then(async (gateways) => {
        const found = gateways.find(({ id }) => id === gatewayId);
        if (!found) throw "This gateway is no longer in the app.";
        setProjects(await projectService.listServerProjects(found.server_id));
        setGateway(found);
      })
      .catch((e) => setLoadError(String(e)));
  }, [gatewayId]);

  if (loadError) return <Notice kind="error">{loadError}</Notice>;
  if (!gateway) return <Loading />;

  const name = domain.trim().replace(/\.$/, "").toLowerCase();
  const change = (set: (value: string) => void) => (value: string) => {
    set(value);
    // What was found belongs to the earlier choice.
    setLook(null);
  };
  const lookNow = () => run(async () => setLook(await vpnService.lookAtDomain(gateway.id, name, project || null)));
  const add = () => run(async () => navigate(`/vpn/domains/${(await vpnService.addDomain(gateway.id, name, project || null, null)).id}`, { replace: true }));
  const leave = () => navigate(`/servers/${gateway.server_id}?tab=vpn&vpn=domains`);

  if (look && showRule) {
    return <RuleStep gateway={gateway} domain={name} inCluster={null} proxy={look.proxy} busy={busy} error={error} onAdd={add} onBack={() => setShowRule(false)} />;
  }
  return (
    <div>
      <PageHeader title="Make a domain private" note={`Only devices on the VPN of ${gateway.name} will open it. First the app looks at what leads to it. This changes nothing.`} />
      <Steps names={DOMAIN_STEPS} current={0} />
      <div className="flex flex-col gap-6">
        <Card className="p-6">
          <Form className="flex flex-col gap-5" onSubmit={lookNow} error={error}>
            <TextField label="Domain" value={domain} onChange={change(setDomain)} placeholder="staging.example.com" required />
            <Select
              label="Project"
              value={project}
              onChange={change(setProject)}
              options={[{ value: "", label: `Not a project of ${gateway.name} in this app` }, ...projects.map(({ id, name }) => ({ value: id, label: name }))]}
              hint="With a project, the app knows which open ports lead past the rule"
            />
            <div className="flex flex-wrap gap-3">
              <Button type="submit" loading={busy} disabled={!name}>
                {look ? "Look again" : "Look"}
              </Button>
              <Button variant="secondary" onClick={leave}>
                Cancel
              </Button>
            </div>
          </Form>
        </Card>
        {look && <LookResult key={name} domain={name} look={look} onContinue={() => setShowRule(true)} />}
      </div>
    </div>
  );
}
