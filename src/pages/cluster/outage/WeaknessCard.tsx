import { ReactNode, useState } from "react";
import { Button } from "@/components/Button";
import { CodeArea } from "@/components/CodeArea";
import { CopyButton } from "@/components/CopyButton";
import { Form } from "@/components/Form";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import { DangerTag } from "@/pages/cluster/outage/DangerTag";
import type { OutageItem, Weakness } from "@/types";

interface RowProps {
  item: OutageItem;
  /** Steps for this one. */
  onGuide?: (key: string) => void;
  /** Without a reason it counts again. */
  onAside: (key: string, reason: string | null) => Promise<void>;
}

function Row({ item, onGuide, onAside }: RowProps) {
  const [open, setOpen] = useState<"lines" | "aside" | null>(null);
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  function put(why: string | null) {
    setBusy(true);
    setError(null);
    onAside(item.key, why)
      .then(() => setOpen(null))
      .catch((e) => setError(String(e)))
      .finally(() => setBusy(false));
  }

  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-2 py-2">
      <div className="min-w-0 flex-[1_1_16rem]">
        <p className="break-all text-sm font-medium text-ink">{item.name}</p>
        {item.note && <p className="text-sm text-muted">{item.note}</p>}
        {item.aside && <p className="text-sm text-muted">Put aside: {item.aside}</p>}
        {error && open === null && <p className="text-sm text-badink">{error}</p>}
      </div>
      <div className="flex gap-2">
        {onGuide && !item.aside && (
          <Button size="sm" onClick={() => onGuide(item.key)}>
            Keep it alive
          </Button>
        )}
        {item.lines && (
          <Button size="sm" variant="secondary" onClick={() => setOpen("lines")}>
            Show the lines
          </Button>
        )}
        <Button size="sm" variant="secondary" loading={busy && open === null} onClick={() => (item.aside ? put(null) : setOpen("aside"))}>
          {item.aside ? "Count it again" : "Put aside"}
        </Button>
      </div>
      {open === "lines" && item.lines && (
        <Modal title={item.name} onClose={() => setOpen(null)} wide>
          <div className="flex flex-col gap-4">
            <p className="text-sm text-muted">
              Add these to the manifest in your repository, then deploy. This app does not change it here: the next deploy would undo it.
            </p>
            <CodeArea value={item.lines} className="h-80" />
            <div className="self-end">
              <CopyButton text={item.lines} />
            </div>
          </div>
        </Modal>
      )}
      {open === "aside" && (
        <Modal title={`Put ${item.name} aside`} onClose={() => setOpen(null)}>
          <Form className="flex flex-col gap-4" onSubmit={() => put(reason)}>
            <p className="text-sm text-muted">It stays in the list, but no longer counts, and you get no message about it.</p>
            {error && <Notice kind="error">{error}</Notice>}
            <TextField label="Why it can stay like this" value={reason} onChange={setReason} placeholder="It must run only once" />
            <Button type="submit" className="self-end" loading={busy} disabled={!reason.trim()}>
              Put aside
            </Button>
          </Form>
        </Modal>
      )}
    </li>
  );
}

/** One thing that a dead server would stop, and what helps against it. */
export function WeaknessCard({ weakness, action, onGuide, onAside }: { weakness: Weakness; action?: ReactNode } & Pick<RowProps, "onGuide" | "onAside">) {
  const put = weakness.items.every(({ aside }) => aside !== null);
  return (
    <section className={`border-t border-line py-5 ${put ? "opacity-70" : ""}`}>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 flex-[1_1_20rem]">
          <div className="flex flex-wrap items-center gap-3">
            <h3 className="font-semibold text-ink">{weakness.title}</h3>
            <DangerTag danger={weakness.danger} />
          </div>
          <p className="mt-1 text-sm text-muted">{weakness.detail}</p>
          <p className="mt-1 text-sm text-ink">
            <span className="font-medium">What helps:</span> {weakness.helps}
          </p>
        </div>
        {!put && action}
      </div>
      <ul className="mt-2">
        {weakness.items.map((item) => (
          <Row key={item.key} item={item} onGuide={onGuide} onAside={onAside} />
        ))}
      </ul>
    </section>
  );
}
