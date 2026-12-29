import { useState } from "react";
import { useService } from "@/di";
import { SharingService } from "@/services/sharing.service";
import { Button, TextField } from "@/components";
import { Form } from "@/components/Form";
import { Notice } from "@/components/infra/bits";
import { keptWith, toAmounts, toForm, tooLow } from "@/lib/sharing";
import { CapacityLine } from "@/pages/cluster/projects/SharingNotices";
import type { Capacity, NamespaceUse } from "@/types";

interface Props {
  clusterId: string;
  use: NamespaceUse;
  capacity: Capacity | null;
  onSaved: () => void;
  onCancel: () => void;
}

export function LimitsForm({ clusterId, use, capacity, onSaved, onCancel }: Props) {
  const sharingService = useService(SharingService);
  const [form, setForm] = useState(() => toForm(use));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const amounts = toAmounts(form);
  const blocked = use.refused.length > 0;
  const withDefault = use.no_limit.filter((name) => !use.refused.includes(name));
  const low = tooLow(amounts, use.now);

  function save(next: typeof amounts | null) {
    setSaving(true);
    setError(null);
    sharingService
      .setLimits(clusterId, use.namespace, next)
      .then(onSaved)
      .catch((e) => setError(String(e)))
      .finally(() => setSaving(false));
  }

  const field = (key: keyof typeof form, label: string, note: string, hint: string) => (
    <TextField
      label={label}
      note={note}
      hint={hint}
      type="number"
      min={0}
      required={key === "kept" || key === "most"}
      value={form[key]}
      onChange={(value) => setForm((old) => ({ ...old, [key]: value }))}
    />
  );

  return (
    <Form onSubmit={() => save(amounts)} className="flex flex-col gap-4">
      <div className="grid gap-4 sm:grid-cols-2">
        {field("kept", "Memory its containers may ask for", "GiB", "All requests together. Leave room for a deploy, when old and new copies run at once.")}
        {field("most", "Memory they may grow to", "GiB", "All memory limits together.")}
        {field("pods", "Pods", "optional", "Empty: no limit.")}
        {field("storage", "Storage", "GiB, optional", "All volumes together. Empty: no limit.")}
      </div>
      {blocked && (
        <Notice kind="error">
          {`${use.refused.join(", ")}: a container asks for more than 256 MiB and names no memory limit. With limits here it would get 256 MiB, and Kubernetes would refuse to start it again. Write a memory limit in its file and deploy that first.`}
        </Notice>
      )}
      {withDefault.length > 0 && (
        <Notice kind="warning">
          {`${withDefault.join(", ")}: a container names no memory limit. After its next start it may use 256 MiB, and is stopped above that. If it needs more, write it in its file first.`}
        </Notice>
      )}
      {low.length > 0 && <Notice kind="warning">{`Less than it uses now: ${low.join(", ")}. What runs goes on, but nothing new starts, also no deploy.`}</Notice>}
      <CapacityLine capacity={capacity} kept={capacity ? keptWith(capacity, use, amounts) : undefined} />
      {error && <Notice kind="error">{error}</Notice>}
      <div className="flex flex-wrap gap-3">
        <Button type="submit" loading={saving}>
          {use.exists ? "Save limits" : "Create the namespace with these limits"}
        </Button>
        <Button variant="secondary" disabled={saving} onClick={onCancel}>
          Cancel
        </Button>
        {use.own && (
          <Button variant="danger" className="ml-auto" disabled={saving} onClick={() => save(null)}>
            Remove limits
          </Button>
        )}
      </div>
    </Form>
  );
}
