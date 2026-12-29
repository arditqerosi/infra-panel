import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ClusterObjectsService } from "@/services/cluster-objects.service";
import { Button, Card, Pagination, Tabs } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { td, th } from "@/components/infra/bits";
import { formatAge, formatTime } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import { useUrlView } from "@/lib/useUrlView";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { ConfigMaps } from "@/pages/cluster/config/ConfigMaps";
import { Quotas } from "@/pages/cluster/config/Quotas";
import { Services } from "@/pages/cluster/config/Services";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import type { CertificateInfo, IngressInfo, PolicyRule, SecretInfo } from "@/types";

type View = "secrets" | "configmaps" | "network" | "ingress" | "services" | "quotas";
const VIEWS: [View, string][] = [
  ["network", "Network policies"],
  ["services", "Services"],
  ["secrets", "Secrets"],
  ["configmaps", "ConfigMaps"],
  ["ingress", "Ingress & certificates"],
  ["quotas", "Quotas"],
];

function Secrets({ clusterId }: { clusterId: string }) {
  const clusterObjectsService = useService(ClusterObjectsService);
  const { data, error } = useLoad<SecretInfo[]>(() => clusterObjectsService.listSecrets(clusterId), [clusterId]);
  const pages = usePaged(data ?? []);
  if (!data) return <Loading error={error} />;
  return (
    <>
      <p className="mb-3 text-sm text-muted">
        Key names and sizes only. The panel never reads a secret's value into the window: a key that is missing or
        empty is what a failed deploy usually comes down to.
      </p>
      <SearchInput className="w-64 mb-3" placeholder="Search secrets" value={pages.search} onChange={pages.setSearch} />
      <table className="w-full">
        <thead>
          <tr>
            <th className={th}>Secret</th>
            <th className={th}>Keys</th>
            <th className={th}>Age</th>
          </tr>
        </thead>
        <tbody>
          {pages.shown.map((secret) => (
            <tr key={`${secret.namespace}/${secret.name}`} className="border-t border-line">
              <td className={td}>
                <span className="font-medium">{secret.name}</span>
                <span className="block text-xs text-muted">
                  {secret.namespace} · {secret.kind}
                </span>
              </td>
              <td className={`${td} font-mono text-xs`}>
                {secret.keys.map((key) => (
                  <span key={key.name} className={`inline-block mr-3 ${key.bytes === 0 ? "text-badink" : ""}`}>
                    {key.name} <span className="text-muted">({key.bytes === 0 ? "empty" : `${key.bytes} B`})</span>
                  </span>
                ))}
              </td>
              <td className={td}>{formatAge(secret.created_at)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <Pagination {...pages.pager} />
    </>
  );
}

function Network({ clusterId }: { clusterId: string }) {
  const clusterObjectsService = useService(ClusterObjectsService);
  const { data, error } = useLoad<PolicyRule[]>(() => clusterObjectsService.listNetworkPolicies(clusterId), [clusterId]);
  const [direction, setDirection] = useState<"ingress" | "egress">("ingress");
  const rules = (data ?? []).filter((rule) => !rule.deny_all && rule.direction === direction);
  const pages = usePaged(rules);
  if (!data) return <Loading error={error} />;
  const denied = data.filter((rule) => rule.deny_all);
  return (
    <>
      <div className="flex flex-wrap items-center gap-2 mb-3">
        <Button size="sm" variant="secondary" active={direction === "ingress"} onClick={() => setDirection("ingress")}>
          Who may call it
        </Button>
        <Button size="sm" variant="secondary" active={direction === "egress"} onClick={() => setDirection("egress")}>
          What it may call
        </Button>
        {denied.length > 0 && (
          <span className="ml-auto text-xs text-muted">
            Default-deny: {[...new Set(denied.map((rule) => `${rule.namespace} (${rule.direction})`))].join(", ")}
          </span>
        )}
      </div>
      <SearchInput className="w-64 mb-3" placeholder="Search rules" value={pages.search} onChange={pages.setSearch} />
      <table className="w-full">
        <thead>
          <tr>
            <th className={th}>Pods</th>
            <th className={th}>{direction === "ingress" ? "Allowed from" : "Allowed to"}</th>
            <th className={th}>Ports</th>
            <th className={th}>Policy</th>
          </tr>
        </thead>
        <tbody>
          {pages.shown.map((rule, index) => (
            <tr key={index} className="border-t border-line">
              <td className={`${td} font-medium`}>
                {rule.target}
                <span className="block text-xs font-normal text-muted">{rule.namespace}</span>
              </td>
              <td className={`${td} font-mono text-xs`}>{rule.peers.join(", ") || "anyone"}</td>
              <td className={`${td} font-mono text-xs`}>{rule.ports.join(", ") || "any"}</td>
              <td className={`${td} text-xs`}>{rule.policy}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <Pagination {...pages.pager} />
    </>
  );
}

function privateParams(clusterId: string, { namespace, name, hosts }: IngressInfo) {
  const params = new URLSearchParams({ cluster: clusterId, namespace, ingress: name });
  hosts.forEach((host) => params.append("host", host));
  return params;
}

function Ingress({ clusterId }: { clusterId: string }) {
  const navigate = useNavigate();
  const clusterObjectsService = useService(ClusterObjectsService);
  const ingresses = useLoad<IngressInfo[]>(() => clusterObjectsService.listIngresses(clusterId), [clusterId]);
  const certificates = useLoad<CertificateInfo[]>(() => clusterObjectsService.listCertificates(clusterId), [clusterId]);
  const ingressPages = usePaged(ingresses.data ?? []);
  const certificatePages = usePaged(certificates.data ?? []);
  if (!ingresses.data || !certificates.data) return <Loading error={ingresses.error ?? certificates.error} />;
  return (
    <>
      <SearchInput className="w-64 mb-3" placeholder="Search ingresses" value={ingressPages.search} onChange={ingressPages.setSearch} />
      <table className="w-full">
        <thead>
          <tr>
            <th className={th}>Ingress</th>
            <th className={th}>Hosts</th>
            <th className={th}>Routes</th>
            <th className={th}>Address</th>
            <th className={th} />
          </tr>
        </thead>
        <tbody>
          {ingressPages.shown.map((ingress) => (
            <tr key={`${ingress.namespace}/${ingress.name}`} className="border-t border-line">
              <td className={`${td} font-medium`}>
                {ingress.name}
                <span className="block text-xs font-normal text-muted">
                  {ingress.namespace}
                  {ingress.class ? ` · ${ingress.class}` : ""}
                </span>
              </td>
              <td className={`${td} font-mono text-xs`}>{ingress.hosts.join(", ") || "any"}</td>
              <td className={`${td} font-mono text-xs`}>
                {ingress.routes.map((route) => (
                  <span key={route} className="block">
                    {route}
                  </span>
                ))}
              </td>
              <td className={`${td} font-mono text-xs`}>{ingress.addresses.join(", ") || "–"}</td>
              <td className={`${td} text-right`}>
                <Button size="sm" variant="secondary" onClick={() => navigate(`/vpn/domains/add-ingress?${privateParams(clusterId, ingress)}`)}>
                  Only through the VPN
                </Button>
              </td>
            </tr>
          ))}
          {ingresses.data.length === 0 && (
            <tr>
              <td className={td} colSpan={5}>
                No Ingress in the shown namespaces.
              </td>
            </tr>
          )}
        </tbody>
      </table>
      <Pagination {...ingressPages.pager} />
      <div className="mb-6" />
      <SearchInput className="w-64 mb-3" placeholder="Search certificates" value={certificatePages.search} onChange={certificatePages.setSearch} />
      <table className="w-full">
        <thead>
          <tr>
            <th className={th}>Certificate</th>
            <th className={th}>Names</th>
            <th className={th}>Issuer</th>
            <th className={th}>Ready</th>
            <th className={th}>Expires</th>
          </tr>
        </thead>
        <tbody>
          {certificatePages.shown.map((certificate) => (
            <tr key={`${certificate.namespace}/${certificate.name}`} className="border-t border-line">
              <td className={`${td} font-medium`}>{certificate.name}</td>
              <td className={`${td} font-mono text-xs`}>{certificate.dns_names.join(", ")}</td>
              <td className={td}>{certificate.issuer}</td>
              <td className={td}>{certificate.ready ? "yes" : <span className="text-badink">no</span>}</td>
              <td className={td}>{formatTime(certificate.not_after)}</td>
            </tr>
          ))}
          {certificates.data.length === 0 && (
            <tr>
              <td className={td} colSpan={5}>
                No cert-manager certificates (or cert-manager is not installed).
              </td>
            </tr>
          )}
        </tbody>
      </table>
      <Pagination {...certificatePages.pager} />
    </>
  );
}

export function ConfigTab() {
  const { cluster } = useCluster();
  const [view, setView] = useUrlView("view", VIEWS);
  return (
    <div>
      <div className="mb-6">
        <Tabs tabs={VIEWS} value={view} onChange={setView} />
      </div>
      <Card flat className="-m-1 overflow-x-auto p-1">
        {view === "secrets" && <Secrets clusterId={cluster.id} />}
        {view === "configmaps" && <ConfigMaps clusterId={cluster.id} readOnly={cluster.read_only} />}
        {view === "network" && <Network clusterId={cluster.id} />}
        {view === "ingress" && <Ingress clusterId={cluster.id} />}
        {view === "services" && <Services clusterId={cluster.id} />}
        {view === "quotas" && <Quotas clusterId={cluster.id} />}
      </Card>
    </div>
  );
}
