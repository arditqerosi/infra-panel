import { useState } from "react";
import { useService } from "@/di";
import { EnvFilesService } from "@/services/env-files.service";
import { Button } from "@/components";
import { Form } from "@/components/Form";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import { isFilled } from "@/lib/envFiles";
import { useAction } from "@/lib/useAction";
import { useLoad } from "@/pages/cluster/config/useLoad";
import type { Cluster, EnvFile, EnvName, EnvPlaces } from "@/types";

interface Props {
  cluster: Cluster;
  file: EnvFile;
  name: EnvName;
  onClose: () => void;
  onSaved: () => void;
}

/** What is known of the old value elsewhere, and what is not. */
function placesText({ found, unread }: EnvPlaces, name: string): string {
  const notSeen = unread.length > 0 ? `\nThese files could not be looked at, or not completely: ${unread.join(", ")}.` : "";
  if (found.length === 0) return `The old value is in no other name of these files. Other folders and the apps themselves were not looked at.${notSeen}`;
  const list = found.map((place) => `${place.file}: ${place.name}`).join("\n");
  return `The old value of ${name} is also in these places. They are not changed with it:\n${list}\nOther folders and the apps themselves were not looked at.${notSeen}`;
}

function Replacing({ name, places, error }: { name: string; places: EnvPlaces | null; error: string | null }) {
  return (
    <>
      <Notice kind="warning">
        {`The old value is not kept. If ${name} is a password that a database already uses, or a key that data was encrypted with, a new value can lock the app out of its own data. Change it there too, or first.`}
      </Notice>
      {error && <Notice kind="error">{`Could not look for the old value in other places: ${error}`}</Notice>}
      {!error && <Notice>{places ? placesText(places, name) : "Looking for the old value in the other names…"}</Notice>}
    </>
  );
}

/** Gives a name its value: typed, or made by the app. */
export function SetValueModal({ cluster, file, name, onClose, onSaved }: Props) {
  const envFilesService = useService(EnvFilesService);
  const { busy, error, run } = useAction();
  const [value, setValue] = useState("");
  const [confirmed, setConfirmed] = useState("");
  const replace = isFilled(name);
  const places = useLoad<EnvPlaces | null>(
    async () => (replace ? envFilesService.places(cluster.id, file.name, name.name) : null),
    [cluster.id, file.name, name.name, replace],
  );
  // Afterwards nobody can find the old value in the other names any more.
  const looked = !replace || places.data !== null || places.error !== null;
  const asksName = replace && cluster.environment === "production";
  const sure = looked && (!asksName || confirmed === name.name);
  const mayStayEmpty = name.state === "missing" && name.may_be_empty;

  function save(next: string | null) {
    return run(async () => {
      await envFilesService.set(cluster.id, file, name.name, next, replace, confirmed);
      onSaved();
    });
  }

  return (
    <Modal title={`${replace ? "Replace" : "Set"} ${name.name}`} onClose={onClose}>
      <Form className="flex flex-col gap-4" error={error} onSubmit={() => save(value)}>
        <p className="text-sm text-muted">
          In <span className="font-mono text-ink break-all">{file.name}</span>
          {file.kind === "none" && ", which is made with this value"}.
        </p>
        {replace && <Replacing name={name.name} places={places.data} error={places.error} />}
        <TextField
          label="New value"
          note={mayStayEmpty ? "the template leaves it empty too" : undefined}
          type="password"
          mono
          value={value}
          onChange={setValue}
          hint="One line, saved exactly as it is here: quotes and spaces become part of it, and a line break in what you paste is left out."
        />
        {value !== value.trim() && <Notice kind="warning">It starts or ends with a space.</Notice>}
        {asksName && <TextField label={`Type ${name.name} to confirm`} mono value={confirmed} onChange={setConfirmed} />}
        <div className="flex flex-wrap gap-2">
          <Button type="submit" loading={busy} disabled={!sure || (value === "" && !mayStayEmpty)}>
            {replace ? "Replace" : "Save"}
          </Button>
          <Button type="button" variant="secondary" disabled={busy || !sure} onClick={() => save(null)}>
            Generate and save
          </Button>
          <Button type="button" variant="secondary" disabled={busy} onClick={onClose}>
            Cancel
          </Button>
        </div>
        <p className="text-xs text-muted">Generate makes 48 random characters, 0 to 9 and a to f, which are safe inside an address too.</p>
      </Form>
    </Modal>
  );
}
