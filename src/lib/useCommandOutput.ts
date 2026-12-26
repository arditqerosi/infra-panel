import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "@/api";
import type { CommandOutput } from "@/types";

/** A command that prints without end must not fill the memory. */
const MAX_TEXT = 200_000;

/**
 * Starts a command and collects what it prints. `run` is the id of the run; null = not started.
 * It is stopped when the component goes away. `start` must be stable (useCallback).
 */
export function useCommandOutput(run: string | null, start: (run: string) => Promise<void>) {
  const [text, setText] = useState("");
  const [end, setEnd] = useState<CommandOutput | null>(null);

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
      start(run).catch((e) => setEnd({ text: "", done: true, status: null, error: String(e) }));
    });
    return () => {
      closed = true;
      unlisten.then((stop) => stop());
      api.logsStop(run).catch(() => {});
    };
  }, [run, start]);

  return { text, end };
}
