import { Button } from "@/components/Button";
import { td, th } from "@/components/infra/bits";
import { formatAge, formatBytes, formatCpu } from "@/lib/format";
import type { Instance, InstanceUsage } from "@/types";

interface InstancesTableProps {
  instances: Instance[];
  usage: Map<string, InstanceUsage>;
  isCluster: boolean;
  readOnly: boolean;
  onLogs: (instance: Instance) => void;
  onShell: (instance: Instance) => void;
  onDelete: (instance: Instance) => void;
}

/** The pods or containers of a workload. */
export function InstancesTable({ instances, usage, isCluster, readOnly, onLogs, onShell, onDelete }: InstancesTableProps) {
  return (
    <div className="overflow-x-auto">
      <table className="w-full">
        <thead>
          <tr>
            <th className={th}>{isCluster ? "Pod" : "Container"}</th>
            <th className={th}>Status</th>
            <th className={th}>Restarts</th>
            <th className={th}>CPU</th>
            <th className={th}>Memory</th>
            <th className={th}>Node</th>
            <th className={th}>Age</th>
            <th className={th} />
          </tr>
        </thead>
        <tbody>
          {instances.map((instance) => {
            const used = usage.get(`${instance.namespace}/${instance.name}`);
            return (
              <tr key={instance.id} className="border-t border-line">
                <td className={`${td} font-mono text-xs`}>{instance.name}</td>
                <td className={td}>
                  <span className={instance.ready ? "" : "text-warnink"}>{instance.status}</span>
                </td>
                <td className={td}>{instance.restarts}</td>
                <td className={td}>
                  {used ? `${formatCpu(used.cpu_m)}${used.cpu_limit_m ? ` / ${formatCpu(used.cpu_limit_m)}` : ""}` : "–"}
                </td>
                <td className={td}>
                  {used ? `${formatBytes(used.mem_bytes)}${used.mem_limit ? ` / ${formatBytes(used.mem_limit)}` : ""}` : "–"}
                </td>
                <td className={td}>{instance.node ?? "–"}</td>
                <td className={td}>{formatAge(instance.started_at)}</td>
                <td className={`${td} whitespace-nowrap text-right`}>
                  <Button size="sm" variant="secondary" onClick={() => onLogs(instance)}>
                    Logs
                  </Button>{" "}
                  {!readOnly && (
                    <>
                      <Button
                        size="sm"
                        variant="secondary"
                        disabled={!instance.ready}
                        onClick={() => onShell(instance)}
                      >
                        Shell
                      </Button>{" "}
                      {isCluster && (
                        <Button size="sm" variant="danger" onClick={() => onDelete(instance)}>
                          Delete
                        </Button>
                      )}
                    </>
                  )}
                </td>
              </tr>
            );
          })}
          {instances.length === 0 && (
            <tr>
              <td className={td} colSpan={8}>
                Nothing is running.
              </td>
            </tr>
          )}
        </tbody>
      </table>
    </div>
  );
}
