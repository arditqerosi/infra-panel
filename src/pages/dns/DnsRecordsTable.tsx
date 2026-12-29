import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import type { DnsRecord } from "@/types";

export const recordKey = (record: DnsRecord) => record.id ?? `${record.record_type}:${record.name}:${record.data}`;

interface DnsRecordsTableProps {
  records: DnsRecord[];
  query: string;
  cloudflare: boolean;
  deletingKey: string | null;
  onEdit: (record: DnsRecord) => void;
  onDelete: (record: DnsRecord) => void;
}

/** One page of the records of a domain. */
export function DnsRecordsTable({ records, query, cloudflare, deletingKey, onEdit, onDelete }: DnsRecordsTableProps) {
  return (
    <Card className="overflow-x-auto">
      <table className="w-full text-sm">
        <thead>
          <tr className="border-b border-line">
            <th className="text-left px-4 py-3 text-xs font-semibold text-muted w-16">
              Type
            </th>
            <th className="text-left px-4 py-3 text-xs font-semibold text-muted">
              Name
            </th>
            <th className="text-left px-4 py-3 text-xs font-semibold text-muted">
              Value
            </th>
            <th className="text-left px-4 py-3 text-xs font-semibold text-muted w-20">
              TTL
            </th>
            <th className="px-4 py-3 w-24" />
          </tr>
        </thead>
        <tbody>
          {records.length === 0 && (
            <tr>
              <td colSpan={5} className="px-4 py-6 text-center text-muted">
                No records match "{query}".
              </td>
            </tr>
          )}
          {records.map((r, i) => {
            const key = `${r.record_type}:${r.name}:${i}`;
            const isDeleting = deletingKey === recordKey(r);
            return (
              <tr
                key={key}
                className="border-b border-line hover:bg-well transition-colors"
              >
                <td className="px-4 py-3">
                  <span className="inline-block px-2 py-0.5 rounded text-xs font-bold bg-soft text-softink">
                    {r.record_type}
                  </span>
                </td>
                <td className="px-4 py-3 font-mono text-ink">
                  {r.name}
                </td>
                <td className="px-4 py-3 font-mono text-ink max-w-xs truncate">
                  {r.priority != null ? `[${r.priority}] ` : ""}
                  {r.data}
                </td>
                <td className="px-4 py-3 text-muted">{cloudflare && r.ttl === 1 ? "auto" : (r.ttl ?? "—")}</td>
                <td className="px-4 py-3">
                  <div className="flex items-center gap-2 justify-end">
                    <Button variant="ghost" size="sm" onClick={() => onEdit(r)}>
                      Edit
                    </Button>
                    <Button
                      variant="danger"
                      size="sm"
                      onClick={() => onDelete(r)}
                      disabled={isDeleting}
                    >
                      {isDeleting ? "..." : "Delete"}
                    </Button>
                  </div>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </Card>
  );
}
