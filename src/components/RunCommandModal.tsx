import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "@/api";
import { Button } from "@/components/Button";
import { codeColors } from "@/components/CodeArea";
import { Modal } from "@/components/infra/Modal";
import { StatusBadge } from "@/components/infra/bits";
import type { CommandOutput, SavedCommand } from "@/types";

/** A command that prints without end must not fill the memory. */
const MAX_TEXT = 200_000;

interface Props {
  saved: SavedCommand;
  serverName: string;
  /** Shows the command first and waits for "Run". */
  ask: boolean;
  onClose: () => void;
}

export function RunCommandModal({ saved, serverName, ask, onClose }: Props) {
  const [run, setRun] = useState<string | null>(() => (ask ? null : crypto.randomUUID()));
  const [text, setText] = useState("");
  const [end, setEnd] = useState<CommandOutput | null>(null);
  const output = useRef<HTMLPreElement>(null);

  useEffect(() => {
    if (!run) return;
    let closed = false;
    setText("");
    setEnd(null);
    const unlisten = listen<CommandOutput>(`command-output-${run}`, ({ payload }) => {
      if (payload.text) setText((old) => (old + payload.text.replace(/\r/g, "")).slice(-MAX_TEXT));
      if (payload.done) setEnd(payload);
    });
    // Only once somebody listens, or the first lines are lost.
    unlisten.then(() => {
      if (closed) return;
      api
        .runSavedCommand(saved.id, run)
        .catch((e) => setEnd({ text: "", done: true, status: null, error: String(e) }));
    });
    return () => {
      closed = true;
      unlisten.then((stop) => stop());
      api.logsStop(run).catch(() => {});
    };
  }, [run, saved.id]);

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
            <Button variant="danger" size="sm" onClick={() => api.logsStop(run)}>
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
