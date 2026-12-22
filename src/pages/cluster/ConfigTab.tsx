import { useEffect, useState } from "react";
import { api } from "@/api";
import { Button, Card, Pagination, Spinner } from "@/components";
import { Modal } from "@/components/infra/Modal";
import { SearchInput } from "@/components/SearchInput";
import { Notice, td, th } from "@/components/infra/bits";
import { formatAge, formatBytes, formatTime } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import type { CertificateInfo, ConfigMapInfo, IngressInfo, PolicyRule, SecretInfo } from "@/types";

type View = "secrets" | "configmaps" | "network" | "ingress";
const VIEWS: [View, string][] = [
  ["network", "Network policies"],
  ["secrets", "Secrets"],
  ["configmaps", "ConfigMaps"],
  ["ingress", "Ingress & certificates"],
];

function useLoad<T>(load: () => Promise<T>, deps: unknown[]) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    setData(null);
    setError(null);
    load()
      .then((result) => !cancelled && setData(result))
      .catch((e) => !cancelled && setError(String(e)));
    return () => {
      cancelled = true;
    };
  }, deps);
  return { data, error };
}

function Loading({ error }: { error: string | null }) {
  return error ? <Notice kind="error">{error}</Notice> : <Spinner />;
}

function Secrets({ clusterId }: { clusterId: string }) {
  const { data, error } = useLoad<SecretInfo[]>(() => api.listSecrets(clusterId), [clusterId]);
  const pages = usePaged(data ?? []);
  if (!data) return <Loading error={error} />;
  return (
    <>
      <p className="mb-3 text-sm text-gray-600 dark:text-gray-300">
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
            <tr key={`${secret.namespace}/${secret.name}`} className="border-t border-white/10">
              <td className={td}>
                <span className="font-medium">{secret.name}</span>
                <span className="block text-xs text-gray-500 dark:text-gray-400">
                  {secret.namespace} · {secret.kind}
                </span>
              </td>
              <td className={`${td} font-mono text-xs`}>
                {secret.keys.map((key) => (
                  <span key={key.name} className={`inline-block mr-3 ${key.bytes === 0 ? "text-red-600 dark:text-red-300" : ""}`}>
                    {key.name} <span className="text-gray-500 dark:text-gray-400">({key.bytes === 0 ? "empty" : `${key.bytes} B`})</span>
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

function ConfigMaps({ clusterId }: { clusterId: string }) {
  const { data, error } = useLoad<ConfigMapInfo[]>(() => api.listConfigMaps(clusterId), [clusterId]);
  const [open, setOpen] = useState<{ title: string; value: string } | null>(null);
  const [openError, setOpenError] = useState<string | null>(null);
  const pages = usePaged(data ?? []);
  if (!data) return <Loading error={error} />;
  return (
    <>
      {openError && <Notice kind="error">{openError}</Notice>}
      <SearchInput className="w-64 mb-3" placeholder="Search config maps" value={pages.search} onChange={pages.setSearch} />
      <table className="w-full">
        <thead>
          <tr>
            <th className={th}>ConfigMap</th>
            <th className={th}>Keys (click to read)</th>
          </tr>
        </thead>
        <tbody>
          {pages.shown.map((map) => (
            <tr key={`${map.namespace}/${map.name}`} className="border-t border-white/10">
              <td className={td}>
                <span className="font-medium">{map.name}</span>
                <span className="block text-xs text-gray-500 dark:text-gray-400">{map.namespace}</span>
              </td>
              <td className={td}>
                {map.keys.map((key) => (
                  <Button
                    key={key.name}
                    size="sm"
                    variant="secondary"
                    className="mr-2 mb-1 font-mono"
                    onClick={() =>
                      api
                        .configMapValue(clusterId, map.namespace, map.name, key.name)
                        .then((value) => setOpen({ title: `${map.name} · ${key.name}`, value }))
                        .catch((e) => setOpenError(String(e)))
                    }
                  >
                    {key.name} ({formatBytes(key.bytes)})
                  </Button>
                ))}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <Pagination {...pages.pager} />
      {open && (
        <Modal title={open.title} onClose={() => setOpen(null)} wide>
          <pre className="font-mono text-xs whitespace-pre-wrap break-all text-gray-800 dark:text-gray-100">{open.value}</pre>
        </Modal>
      )}
    </>
  );
}

function Network({ clusterId }: { clusterId: string }) {
  const { data, error } = useLoad<PolicyRule[]>(() => api.listNetworkPolicies(clusterId), [clusterId]);
  const [direction, setDirection] = useState<"ingress" | "egress">("ingress");
  const rules = (data ?? []).filter((rule) => !rule.deny_all && rule.direction === direction);
  const pages = usePaged(rules);
  if (!data) return <Loading error={error} />;
  const denied = data.filter((rule) => rule.deny_all);
  return (
    <>
      <div className="flex items-center gap-2 mb-3">
        <Button size="sm" variant="secondary" active={direction === "ingress"} onClick={() => setDirection("ingress")}>
          Who may call it
        </Button>
        <Button size="sm" variant="secondary" active={direction === "egress"} onClick={() => setDirection("egress")}>
          What it may call
        </Button>
        {denied.length > 0 && (
          <span className="ml-auto text-xs text-gray-600 dark:text-gray-300">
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
            <tr key={index} className="border-t border-white/10">
              <td className={`${td} font-medium`}>
                {rule.target}
                <span className="block text-xs font-normal text-gray-500 dark:text-gray-400">{rule.namespace}</span>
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

function Ingress({ clusterId }: { clusterId: string }) {
  const ingresses = useLoad<IngressInfo[]>(() => api.listIngresses(clusterId), [clusterId]);
  const certificates = useLoad<CertificateInfo[]>(() => api.listCertificates(clusterId), [clusterId]);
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
          </tr>
        </thead>
        <tbody>
          {ingressPages.shown.map((ingress) => (
            <tr key={`${ingress.namespace}/${ingress.name}`} className="border-t border-white/10">
              <td className={`${td} font-medium`}>
                {ingress.name}
                <span className="block text-xs font-normal text-gray-500 dark:text-gray-400">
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
            </tr>
          ))}
          {ingresses.data.length === 0 && (
            <tr>
              <td className={td} colSpan={4}>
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
            <tr key={`${certificate.namespace}/${certificate.name}`} className="border-t border-white/10">
              <td className={`${td} font-medium`}>{certificate.name}</td>
              <td className={`${td} font-mono text-xs`}>{certificate.dns_names.join(", ")}</td>
              <td className={td}>{certificate.issuer}</td>
              <td className={td}>{certificate.ready ? "yes" : <span className="text-red-600 dark:text-red-300">no</span>}</td>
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
  const [view, setView] = useState<View>("network");
  return (
    <div>
      <div className="flex gap-2 mb-4">
        {VIEWS.map(([id, name]) => (
          <Button key={id} size="sm" variant="secondary" active={view === id} onClick={() => setView(id)}>
            {name}
          </Button>
        ))}
      </div>
      <Card className="p-5 hover:!transform-none overflow-x-auto">
        {view === "secrets" && <Secrets clusterId={cluster.id} />}
        {view === "configmaps" && <ConfigMaps clusterId={cluster.id} />}
        {view === "network" && <Network clusterId={cluster.id} />}
        {view === "ingress" && <Ingress clusterId={cluster.id} />}
      </Card>
    </div>
  );
}
