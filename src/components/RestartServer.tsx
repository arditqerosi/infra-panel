import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ServerUpkeepService } from "@/services/server-upkeep.service";
import { Form } from "@/components/Form";
import { Button } from "@/components/Button";
import { Spinner } from "@/components/Spinner";
import { StaysDown } from "@/components/StaysDown";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { Notice, StatusBadge } from "@/components/infra/bits";
import { useServerRun } from "@/lib/useServerRun";
import type { RestartPlan, RestartRun } from "@/types";

function GoesOffline({ plan }: { plan: RestartPlan }) {
  const containers = plan.docker?.running ?? [];
  return (
    <div>
      <p>For some minutes this goes offline:</p>
      <ul className="mt-1 list-disc pl-5">
        <li>every website and program on the server, and open connections to it</li>
        {containers.length > 0 && (
          <li className="break-words">
            {containers.length} {containers.length === 1 ? "container" : "containers"}: {containers.map((c) => c.name).join(", ")}
          </li>
        )}
        {plan.servers_behind.length > 0 && (
          <li>the app's way to the servers behind it, because it is their jump server: {plan.servers_behind.join(", ")}</li>
        )}
        {plan.clusters_behind.length > 0 && <li>the app's way to the clusters that it reaches through it: {plan.clusters_behind.join(", ")}</li>}
      </ul>
    </div>
  );
}

function Ask({ serverId, serverName, onStarted }: { serverId: string; serverName: string; onStarted: () => void }) {
  const serverUpkeepService = useService(ServerUpkeepService);
  const [plan, setPlan] = useState<RestartPlan | null>(null);
  const [typed, setTyped] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    serverUpkeepService.planRestart(serverId).then(setPlan).catch((e) => setError(String(e)));
  }, [serverId]);

  async function restart() {
    setBusy(true);
    setError(null);
    try {
      await serverUpkeepService.restartServer(serverId, typed);
      onStarted();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  return (
    <Form
      className="flex flex-col gap-4 text-sm text-ink"
      onSubmit={() => {
        restart();
      }}
    >
      {!plan && !error && (
        <div className="flex items-center gap-3 text-muted">
          <Spinner /> Looking at what runs on the server…
        </div>
      )}
      {error && <Notice kind="error">{error}</Notice>}
      {plan?.refused && <Notice kind="error">{plan.refused}</Notice>}
      {plan && !plan.refused && (
        <>
          <GoesOffline plan={plan} />
          {plan.docker && <StaysDown docker={plan.docker} reboot />}
          <p>If the server does not come back, the app cannot help: only the console of its provider can. Make sure that you can get in there.</p>
          <TextField label={`Type ${serverName} to confirm`} value={typed} onChange={setTyped} placeholder={serverName} />
          <Button type="submit" variant="danger" className="self-end" loading={busy} disabled={typed.trim() !== serverName.trim()}>
            Restart server
          </Button>
        </>
      )}
    </Form>
  );
}

function Progress({ run }: { run: RestartRun }) {
  const { back, missing } = run.containers;
  return (
    <div className="flex flex-col gap-4 text-sm text-ink">
      <StatusBadge status={run.status} />
      {run.status === "running" ? (
        <>
          <div className="flex items-center gap-3">
            <Spinner /> {run.text}…
          </div>
          <p className="text-muted">You can close this window. The app keeps waiting, and notifies you when the server is back or stays away.</p>
        </>
      ) : (
        <Notice kind={run.status === "failed" ? "error" : missing.length > 0 ? "warning" : "info"}>{run.text}</Notice>
      )}
      {missing.length > 0 && (
        <div>
          <h4 className="font-semibold">Do not run</h4>
          <ul className="list-disc pl-5">
            {missing.map((container) => (
              <li key={container.name}>
                {container.name}: {container.why}
              </li>
            ))}
          </ul>
        </div>
      )}
      {back.length > 0 && (
        <div>
          <h4 className="font-semibold">Run again</h4>
          <p className="break-words">{back.join(", ")}</p>
        </div>
      )}
    </div>
  );
}

function RestartModal({ serverId, serverName, onClose }: { serverId: string; serverName: string; onClose: () => void }) {
  const serverUpkeepService = useService(ServerUpkeepService);
  const [run, reload] = useServerRun<RestartRun>("server-restart", serverId, serverUpkeepService.restartRun);
  /** An earlier restart that ended is not what this was opened for. */
  const [started, setStarted] = useState(false);
  const show = run && (started || run.status === "running");

  useEffect(() => {
    if (run?.status === "running") setStarted(true);
  }, [run]);

  return (
    <Modal title={`Restart server · ${serverName}`} onClose={onClose}>
      {show ? (
        <Progress run={run} />
      ) : (
        <Ask
          serverId={serverId}
          serverName={serverName}
          onStarted={() => {
            setStarted(true);
            reload();
          }}
        />
      )}
    </Modal>
  );
}

export function RestartServerButton({ serverId, serverName, size }: { serverId: string; serverName: string; size?: "sm" }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button variant="secondary" size={size} onClick={() => setOpen(true)}>
        Restart server
      </Button>
      {open && <RestartModal serverId={serverId} serverName={serverName} onClose={() => setOpen(false)} />}
    </>
  );
}
