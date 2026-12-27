import { useCallback, useState } from "react";
import { useService } from "@/di";
import { CommandService } from "@/services/command.service";
import { SessionService } from "@/services/session.service";
import { Form } from "@/components/Form";
import { Button } from "@/components/Button";
import { codeColors } from "@/components/CodeArea";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { StatusBadge } from "@/components/infra/bits";
import { useCommandOutput } from "@/lib/useCommandOutput";
import type { Server } from "@/types";

function ServerRun({ server, command, run }: { server: Server; command: string; run: string }) {
  const commandService = useService(CommandService);
  const sessionService = useService(SessionService);
  const start = useCallback((session: string) => commandService.runCommand(server.id, command, session), [server.id, command]);
  const { text, end } = useCommandOutput(run, start);
  return (
    <section>
      <div className="mb-1.5 flex flex-wrap items-center gap-3">
        <h4 className="font-semibold text-ink">{server.name}</h4>
        <StatusBadge status={!end ? "running" : end.error ? "failed" : "success"} />
        {end?.error && <span className="text-sm text-badink">{end.error}</span>}
        {!end && (
          <Button variant="danger" size="sm" className="ml-auto" onClick={() => sessionService.logsStop(run)}>
            Stop
          </Button>
        )}
      </div>
      <pre className="max-h-60 overflow-auto rounded-2xl p-4 font-mono text-xs leading-5 whitespace-pre-wrap" style={codeColors}>
        {text || (end ? "No output." : " ")}
      </pre>
    </section>
  );
}

/** One command on several servers at the same time. */
export function RunOnServersModal({ servers, onClose }: { servers: Server[]; onClose: () => void }) {
  const [chosen, setChosen] = useState<string[]>([]);
  const [command, setCommand] = useState("");
  /** What runs now: each server has an id of its own, so that one can be stopped alone. */
  const [runs, setRuns] = useState<{ command: string; servers: { server: Server; run: string }[] } | null>(null);

  const toggle = (id: string) => setChosen((old) => (old.includes(id) ? old.filter((other) => other !== id) : [...old, id]));
  const count = chosen.length === 1 ? "1 server" : `${chosen.length} servers`;

  return (
    <Modal title="Run on several servers" onClose={onClose} wide>
      <Form
        className="flex flex-col gap-4"
        onSubmit={() => {
          setRuns({
            command,
            servers: servers.filter((s) => chosen.includes(s.id)).map((server) => ({ server, run: crypto.randomUUID() })),
          });
        }}
      >
        <div className="flex flex-wrap gap-2">
          {servers.map((server) => (
            <Button
              key={server.id}
              size="sm"
              variant="secondary"
              active={chosen.includes(server.id)}
              aria-pressed={chosen.includes(server.id)}
              onClick={() => toggle(server.id)}
            >
              {server.name}
            </Button>
          ))}
          <Button size="sm" variant="ghost" onClick={() => setChosen(chosen.length === servers.length ? [] : servers.map((s) => s.id))}>
            {chosen.length === servers.length ? "None" : "All"}
          </Button>
        </div>
        <TextField
          label="Command"
          mono
          rows={3}
          value={command}
          onChange={setCommand}
          placeholder="uptime"
          hint="It is kept in the audit log: do not put a password in it. Closing this window stops what still runs."
          required
        />
        <Button type="submit" className="self-end" disabled={chosen.length === 0 || !command.trim()}>
          Run on {count}
        </Button>
      </Form>
      {runs && (
        <div className="mt-6 flex flex-col gap-5">
          {runs.servers.map(({ server, run }) => (
            <ServerRun key={run} server={server} command={runs.command} run={run} />
          ))}
        </div>
      )}
    </Modal>
  );
}
