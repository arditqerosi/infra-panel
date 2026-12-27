import { useCallback, useEffect, useRef, useState } from "react";
import { useService } from "@/di";
import { CommandService } from "@/services/command.service";
import { SessionService } from "@/services/session.service";
import { Button } from "@/components/Button";
import { codeColors } from "@/components/CodeArea";
import { Modal } from "@/components/infra/Modal";
import { StatusBadge } from "@/components/infra/bits";
import { useCommandOutput } from "@/lib/useCommandOutput";
import type { SavedCommand } from "@/types";

interface Props {
  saved: SavedCommand;
  serverName: string;
  /** Shows the command first and waits for "Run". */
  ask: boolean;
  onClose: () => void;
}

export function RunCommandModal({ saved, serverName, ask, onClose }: Props) {
  const commandService = useService(CommandService);
  const sessionService = useService(SessionService);
  const [run, setRun] = useState<string | null>(() => (ask ? null : crypto.randomUUID()));
  const start = useCallback((session: string) => commandService.runSavedCommand(saved.id, session), [saved.id]);
  const { text, end } = useCommandOutput(run, start);
  const output = useRef<HTMLPreElement>(null);

  useEffect(() => {
    if (output.current) output.current.scrollTop = output.current.scrollHeight;
  }, [text]);

  return (
    <Modal title={`${saved.name} · ${serverName}`} onClose={onClose} wide={!!run}>
      <div className="flex flex-col gap-4">
        <code className="block rounded-2xl bg-well px-4 py-3 font-mono text-xs text-ink whitespace-pre-wrap break-all">
          {saved.command}
        </code>
        {run && (
          <pre
            ref={output}
            className="h-80 overflow-auto rounded-2xl p-4 font-mono text-xs leading-5 whitespace-pre-wrap"
            style={codeColors}
          >
            {text || (end ? "No output." : "")}
          </pre>
        )}
        <div className="flex items-center justify-between gap-3">
          {run ? <StatusBadge status={!end ? "running" : end.error ? "failed" : "success"} /> : <span />}
          {end?.error && <span className="flex-1 text-sm text-badink">{end.error}</span>}
          {run && !end ? (
            <Button variant="danger" size="sm" onClick={() => sessionService.logsStop(run)}>
              Stop
            </Button>
          ) : (
            <Button autoFocus size="sm" onClick={() => setRun(crypto.randomUUID())}>
              {run ? "Run again" : `Run on ${serverName}`}
            </Button>
          )}
        </div>
      </div>
    </Modal>
  );
}
