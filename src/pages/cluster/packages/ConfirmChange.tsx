import { useState } from "react";
import { Button } from "@/components";
import { Form } from "@/components/Form";
import { TextField } from "@/components/TextField";
import { useAction } from "@/lib/useAction";
import type { PackagePreview } from "@/types";

interface Props {
  name: string;
  /** Asks for the name of the package. */
  asksName: boolean;
  preview?: PackagePreview;
  submitText: string;
  danger?: boolean;
  /** Also asks why. */
  asksWhy?: boolean;
  onConfirm: (answer: { why: string; confirmed: string; overwrite: boolean }) => Promise<void>;
}

/** The last step of every change to a package. */
export function ConfirmChange({ name, asksName, preview, submitText, danger = false, asksWhy = false, onConfirm }: Props) {
  const { busy, error, run } = useAction();
  const [why, setWhy] = useState("");
  const [confirmed, setConfirmed] = useState("");
  const [overwrite, setOverwrite] = useState(false);
  const stopped = preview?.changes.some((one) => one.foreign) ?? false;
  const conflicts = preview?.changes.some((one) => one.conflict) ?? false;
  const canOverwrite = conflicts || (preview?.blocks_going_back.length ?? 0) > 0;
  if (stopped) return null;
  return (
    <Form className="max-w-xl space-y-4" error={error} onSubmit={() => run(() => onConfirm({ why, confirmed, overwrite }))}>
      {canOverwrite && (
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm text-ink">What others changed:</span>
          <Button size="sm" variant="secondary" active={!overwrite} aria-pressed={!overwrite} onClick={() => setOverwrite(false)}>
            Leave it
          </Button>
          <Button size="sm" variant="secondary" active={overwrite} aria-pressed={overwrite} onClick={() => setOverwrite(true)}>
            Overwrite it
          </Button>
        </div>
      )}
      {asksWhy && (
        <TextField
          label="Why"
          note="optional"
          value={why}
          onChange={setWhy}
          hint="Kept in the cluster with this version. Your colleagues see it, so no passwords."
        />
      )}
      {asksName && <TextField label={`Type ${name} to confirm`} value={confirmed} onChange={setConfirmed} />}
      <Button
        type="submit"
        variant={danger ? "danger" : "primary"}
        loading={busy}
        disabled={(asksName && confirmed !== name) || (conflicts && !overwrite)}
      >
        {busy ? "Helm works on it…" : submitText}
      </Button>
      {busy && (
        <p className="text-sm text-muted">
          This can take 10 minutes or more, and as long again when it has to go back. You can leave this page: Helm goes on, and the package
          shows the result.
        </p>
      )}
    </Form>
  );
}
