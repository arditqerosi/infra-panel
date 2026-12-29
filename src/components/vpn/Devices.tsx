import { useCallback, useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { IBackend, useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button } from "@/components/Button";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Form } from "@/components/Form";
import { Loading } from "@/components/Loading";
import { Tag } from "@/components/Tag";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { useAction } from "@/lib/useAction";
import type { GatewayState, VpnDevice, VpnGateway } from "@/types";

const ENDS_SOON = 14 * 24 * 60 * 60 * 1000;

function Now({ device, state }: { device: VpnDevice; state: GatewayState | null }) {
  if (device.removing) return <Tag tone="bad">Not removed yet</Tag>;
  if (!state?.connected) return <span className="text-muted">Not known</span>;
  const found = state.connected.find(({ device_id }) => device_id === device.id);
  return found ? <Tag tone="fine">Connected</Tag> : <span className="text-muted">Not connected</span>;
}

function ValidUntil({ device }: { device: VpnDevice }) {
  const left = new Date(device.expires_at).getTime() - Date.now();
  return (
    <span className="inline-flex flex-wrap items-center gap-2">
      {new Date(device.expires_at).toLocaleDateString()}
      {left <= 0 ? <Tag tone="bad">Ended</Tag> : left < ENDS_SOON && <Tag tone="warn">Ends soon</Tag>}
    </span>
  );
}

function AddDevice({ gateway, onAdded, onClose }: { gateway: VpnGateway; onAdded: () => void; onClose: () => void }) {
  const vpnService = useService(VpnService);
  const { busy, error, run } = useAction();
  const [name, setName] = useState("");
  const add = () =>
    run(async () => {
      if (await vpnService.addDevice(gateway.id, name)) onAdded();
    });
  return (
    <Modal title="Add a device" onClose={onClose}>
      <Form className="flex flex-col gap-4 text-sm text-ink" onSubmit={add} error={error}>
        <TextField label="Name" value={name} onChange={setName} placeholder="Work laptop" hint="So that you know later which one to remove" required />
        <Notice kind="warning">
          The file is like a password. Never put it in Git, chat or mail. The app keeps no copy: if it is lost, remove the device and add it again.
        </Notice>
        <p className="text-muted">One file for one device. If two people share one, they throw each other out, and you cannot remove only one of them.</p>
        <Button type="submit" className="self-end" loading={busy} disabled={!name.trim()}>
          Save the .ovpn file
        </Button>
      </Form>
    </Modal>
  );
}

/** Who may connect to a gateway. */
export function Devices({ gateway, state }: { gateway: VpnGateway; state: GatewayState | null }) {
  const backend = useService(IBackend);
  const navigate = useNavigate();
  const vpnService = useService(VpnService);
  const { busy, error, run } = useAction();
  const [devices, setDevices] = useState<VpnDevice[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<VpnDevice | null>(null);

  const load = useCallback(() => {
    vpnService.listDevices(gateway.id).then(setDevices).catch((e) => setLoadError(String(e)));
  }, [gateway.id]);

  useEffect(() => {
    const unlisten = backend.listen<string>("vpn-devices", ({ payload }) => payload === gateway.id && load());
    unlisten.then(load);
    return () => {
      unlisten.then((stop) => stop());
    };
  }, [gateway.id, load]);

  const remove = (device: VpnDevice) => run(() => vpnService.removeDevice(device.id)).then(load);
  const stuck = devices?.filter((device) => device.removing) ?? [];

  return (
    <section>
      <SectionTitle
        right={
          <div className="flex flex-wrap gap-2">
            <Button size="sm" variant="secondary" onClick={() => navigate(`/vpn/connect?gateway=${gateway.id}&back=${encodeURIComponent(`/servers/${gateway.server_id}?tab=vpn`)}`)}>
              Connect this computer
            </Button>
            <Button size="sm" onClick={() => setAdding(true)}>
              Add a device
            </Button>
          </div>
        }
      >
        {devices ? `${devices.length} device${devices.length === 1 ? "" : "s"}` : "Devices"}
      </SectionTitle>
      <div className="flex flex-col gap-4">
        {loadError && <Notice kind="error">{loadError}</Notice>}
        {stuck.length > 0 && (
          <Notice kind="error">
            {stuck.map(({ name }) => name).join(", ")} can still connect: {gateway.name} has not confirmed the removal. The app tries again every 5 minutes while it is open.
          </Notice>
        )}
        {error && <Notice kind="error">{error}</Notice>}
        {!devices && !loadError && <Loading />}
        {devices?.length === 0 && <p className="text-sm text-muted">Nobody can connect yet. Add your laptop or phone first.</p>}
        {devices && devices.length > 0 && (
          <div className="overflow-x-auto">
            <table className="w-full">
              <thead>
                <tr>
                  {["Device", "Address", "Now", "Valid until", ""].map((name) => (
                    <th key={name} className={th}>
                      {name}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {devices.map((device) => (
                  <tr key={device.id} className="border-t border-line">
                    <td className={`${td} break-words font-semibold`}>{device.name}</td>
                    <td className={`${td} font-mono text-xs`}>{device.address}</td>
                    <td className={td}>
                      <Now device={device} state={state} />
                    </td>
                    <td className={td}>
                      <ValidUntil device={device} />
                    </td>
                    <td className={td}>
                      <div className="flex flex-wrap justify-end gap-2">
                        {device.removing ? (
                          <Button size="sm" loading={busy} onClick={() => remove(device)}>
                            Try again
                          </Button>
                        ) : (
                          <>
                            <Button size="sm" variant="secondary" disabled={busy} onClick={() => run(async () => void (await vpnService.renewDevice(device.id))).then(load)}>
                              Renew
                            </Button>
                            <Button size="sm" variant="danger" disabled={busy} onClick={() => setRemoving(device)}>
                              Remove
                            </Button>
                          </>
                        )}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        <p className="text-xs text-muted">Renew makes a new file. The old one keeps working until its last day. For a lost or stolen device, use Remove.</p>
      </div>
      {adding && (
        <AddDevice
          gateway={gateway}
          onClose={() => setAdding(false)}
          onAdded={() => {
            setAdding(false);
            load();
          }}
        />
      )}
      <ConfirmModal
        open={!!removing}
        danger
        title={`Remove ${removing?.name ?? ""}?`}
        message="It is cut off at once, and its file never works again. Other devices are not affected. This cannot be undone: to use the device again, add it as a new one."
        confirmText="Remove"
        onConfirm={() => {
          if (removing) remove(removing);
          setRemoving(null);
        }}
        onCancel={() => setRemoving(null)}
      />
    </section>
  );
}
