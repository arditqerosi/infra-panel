import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ServerUpkeepService } from "@/services/server-upkeep.service";
import { Button } from "@/components/Button";
import { Spinner } from "@/components/Spinner";
import { StaysDown } from "@/components/StaysDown";
import { Modal } from "@/components/infra/Modal";
import { Notice, td } from "@/components/infra/bits";
import type { UpdatesPlan } from "@/types";

interface Props {
  serverId: string;
  serverName: string;
  onClose: () => void;
  onStarted: () => void;
}

function Packages({ packages }: { packages: UpdatesPlan["packages"] }) {
  const security = packages.filter((p) => p.security).length;
  return (
    <details>
      <summary className="cursor-pointer text-sm font-medium text-ink">
        {packages.length} {packages.length === 1 ? "package" : "packages"}
        {security > 0 && `, ${security} with security fixes`}
      </summary>
      <div className="mt-2 max-h-60 overflow-auto">
        <table className="w-full">
          <tbody>
            {packages.map((p) => (
              <tr key={p.name} className="border-t border-line">
                <td className={`${td} break-all`}>{p.name}</td>
                <td className={`${td} break-all font-mono text-xs text-muted`}>{p.from ? `${p.from} → ${p.to}` : `new, ${p.to}`}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </details>
  );
}

/** What will be installed and what that touches, before anything happens. */
export function InstallUpdatesModal({ serverId, serverName, onClose, onStarted }: Props) {
  const serverUpkeepService = useService(ServerUpkeepService);
  const [plan, setPlan] = useState<UpdatesPlan | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    serverUpkeepService.planUpdates(serverId).then(setPlan).catch((e) => setError(String(e)));
  }, [serverId]);

  async function install() {
    setBusy(true);
    setError(null);
    try {
      await serverUpkeepService.installUpdates(serverId);
      onStarted();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  const nothing = plan && plan.packages.length === 0 && plan.half_installed.length === 0;

  return (
    <Modal title={`Install updates · ${serverName}`} onClose={onClose}>
      <div className="flex flex-col gap-4 text-sm text-ink">
        {!plan && !error && (
          <div className="flex items-center gap-3 text-muted">
            <Spinner /> Asking for the newest updates…
          </div>
        )}
        {error && <Notice kind="error">{error}</Notice>}
        {plan && (
          <>
            {plan.refused && <Notice kind="error">{plan.refused}</Notice>}
            {plan.no_space && <Notice kind="error">{`There is too little free space:\n${plan.no_space}`}</Notice>}
            {plan.warning && <Notice kind="warning">{`Not every package source answered, so updates may be missing:\n${plan.warning}`}</Notice>}
            {plan.waits_for && (
              <Notice kind="warning">Packages are being installed on this server now, by {plan.waits_for}. The app waits up to 10 minutes for that to end.</Notice>
            )}
            {plan.half_installed.length > 0 && (
              <Notice kind="warning">{`An earlier installation stopped halfway. It is finished first: ${plan.half_installed.join(", ")}`}</Notice>
            )}
            {nothing ? <p>There is nothing to install.</p> : <Packages packages={plan.packages} />}
            {plan.held_back.length > 0 && (
              <p className="text-muted">
                Held back: {plan.held_back.join(", ")}. The system rolls them out later, somebody holds them, or another package would have to be removed for them. The
                app never removes one.
              </p>
            )}
            {!nothing && (
              <>
                {plan.docker && (
                  <>
                    <Notice kind="warning">Docker itself is among the updates: its containers stop for a short time.</Notice>
                    <StaysDown docker={plan.docker} reboot={false} />
                  </>
                )}
                <p>
                  Services on the server may restart for a short time. Changed configuration files stay as they are. Make a backup first: updates cannot be taken
                  back.
                </p>
              </>
            )}
          </>
        )}
        <div className="flex justify-end gap-3">
          <Button variant="secondary" onClick={onClose}>
            {nothing ? "Close" : "Cancel"}
          </Button>
          {plan && !nothing && (
            <Button loading={busy} disabled={!!plan.refused || !!plan.no_space} onClick={install}>
              Install updates
            </Button>
          )}
        </div>
      </div>
    </Modal>
  );
}
