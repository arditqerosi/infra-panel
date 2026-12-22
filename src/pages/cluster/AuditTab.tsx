import { useEffect, useState } from "react";
import { api } from "@/api";
import { Button, Card, Spinner } from "@/components";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import type { AuditEntry } from "@/types";

export function AuditTab() {
  const { cluster } = useCluster();
  const [entries, setEntries] = useState<AuditEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  function load() {
    api.listAudit(cluster.id, 300).then(setEntries).catch((e) => setError(String(e)));
  }
  useEffect(load, [cluster.id]);

  if (error) return <Notice kind="error">{error}</Notice>;
  if (!entries) return <Spinner />;

  return (
    <Card className="p-5 hover:!transform-none overflow-x-auto">
      <SectionTitle right={<Button size="sm" variant="secondary" onClick={load}>Reload</Button>}>
        What was done from this panel
      </SectionTitle>
      {entries.length === 0 ? (
        <p className="text-sm text-gray-500 dark:text-gray-400">Nothing yet. Every change made from here is written down, with its result.</p>
      ) : (
        <table className="w-full">
          <thead>
            <tr>
              <th className={th}>When</th>
              <th className={th}>Action</th>
              <th className={th}>On</th>
              <th className={th}>Detail</th>
              <th className={th}>Result</th>
            </tr>
          </thead>
          <tbody>
            {entries.map((entry) => (
              <tr key={entry.id} className="border-t border-white/10">
                <td className={`${td} whitespace-nowrap`}>{formatTime(entry.at)}</td>
                <td className={td}>{entry.action}</td>
                <td className={`${td} font-mono text-xs`}>{entry.target}</td>
                <td className={`${td} font-mono text-xs`}>{entry.detail ?? ""}</td>
                <td className={td}>
                  {entry.ok ? "ok" : <span className="text-red-600 dark:text-red-300" title={entry.error ?? ""}>failed: {entry.error}</span>}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Card>
  );
}
