import { useEffect, useState } from "react";
import { useService } from "@/di";
import { MonitoringService } from "@/services/monitoring.service";
import { Form } from "@/components/Form";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { TextField } from "@/components/TextField";
import { Notice } from "@/components/infra/bits";
import type { Limits, LimitsOwner } from "@/types";

const FIELDS = [
  ["disk", "Disk %"],
  ["memory", "Memory %"],
  ["cpu", "CPU %"],
] as const;

type Form = Record<keyof Limits, string>;

/** From how much use on a server, or on a node of a cluster, is worth a notification. */
export function UsageLimits({ owner, id }: { owner: LimitsOwner; id: string }) {
  const monitoringService = useService(MonitoringService);
  const [form, setForm] = useState<Form | null>(null);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    monitoringService
      .limits(owner, id)
      .then((limits) => setForm({ cpu: `${limits.cpu ?? ""}`, memory: `${limits.memory ?? ""}`, disk: `${limits.disk ?? ""}` }))
      .catch((e) => setError(String(e)));
  }, [owner, id]);

  async function save(values: Form) {
    const limit = (text: string) => (text.trim() ? Number(text) : null);
    setError(null);
    try {
      await monitoringService.setLimits(owner, id, { cpu: limit(values.cpu), memory: limit(values.memory), disk: limit(values.disk) });
      setSaved(true);
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <Card className="p-5">
      <h3 className="mb-1 text-lg font-semibold text-ink">Notify me from</h3>
      <p className="mb-4 text-sm text-muted">{owner === "cluster" && "Counts for each node; the disk limit also for each volume. "}Empty = never. CPU and memory must stay over the limit for 5 minutes. Only while Watch is on.</p>
      {error && (
        <div className="mb-3">
          <Notice kind="error">{error}</Notice>
        </div>
      )}
      {form && (
        <Form
          className="flex flex-wrap items-end gap-3"
          onSubmit={() => {
            save(form);
          }}
        >
          {FIELDS.map(([key, label]) => (
            <TextField
              key={key}
              className="w-28"
              type="number"
              min={1}
              label={label}
              value={form[key]}
              onChange={(value) => {
                setSaved(false);
                setForm({ ...form, [key]: value });
              }}
            />
          ))}
          <Button type="submit" variant="secondary" disabled={saved}>
            {saved ? "Saved" : "Save"}
          </Button>
        </Form>
      )}
    </Card>
  );
}
