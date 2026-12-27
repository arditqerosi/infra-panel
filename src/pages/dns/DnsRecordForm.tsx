import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Select } from "@/components/Select";
import { TextField } from "@/components/TextField";
import type { DnsRecord } from "@/types";

const RECORD_TYPES = ["A", "AAAA", "CNAME", "MX", "TXT", "NS", "SRV", "CAA", "HTTPS"];

interface DnsRecordFormProps {
  form: DnsRecord;
  editing: boolean;
  cloudflare: boolean;
  needsPriority: boolean;
  defaultPriority: number;
  saving: boolean;
  onChange: (form: DnsRecord) => void;
  onSubmit: (e: React.FormEvent) => void;
  onCancel: () => void;
}

/** Adds or changes one record. */
export function DnsRecordForm({ form, editing, cloudflare, needsPriority, defaultPriority, saving, onChange, onSubmit, onCancel }: DnsRecordFormProps) {
  return (
    <Card className="p-6">
      <h3 className="text-lg font-semibold text-ink mb-4">
        {editing ? "Edit Record" : "Add Record"}
      </h3>
      <form onSubmit={onSubmit} className="space-y-4">
        <div className="grid gap-4 sm:grid-cols-2">
          <div>
            <label className="block text-sm font-medium text-ink mb-1">
              Type
            </label>
            <Select
              value={form.record_type}
              onChange={(record_type) => onChange({ ...form, record_type })}
              options={RECORD_TYPES.map((t) => ({ value: t, label: t }))}
            />
          </div>
          <div>
            <label className="block text-sm font-medium text-ink mb-1">
              Name
            </label>
            <TextField
              mono
              placeholder="@ or subdomain"
              value={form.name}
              onChange={(value) => onChange({ ...form, name: value })}
              required
            />
          </div>
        </div>
        <div>
          <label className="block text-sm font-medium text-ink mb-1">
            Value
          </label>
          <TextField
            mono
            placeholder={
              form.record_type === "A"
                ? "IP address e.g. 1.2.3.4"
                : form.record_type === "CNAME"
                ? "Target hostname"
                : form.record_type === "HTTPS"
                ? "Target hostname e.g. cdn.example.com"
                : form.record_type === "TXT"
                ? "Text value"
                : "Value"
            }
            value={form.data}
            onChange={(value) => onChange({ ...form, data: value })}
            required
          />
        </div>
        <div className="grid gap-4 sm:grid-cols-2">
          <div>
            <label className="block text-sm font-medium text-ink mb-1">
              TTL (seconds)
            </label>
            <TextField
              type="number"
              min={cloudflare ? 1 : 600}
              hint={cloudflare ? "1 = automatic" : undefined}
              value={form.ttl ?? 3600}
              onChange={(value) => onChange({ ...form, ttl: Number(value) })}
            />
          </div>
          {needsPriority && (
            <div>
              <label className="block text-sm font-medium text-ink mb-1">
                Priority
              </label>
              <TextField
                type="number"
                min={0}
                placeholder={String(defaultPriority)}
                value={form.priority ?? ""}
                onChange={(value) =>
                  onChange({
                    ...form,
                    priority: value === "" ? undefined : Number(value),
                  })
                }
              />
            </div>
          )}
        </div>
        <div className="flex gap-3">
          <Button type="submit" variant="primary" size="sm" disabled={saving}>
            {saving ? "Saving..." : editing ? "Update Record" : "Add Record"}
          </Button>
          <Button type="button" variant="secondary" size="sm" onClick={onCancel}>
            Cancel
          </Button>
        </div>
      </form>
    </Card>
  );
}
