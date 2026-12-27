import { useState, useRef, useEffect } from "react";
import { useService } from "@/di";
import { SessionService } from "@/services/session.service";
import { Button } from "@/components/Button";

interface Props {
  serverId: string;
}

interface HistoryEntry {
  command: string;
  output: string;
  success: boolean;
}

export function Terminal({ serverId }: Props) {
  const sessionService = useService(SessionService);
  const [command, setCommand] = useState("");
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [running, setRunning] = useState(false);
  const [connected, setConnected] = useState(false);
  const [connecting, setConnecting] = useState(true);
  const inputRef = useRef<HTMLInputElement>(null);
  const outputRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (outputRef.current) {
      outputRef.current.scrollTop = outputRef.current.scrollHeight;
    }
  }, [history]);

  useEffect(() => {
    connect();
    return () => {
      disconnect();
    };
  }, [serverId]);

  async function connect() {
    setConnecting(true);
    try {
      const result = await sessionService.connectServer(serverId);
      setConnected(true);
      setHistory([{ command: "connect", output: result, success: true }]);
    } catch (e) {
      setHistory([{ command: "connect", output: String(e), success: false }]);
    } finally {
      setConnecting(false);
      inputRef.current?.focus();
    }
  }

  async function disconnect() {
    try {
      await sessionService.disconnectServer(serverId);
    } catch {
      // Ignore
    }
  }

  async function executeCommand() {
    if (!command.trim() || running || !connected) return;

    const cmd = command.trim();
    setCommand("");

    if (cmd === "clear") {
      setHistory([]);
      return;
    }

    if (cmd === "exit") {
      await disconnect();
      setConnected(false);
      setHistory((prev) => [...prev, { command: cmd, output: "Disconnected", success: true }]);
      return;
    }

    if (cmd === "reconnect") {
      setHistory([]);
      await connect();
      return;
    }

    setRunning(true);

    try {
      const output = await sessionService.executeCommand(serverId, cmd);
      setHistory((prev) => [...prev, { command: cmd, output: output.trim(), success: true }]);
    } catch (e) {
      setHistory((prev) => [...prev, { command: cmd, output: String(e), success: false }]);
    } finally {
      setRunning(false);
      inputRef.current?.focus();
    }
  }

  function handleKeyDown(e: React.KeyboardEvent) {
    if (e.key === "Enter") {
      executeCommand();
    }
  }

  return (
    <div className="bg-sheet border border-line rounded-3xl overflow-hidden">
      <div className="px-4 py-2 border-b border-line flex items-center justify-between">
        <div className="flex items-center gap-2">
          <div className="flex gap-1.5">
            <span className="w-3 h-3 rounded-full bg-red-500" />
            <span className="w-3 h-3 rounded-full bg-yellow-500" />
            <Button
              size="dot"
              onClick={() => !connected && !connecting && connect()}
              disabled={connected || connecting}
              className={
                connected
                  ? "bg-green-500"
                  : connecting
                    ? "bg-yellow-500 animate-pulse"
                    : "bg-gray-500 hover:bg-green-500/50"
              }
              title={connected ? "Connected" : connecting ? "Connecting..." : "Click to reconnect"}
            />
          </div>
          <span className="text-sm text-muted ml-2">
            Terminal {connected ? "(connected)" : connecting ? "(connecting...)" : "(disconnected - click dot to reconnect)"}
          </span>
        </div>
      </div>

      <div
        ref={outputRef}
        className="h-72 overflow-y-auto p-4 font-mono text-sm bg-gray-900 text-gray-100"
      >
        {history.length === 0 && !connecting && (
          <p className="text-gray-500">
            {connected ? "Ready. Type a command and press Enter." : "Type 'reconnect' to connect."}
          </p>
        )}
        {history.map((entry, i) => (
          <div key={i} className="mb-3">
            <div className="flex items-center gap-2">
              <span className="text-green-400">$</span>
              <span className="text-green-400">{entry.command}</span>
            </div>
            {entry.output && (
              <pre
                className={`mt-1 whitespace-pre-wrap ${
                  entry.success ? "text-gray-300" : "text-red-400"
                }`}
              >
                {entry.output}
              </pre>
            )}
          </div>
        ))}
        {running && (
          <div className="flex items-center gap-2 text-yellow-400">
            <span className="w-2 h-2 bg-yellow-400 rounded-full animate-pulse" />
            <span>Running...</span>
          </div>
        )}
      </div>

      <div className="flex items-center gap-2 p-3 bg-gray-800 border-t border-white/10">
        <span className="text-green-400 font-mono">$</span>
        <input
          ref={inputRef}
          type="text"
          value={command}
          onChange={(e) => setCommand(e.target.value)}
          onKeyDown={handleKeyDown}
          disabled={running || connecting}
          placeholder={connected ? "Enter command..." : connecting ? "Connecting..." : "Type 'reconnect'"}
          className="flex-1 bg-transparent text-gray-100 font-mono text-sm outline-none placeholder-gray-500"
        />
      </div>
    </div>
  );
}
