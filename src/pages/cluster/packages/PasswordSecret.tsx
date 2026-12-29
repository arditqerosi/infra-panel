import { useState } from "react";
import { useService } from "@/di";
import { PackagesService } from "@/services/packages.service";
import { Button } from "@/components";
import { CommandBlock } from "@/components/CommandBlock";
import { Form } from "@/components/Form";
import { TextField } from "@/components/TextField";
import { asYaml } from "@/lib/chartSettings";
import { useAction } from "@/lib/useAction";

interface Props {
  clusterId: string;
  namespace: string;
  name: string;
  /** Settings of the chart that take the name of a Secret. */
  places: string[];
}

/** Keeps a password out of the settings, for a chart that can read it from a Secret. */
export function PasswordSecret({ clusterId, namespace, name, places }: Props) {
  const packagesService = useService(PackagesService);
  const { busy, error, run } = useAction();
  const [open, setOpen] = useState(false);
  const [secret, setSecret] = useState(`${name}-passwords`);
  const [key, setKey] = useState("password");
  const [value, setValue] = useState("");
  const [made, setMade] = useState(false);

  if (made) {
    return (
      <div className="flex flex-col gap-2">
        <p className="text-sm text-ink">
          The Secret {secret} is there. Put this into the settings where it belongs, and take the password out of them:
        </p>
        <CommandBlock>{places.map((place) => asYaml(place, secret)).join("\n# or\n")}</CommandBlock>
      </div>
    );
  }
  if (!open) {
    return (
      <div className="flex flex-wrap items-center gap-3">
        <p className="text-sm text-muted">
          This chart can read passwords from a Secret ({places.join(", ")}). Then they are not in the settings.
        </p>
        <Button size="sm" variant="secondary" disabled={!namespace || !name} onClick={() => setOpen(true)}>
          Put a password into a Secret
        </Button>
      </div>
    );
  }
  return (
    <Form
      className="max-w-xl space-y-4"
      error={error}
      submitText="Create the Secret"
      busy={busy}
      onCancel={() => setOpen(false)}
      onSubmit={() =>
        run(async () => {
          await packagesService.createPasswordSecret(clusterId, namespace, secret, { [key]: value });
          setValue("");
          setMade(true);
        })
      }
    >
      <TextField label="Name of the Secret" required mono value={secret} onChange={setSecret} hint={`It is created in ${namespace} now.`} />
      <TextField
        label="Key"
        required
        mono
        value={key}
        onChange={setKey}
        hint="The default settings below say which key the chart looks for."
      />
      <TextField label="Password" required type="password" value={value} onChange={setValue} />
    </Form>
  );
}
