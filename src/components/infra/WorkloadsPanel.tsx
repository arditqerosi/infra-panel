import { useMemo, useState } from "react";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Pagination } from "@/components/Pagination";
import { SearchInput } from "@/components/SearchInput";
import { Select } from "@/components/Select";
import { WorkloadDetail } from "@/components/infra/WorkloadDetail";
import { StatusBadge, td, th } from "@/components/infra/bits";
import { formatAge, formatBytes, formatCpu } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import type { InstanceUsage, MetricsSnapshot, Scope, Snapshot } from "@/types";

interface Props {
  scope: Scope;
  snapshot: Snapshot;
  metrics: MetricsSnapshot | null;
  readOnly: boolean;
  onChanged?: () => void;
  /** The workload to open right away. */
  initialOpenId?: string | null;
}

/** The version part of an image: its tag, or the start of its digest. */
function imageTag(image: string): string {
  const digest = image.split("@sha256:")[1];
  if (digest) return `@${digest.slice(0, 10)}`;
  const tag = image.slice(image.lastIndexOf("/") + 1).split(":")[1];
  return tag ? (tag.length > 14 ? tag.slice(0, 12) + "…" : tag) : "latest";
}

export function WorkloadsPanel({ scope, snapshot, metrics, readOnly, onChanged = () => {}, initialOpenId = null }: Props) {
  const [namespace, setNamespace] = useState("");
  const [search, setSearch] = useState("");
  const [onlyProblems, setOnlyProblems] = useState(false);
  const [openId, setOpenId] = useState<string | null>(initialOpenId);

  const usage = useMemo(() => {
    const map = new Map<string, InstanceUsage>();
    for (const instance of metrics?.instances ?? []) map.set(`${instance.namespace}/${instance.name}`, instance);
    return map;
  }, [metrics]);

  const totals = useMemo(() => {
    const map = new Map<string, { cpu: number; mem: number }>();
    for (const instance of metrics?.instances ?? []) {
      if (!instance.workload_id) continue;
      const total = map.get(instance.workload_id) ?? { cpu: 0, mem: 0 };
      total.cpu += instance.cpu_m;
      total.mem += instance.mem_bytes;
      map.set(instance.workload_id, total);
    }
    return map;
  }, [metrics]);

  const namespaces = useMemo(
    () => [...new Set(snapshot.workloads.map((w) => w.namespace).filter(Boolean))].sort(),
    [snapshot],
  );

  const rows = snapshot.workloads.filter(
    (w) =>
      (!namespace || w.namespace === namespace) &&
      (!search || w.name.toLowerCase().includes(search.toLowerCase())) &&
      (!onlyProblems || ["degraded", "failed", "progressing"].includes(w.status)),
  );
  const pages = usePaged(rows);
  const open = openId ? snapshot.workloads.find((w) => w.id === openId) : null;

  return (
    <div>
      <div className="flex flex-wrap items-center gap-2 mb-3">
        <SearchInput className="w-72" placeholder="Search by name" value={search} onChange={setSearch} />
        {namespaces.length > 1 && (
          <Select
            className="w-48"
            value={namespace}
            onChange={setNamespace}
            options={[{ value: "", label: "All namespaces" }, ...namespaces.map((name) => ({ value: name, label: name }))]}
          />
        )}
        <Button size="sm" variant="secondary" active={onlyProblems} onClick={() => setOnlyProblems(!onlyProblems)}>
          Only problems
        </Button>
        <span className="ml-auto text-xs text-muted">
          {rows.length} of {snapshot.workloads.length}
        </span>
      </div>

      <Card className="overflow-x-auto">
        <table className="w-full">
          <thead>
            <tr>
              <th className={th}>Name</th>
              {namespaces.length > 1 && <th className={th}>Namespace</th>}
              <th className={th}>Status</th>
              <th className={th}>Ready</th>
              <th className={th}>Restarts</th>
              <th className={th}>CPU</th>
              <th className={th}>Memory</th>
              <th className={th}>Version</th>
              <th className={th}>Age</th>
            </tr>
          </thead>
          <tbody>
            {pages.shown.map((workload) => {
              const total = totals.get(workload.id);
              return (
                <tr
                  key={workload.id}
                  className="border-t border-line cursor-pointer hover:bg-well"
                  onClick={() => setOpenId(workload.id)}
                >
                  <td className={td}>
                    <span className="font-medium text-ink">{workload.name}</span>
                    <span className="ml-2 text-xs text-muted">{workload.kind}</span>
                    {workload.managed_by && (
                      <span className="ml-2 text-xs px-1.5 py-0.5 rounded bg-tag text-tagink" title={`Managed by ${workload.managed_by}`}>
                        {workload.managed_by}
                      </span>
                    )}
                    {workload.autoscaler && (
                      <span
                        className={`ml-2 text-xs px-1.5 py-0.5 rounded ${workload.autoscaler.paused ? "bg-warnbg text-warnink" : "bg-tag text-tagink"}`}
                      >
                        {workload.autoscaler.paused ? "autoscaling paused" : "autoscaled"}
                      </span>
                    )}
                  </td>
                  {namespaces.length > 1 && <td className={td}>{workload.namespace}</td>}
                  <td className={td}>
                    <StatusBadge status={workload.status} detail={workload.status_detail} />
                  </td>
                  <td className={td}>
                    {workload.ready}/{workload.desired}
                  </td>
                  <td className={td}>{workload.restarts}</td>
                  <td className={td}>{total ? formatCpu(total.cpu) : "–"}</td>
                  <td className={td}>{total ? formatBytes(total.mem) : "–"}</td>
                  <td className={`${td} font-mono text-xs`} title={workload.images.join("\n")}>
                    {workload.images[0] ? imageTag(workload.images[0]) : "–"}
                  </td>
                  <td className={td}>{formatAge(workload.created_at)}</td>
                </tr>
              );
            })}
            {rows.length === 0 && (
              <tr>
                <td className={td} colSpan={9}>
                  Nothing matches.
                </td>
              </tr>
            )}
          </tbody>
        </table>
        <div className="px-4 pb-3">
          <Pagination {...pages.pager} />
        </div>
      </Card>

      {open && (
        <WorkloadDetail
          scope={scope}
          workload={open}
          usage={usage}
          events={snapshot.events.filter(
            (e) => e.namespace === open.namespace && (e.object_name === open.name || e.object_name.startsWith(`${open.name}-`)),
          )}
          readOnly={readOnly}
          onClose={() => setOpenId(null)}
          onChanged={onChanged}
        />
      )}
    </div>
  );
}
