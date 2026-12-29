import { useState } from "react";
import { useService } from "@/di";
import { PackagesService } from "@/services/packages.service";
import { Button } from "@/components";
import { Form } from "@/components/Form";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { useAction } from "@/lib/useAction";

export function SavePackagesModal({ clusterId, onClose }: { clusterId: string; onClose: () => void }) {
  const packagesService = useService(PackagesService);
  const { busy, error, run } = useAction();
  const [locked, setLocked] = useState(true);
  const [passphrase, setPassphrase] = useState("");
  const [again, setAgain] = useState("");
  const differs = locked && again !== "" && again !== passphrase;
  return (
    <Modal title="Save all packages to a file" onClose={onClose}>
      <Form
        className="space-y-4"
        error={error ?? (differs ? "The two passphrases differ" : null)}
        submitText="Save"
        busy={busy}
        onSubmit={() =>
          run(async () => {
            if (locked && passphrase !== again) throw "The two passphrases differ";
            if (await packagesService.saveAll(clusterId, locked ? passphrase : null)) onClose();
          })
        }
      >
        <p className="text-sm text-muted">
          The file has every package with its version, source and settings, so that you can install them again on another cluster. What is
          in volumes and databases is not in it.
        </p>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="secondary" active={locked} aria-pressed={locked} onClick={() => setLocked(true)}>
            Locked, with passwords
          </Button>
          <Button size="sm" variant="secondary" active={!locked} aria-pressed={!locked} onClick={() => setLocked(false)}>
            Readable, without passwords
          </Button>
        </div>
        {locked ? (
          <>
            <TextField
              label="Passphrase"
              type="password"
              required
              value={passphrase}
              onChange={setPassphrase}
              hint="Nobody can open the file without it, and it is not saved anywhere."
            />
            <TextField label="Passphrase again" type="password" required value={again} onChange={setAgain} />
          </>
        ) : (
          <p className="text-sm text-muted">
            What looks like a password is left out. One with an unusual name can be missed, so look into the file before you share it.
          </p>
        )}
      </Form>
    </Modal>
  );
}
