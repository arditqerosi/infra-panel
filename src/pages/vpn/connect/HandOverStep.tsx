import { useState } from "react";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Form } from "@/components/Form";
import { Select } from "@/components/Select";
import { TextField } from "@/components/TextField";
import { Notice } from "@/components/infra/bits";
import { useAction } from "@/lib/useAction";
import { PROGRAMS } from "@/lib/vpnPrograms";
import type { VpnClient, VpnDevice, VpnGateway, VpnProgram } from "@/types";

interface Props {
  gateway: VpnGateway;
  /** Those that can connect, at least one. */
  clients: VpnClient[];
  devices: VpnDevice[];
  computer: string;
  onAdded: (device: VpnDevice, program: VpnProgram) => void;
  onLater: () => void;
}

/** Adds this computer as a device, and gives its file to the program that connects. */
export function HandOverStep({ gateway, clients, devices, computer, onAdded, onLater }: Props) {
  const vpnService = useService(VpnService);
  const { busy, error, run } = useAction();
  const opening = useAction();
  const [name, setName] = useState(computer);
  const [chosen, setChosen] = useState<string>(clients[0].program);
  const { program, takes_file } = clients.find((client) => client.program === chosen) ?? clients[0];
  const app = PROGRAMS[program].name;
  /** Tried before, perhaps: a second device with the same name could not be told apart. */
  const known = devices.find((device) => device.name === name.trim());
  const handOver = () =>
    run(async () => {
      if (known) {
        if (takes_file) await vpnService.handOverFile(known.id, program);
        else if (!(await vpnService.renewDevice(known.id))) return;
        return onAdded(known, program);
      }
      const device = takes_file ? await vpnService.connectHere(gateway.id, name, program) : await vpnService.addDevice(gateway.id, name);
      if (device) onAdded(device, program);
    });

  return (
    <Card className="p-6">
      <Form className="flex flex-col gap-5 text-sm text-ink" onSubmit={handOver} error={error}>
        {clients.length > 1 && (
          <Select label="Program" value={program} onChange={setChosen} options={clients.map((client) => ({ value: client.program, label: PROGRAMS[client.program].name }))} />
        )}
        <TextField label="Name of this computer" value={name} onChange={setName} placeholder="Work laptop" hint="So that you know later which device to remove" required />
        {known && <Notice kind="warning">“{known.name}” is a device of this gateway already, and gets a new file. If that is another computer, choose another name.</Notice>}
        {takes_file ? (
          <>
            {program === "connect" && (
              <div className="flex flex-col items-start gap-3">
                <Notice>If {app} is new on this computer, open it once first. It may ask you to accept its terms, and takes no file before that.</Notice>
                {opening.error && <Notice kind="error">{opening.error}</Notice>}
                <Button variant="secondary" loading={opening.busy} onClick={() => opening.run(() => vpnService.openProgram(program))}>
                  Open {app}
                </Button>
              </div>
            )}
            <p className="text-muted">The app makes a key for this computer and gives it to {app}. The app deletes its own copy of the file as soon as you are connected, after ten minutes, and when you close the app.</p>
          </>
        ) : (
          <Notice kind="warning">You choose where the file is saved. It is like a password: never put it in Git, chat or mail, and delete it once {app} has it.</Notice>
        )}
        <div className="flex flex-wrap gap-3">
          <Button type="submit" loading={busy} disabled={!name.trim()}>
            {takes_file ? `Give the file to ${app}` : "Save the .ovpn file"}
          </Button>
          <Button variant="secondary" disabled={busy} onClick={onLater}>
            Do this later
          </Button>
        </div>
      </Form>
    </Card>
  );
}
