import { useState } from "react";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button } from "@/components/Button";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Notice } from "@/components/infra/bits";
import { useAction } from "@/lib/useAction";
import type { VpnGateway } from "@/types";

interface Props {
  gateway: VpnGateway;
  /** Also offers to delete only the record, for a server that is lost. */
  mayForget?: boolean;
  onChanged: () => void;
}

export function RemoveGateway({ gateway, mayForget = false, onChanged }: Props) {
  const vpnService = useService(VpnService);
  const { busy, error, run } = useAction();
  const [asking, setAsking] = useState<"remove" | "forget" | null>(null);
  const forget = asking === "forget";
  return (
    <div className="flex flex-col gap-3">
      {error && <Notice kind="error">{error}</Notice>}
      <div className="flex flex-wrap gap-2">
        <Button variant="danger" loading={busy} onClick={() => setAsking("remove")}>
          Remove the gateway
        </Button>
        {mayForget && (
          <Button variant="secondary" disabled={busy} onClick={() => setAsking("forget")}>
            The server is lost: forget it
          </Button>
        )}
      </div>
      <ConfirmModal
        open={asking !== null}
        danger
        title={forget ? `Forget the gateway on ${gateway.name}?` : `Remove the gateway from ${gateway.name}?`}
        message={
          forget
            ? "Deletes the gateway, its devices, its list of private domains and its signing key from this computer only. If the server still runs, its devices can go on connecting, and this app can no longer remove them. This cannot be undone."
            : "All devices are cut off, and their files never work again. The signing key is deleted from this computer. This cannot be undone. Websites and SSH of the server are not touched, and the packages openvpn and nftables stay."
        }
        confirmText={forget ? "Forget it" : "Remove"}
        onConfirm={() => {
          setAsking(null);
          run(() => vpnService.removeGateway(gateway.id, forget)).then(onChanged);
        }}
        onCancel={() => setAsking(null)}
      />
    </div>
  );
}
