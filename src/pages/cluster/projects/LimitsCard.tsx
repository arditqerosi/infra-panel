import { useState } from "react";
import { Button, Card } from "@/components";
import { Notice, SectionTitle, UsageBar } from "@/components/infra/bits";
import { formatBytes, percent } from "@/lib/format";
import { LimitsForm } from "@/pages/cluster/projects/LimitsForm";
import { SharingNotices } from "@/pages/cluster/projects/SharingNotices";
import type { Amounts, Cluster, NamespaceUse, Sharing } from "@/types";

const ROWS: [keyof Amounts, string, (value: number) => string][] = [
  ["kept", "Memory asked for", formatBytes],
  ["most", "May grow to", formatBytes],
  ["pods", "Pods", String],
  ["storage", "Storage", formatBytes],
];

function Uses({ use }: { use: NamespaceUse }) {
  return (
    <div className="grid gap-x-8 gap-y-4 sm:grid-cols-2 xl:grid-cols-4">
      {ROWS.map(([key, name, show]) => {
        const used = use.now[key] ?? 0;
        const allowed = use.allowed[key];
        return (
          <div key={key}>
            <p className="mb-1.5 text-xs font-medium text-ink">{name}</p>
            {allowed == null ? (
              <p className="text-sm text-muted">{`${show(used)}, no limit`}</p>
            ) : (
              <UsageBar value={Math.min(100, percent(used, allowed) ?? 100)} label={`${show(used)} of ${show(allowed)}`} />
            )}
          </div>
        );
      })}
    </div>
  );
}

/** What a project may use of the cluster it shares, for each of its namespaces. */
export function LimitsCard({ cluster, sharing, onChanged }: { cluster: Cluster; sharing: Sharing; onChanged: () => void }) {
  const [editing, setEditing] = useState<string | null>(null);
  return (
    <Card flat>
      <SectionTitle>Limits</SectionTitle>
      <div className="flex flex-col gap-6">
        <SharingNotices sharing={sharing} />
        {sharing.namespaces.map((use) => (
          <section key={use.namespace} className="flex flex-col gap-4">
            <div className="flex flex-wrap items-center gap-3">
              <h4 className="min-w-0 break-words text-sm font-semibold text-ink">{use.namespace}</h4>
              {use.almost_full.length > 0 && <span className="text-sm font-medium text-warnink">{`Almost full: ${use.almost_full.join(", ")}`}</span>}
              {!cluster.read_only && editing !== use.namespace && (
                <Button size="sm" variant={use.own ? "secondary" : undefined} className="ml-auto" onClick={() => setEditing(use.namespace)}>
                  {!use.exists ? "Create it" : use.own ? "Change" : "Set limits"}
                </Button>
              )}
            </div>
            {use.exists ? <Uses use={use} /> : <p className="text-sm text-muted">This namespace does not exist yet.</p>}
            {use.others.length > 0 && <p className="text-sm text-muted">{`Also set, not by this app: ${use.others.join(", ")}. The strictest limit counts.`}</p>}
            {editing === use.namespace && (
              <LimitsForm
                clusterId={cluster.id}
                use={use}
                capacity={sharing.capacity}
                onCancel={() => setEditing(null)}
                onSaved={() => {
                  setEditing(null);
                  onChanged();
                }}
              />
            )}
          </section>
        ))}
        {sharing.namespaces.length === 0 && sharing.errors.length === 0 && <Notice>Give the project a namespace under Settings.</Notice>}
      </div>
    </Card>
  );
}
