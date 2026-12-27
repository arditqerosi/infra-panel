import { Form } from "@/components/Form";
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
  onSubmit: () => void;
  onCancel: () => void;
}

/** Adds or changes one record. */
export function DnsRecordForm({ form, editing, cloudflare, needsPriority, defaultPriority, saving, onChange, onSubmit, onCancel }: DnsRecordFormProps) {
  return (
    <Card className="p-6">
      <h3 className="text-lg font-semibold text-ink mb-4">
        {editing ? "Edit Record" : "Add Record"}
      </h3>
      <Form onSubmit={onSubmit} submitText={editing ? "Update Record" : "Add Record"} busyText="Saving..." busy={saving} onCancel={onCancel}>
        <div className="grid gap-4 sm:grid-cols-2">
          <Select
            label="Type"
            value={form.record_type}
            onChange={(record_type) => onChange({ ...form, record_type })}
            options={RECORD_TYPES.map((t) => ({ value: t, label: t }))}
          />
          <TextField
            label="Name"
            mono
            placeholder="@ or subdomain"
            value={form.name}
            onChange={(value) => onChange({ ...form, name: value })}
            required
          />
        </div>
        <TextField
          label="Value"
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
        <div className="grid gap-4 sm:grid-cols-2">
          <TextField
            label="TTL (seconds)"
            type="number"
            min={cloudflare ? 1 : 600}
            hint={cloudflare ? "1 = automatic" : undefined}
            value={form.ttl ?? 3600}
            onChange={(value) => onChange({ ...form, ttl: Number(value) })}
          />
          {needsPriority && (
            <TextField
              label="Priority"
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
          )}
        </div>
      </Form>
    </Card>
  );
}
