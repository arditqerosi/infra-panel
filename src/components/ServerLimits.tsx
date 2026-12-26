import { useEffect, useState } from "react";
import { api } from "@/api";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { TextField } from "@/components/TextField";
import { Notice } from "@/components/infra/bits";
import type { Limits } from "@/types";

const FIELDS = [
  ["disk", "Disk %"],
  ["memory", "Memory %"],
  ["cpu", "CPU %"],
] as const;

type Form = Record<keyof Limits, string>;

/** From how much use on a server is worth a notification. */
export function ServerLimits({ serverId }: { serverId: string }) {
  const [form, setForm] = useState<Form | null>(null);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .serverLimits(serverId)
      .then((limits) => setForm({ cpu: `${limits.cpu ?? ""}`, memory: `${limits.memory ?? ""}`, disk: `${limits.disk ?? ""}` }))
      .catch((e) => setError(String(e)));
  }, [serverId]);

  async function save(values: Form) {
    const limit = (text: string) => (text.trim() ? Number(text) : null);
    setError(null);
    try {
      await api.setServerLimits(serverId, { cpu: limit(values.cpu), memory: limit(values.memory), disk: limit(values.disk) });
      setSaved(true);
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <Card className="p-5">
      <h3 className="mb-1 text-lg font-semibold text-ink">Notify me from</h3>
      <p className="mb-4 text-sm text-muted">Empty = never. CPU and memory must stay over the limit for 5 minutes. Only while Watch is on.</p>
      {error && (
        <div className="mb-3">
          <Notice kind="error">{error}</Notice>
        </div>
      )}
      {form && (
        <form
          className="flex flex-wrap items-end gap-3"
          onSubmit={(event) => {
            event.preventDefault();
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
        </form>
      )}
    </Card>
  );
}
