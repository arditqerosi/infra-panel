import { useState } from "react";
import { useService } from "@/di";
import { ClusterObjectsService } from "@/services/cluster-objects.service";
import { Button, Pagination } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { Notice, td, th } from "@/components/infra/bits";
import { formatAge } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import type { ServiceInfo, Services as ServiceList } from "@/types";

const MAX_NAMES = 5;

function Answering({ service }: { service: ServiceInfo }) {
  if (service.kind === "ExternalName") return <span className="text-muted">Points to a name outside the cluster</span>;
  if (!service.pods) return <span className="text-muted">Not known</span>;
  if (service.problem && service.pods.length === 0) return <span className="font-medium text-badink">{service.problem}</span>;
  if (service.pods.length === 0) return <span className="text-muted">No selector, and no address entered by hand</span>;
  const ready = service.pods.filter((pod) => pod.ready).length;
  // The ones that do not answer first: they are what the reader looks for.
  const pods = [...service.pods].sort((a, b) => Number(a.ready) - Number(b.ready));
  return (
    <>
      <span className={`font-medium ${service.problem ? "text-badink" : ready < pods.length ? "text-warnink" : "text-fineink"}`}>
        {service.problem ?? `${ready} of ${pods.length} ready`}
      </span>
      {pods.slice(0, MAX_NAMES).map((pod) => (
        <span key={pod.name} className="block font-mono text-xs">
          {pod.name}
          {!pod.ready && <span className="text-badink"> not ready</span>}
        </span>
      ))}
      {pods.length > MAX_NAMES && <span className="block text-xs text-muted">and {pods.length - MAX_NAMES} more</span>}
    </>
  );
}

export function Services({ clusterId }: { clusterId: string }) {
  const clusterObjectsService = useService(ClusterObjectsService);
  const [round, setRound] = useState(0);
  const { data, error } = useLoad<ServiceList>(() => clusterObjectsService.listServices(clusterId), [clusterId, round]);
  const pages = usePaged(data?.services ?? []);
  if (!data) return <Loading error={error} />;
  const silent = data.services.filter((service) => service.problem).length;
  return (
    <>
      <div className="mb-3 flex flex-col gap-3 empty:hidden">
        {data.errors.length > 0 && <Notice kind="warning">{data.errors.join("\n")}</Notice>}
        {silent > 0 && (
          <Notice kind="error">
            {silent === 1 ? "One service has" : `${silent} services have`} no pod that answers. Whoever calls{" "}
            {silent === 1 ? "it" : "them"} gets an error.
          </Notice>
        )}
      </div>
      <div className="mb-3 flex flex-wrap items-center gap-2">
        <SearchInput className="w-64" placeholder="Search services" value={pages.search} onChange={pages.setSearch} />
        <Button size="sm" variant="secondary" onClick={() => setRound(round + 1)}>
          Refresh
        </Button>
      </div>
      <table className="w-full">
        <thead>
          <tr>
            <th className={th}>Service</th>
            <th className={th}>Ports</th>
            <th className={th}>Pods that answer</th>
            <th className={th}>Address</th>
            <th className={th}>Age</th>
          </tr>
        </thead>
        <tbody>
          {pages.shown.map((service) => (
            <tr key={`${service.namespace}/${service.name}`} className="border-t border-line">
              <td className={td}>
                <span className="font-medium">{service.name}</span>
                <span className="block text-xs text-muted">
                  {service.namespace} · {service.kind}
                </span>
              </td>
              <td className={`${td} font-mono text-xs`}>
                {service.ports.length === 0 && "–"}
                {service.ports.map((port) => (
                  <span key={port} className="block">
                    {port}
                  </span>
                ))}
              </td>
              <td className={td}>
                <Answering service={service} />
                {service.selector && <span className="block text-xs text-muted">Selector: {service.selector}</span>}
              </td>
              <td className={`${td} font-mono text-xs`}>{service.addresses.join(", ") || "–"}</td>
              <td className={td}>{formatAge(service.created_at)}</td>
            </tr>
          ))}
          {data.services.length === 0 && (
            <tr>
              <td className={td} colSpan={5}>
                No services in the shown namespaces.
              </td>
            </tr>
          )}
        </tbody>
      </table>
      <Pagination {...pages.pager} />
    </>
  );
}
