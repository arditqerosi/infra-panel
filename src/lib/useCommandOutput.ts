import { useEffect, useState } from "react";
import { IBackend, useService } from "@/di";
import { SessionService } from "@/services/session.service";
import type { CommandOutput } from "@/types";

/** A command that prints without end must not fill the memory. */
const MAX_TEXT = 200_000;

/**
 * Starts a command and collects what it prints. `run` is the id of the run; null = not started.
 * It is stopped when the component goes away. `start` must be stable (useCallback).
 */
export function useCommandOutput(run: string | null, start: (run: string) => Promise<void>) {
  const backend = useService(IBackend);
  const sessionService = useService(SessionService);
  const [text, setText] = useState("");
  const [end, setEnd] = useState<CommandOutput | null>(null);

  useEffect(() => {
    if (!run) return;
    let closed = false;
    setText("");
    setEnd(null);
    const unlisten = backend.listen<CommandOutput>(`command-output-${run}`, ({ payload }) => {
      if (payload.text) setText((old) => (old + payload.text.replace(/\r/g, "")).slice(-MAX_TEXT));
      if (payload.done) setEnd(payload);
    });
    // Only once somebody listens, or the first lines are lost.
    unlisten.then(() => {
      if (closed) return;
      start(run).catch((e) => setEnd({ text: "", done: true, status: null, error: String(e) }));
    });
    return () => {
      closed = true;
      unlisten.then((stop) => stop());
      sessionService.logsStop(run).catch(() => {});
    };
  }, [run, start]);

  return { text, end };
}
