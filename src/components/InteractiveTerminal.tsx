import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { Button } from "@/components/Button";
import "@xterm/xterm/css/xterm.css";

interface Props {
  serverId: string;
  /** Unique per terminal tab. Used as the backend PTY session key. */
  sessionId: string;
  /** Whether this terminal's tab is currently visible. Triggers a refit. */
  active?: boolean;
}

export function InteractiveTerminal({ serverId, sessionId, active = true }: Props) {
  const terminalRef = useRef<HTMLDivElement>(null);
  const wrapperRef = useRef<HTMLDivElement>(null);
  const xtermRef = useRef<Terminal | null>(null);
  const fitAddonRef = useRef<FitAddon | null>(null);
  const connectedRef = useRef(false);
  const [connected, setConnected] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!terminalRef.current) return;

    const term = new Terminal({
      cursorBlink: true,
      fontSize: 14,
      scrollback: 5000,
      fontFamily: '"Fira Code", "Cascadia Code", Menlo, monospace',
      theme: {
        background: "#1a1b26",
        foreground: "#a9b1d6",
        cursor: "#c0caf5",
        black: "#32344a",
        red: "#f7768e",
        green: "#9ece6a",
        yellow: "#e0af68",
        blue: "#7aa2f7",
        magenta: "#ad8ee6",
        cyan: "#449dab",
        white: "#787c99",
        brightBlack: "#444b6a",
        brightRed: "#ff7a93",
        brightGreen: "#b9f27c",
        brightYellow: "#ff9e64",
        brightBlue: "#7da6ff",
        brightMagenta: "#bb9af7",
        brightCyan: "#0db9d7",
        brightWhite: "#acb0d0",
      },
    });

    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    term.open(terminalRef.current);
    fitAddon.fit();

    xtermRef.current = term;
    fitAddonRef.current = fitAddon;

    term.onData((data) => {
      if (connectedRef.current) {
        const encoder = new TextEncoder();
        invoke("write_pty", {
          sessionId,
          data: Array.from(encoder.encode(data)),
        }).catch(console.error);
      }
    });

    const handleResize = () => {
      if (fitAddonRef.current && xtermRef.current) {
        fitAddonRef.current.fit();
        if (connectedRef.current) {
          invoke("resize_pty", {
            sessionId,
            cols: xtermRef.current.cols,
            rows: xtermRef.current.rows,
          }).catch(console.error);
        }
      }
    };

    window.addEventListener("resize", handleResize);

    return () => {
      window.removeEventListener("resize", handleResize);
      term.dispose();
      if (connectedRef.current) {
        invoke("close_pty", { sessionId }).catch(console.error);
      }
    };
  }, [sessionId]);

  useEffect(() => {
    if (!xtermRef.current) return;

    let unlisten: UnlistenFn | null = null;
    let cancelled = false;

    const setupListener = async () => {
      const unlistenFn = await listen<number[]>(`pty-output-${sessionId}`, (event) => {
        if (!cancelled && xtermRef.current && event.payload.length > 0) {
          const decoder = new TextDecoder();
          xtermRef.current.write(decoder.decode(new Uint8Array(event.payload)));
        }
      });
      if (cancelled) {
        unlistenFn();
      } else {
        unlisten = unlistenFn;
      }
    };

    setupListener();

    return () => {
      cancelled = true;
      if (unlisten) unlisten();
    };
  }, [sessionId]);

  // Block page scroll-chaining at the terminal's scroll boundaries.
  // (WebKit/Tauri ignores CSS overscroll-behavior, so guard it in JS.)
  useEffect(() => {
    const wrapper = wrapperRef.current;
    if (!wrapper) return;

    const onWheel = (e: WheelEvent) => {
      const term = xtermRef.current;
      if (!term) {
        e.preventDefault();
        return;
      }
      // xterm v6 manages scroll in JS, not DOM scrollTop — use the buffer API.
      const buf = term.buffer.active;
      const atTop = buf.viewportY <= 0;
      const atBottom = buf.viewportY >= buf.baseY;
      if ((e.deltaY < 0 && atTop) || (e.deltaY > 0 && atBottom)) {
        e.preventDefault();
      }
    };

    wrapper.addEventListener("wheel", onWheel, { passive: false, capture: true });
    return () => wrapper.removeEventListener("wheel", onWheel, { capture: true });
  }, []);

  // Refit when this tab becomes visible — a hidden xterm can't measure itself.
  useEffect(() => {
    if (!active || !fitAddonRef.current || !xtermRef.current) return;
    fitAddonRef.current.fit();
    xtermRef.current.focus();
    if (connectedRef.current) {
      invoke("resize_pty", {
        sessionId,
        cols: xtermRef.current.cols,
        rows: xtermRef.current.rows,
      }).catch(console.error);
    }
  }, [active, sessionId]);

  const connect = async () => {
    if (!xtermRef.current || !fitAddonRef.current) return;

    setConnecting(true);
    setError(null);

    try {
      fitAddonRef.current.fit();
      await invoke("start_pty", {
        sessionId,
        serverId,
        cols: xtermRef.current.cols,
        rows: xtermRef.current.rows,
      });
      connectedRef.current = true;
      setConnected(true);
      xtermRef.current.focus();
    } catch (e) {
      setError(String(e));
    } finally {
      setConnecting(false);
    }
  };

  const disconnect = async () => {
    try {
      await invoke("close_pty", { sessionId });
    } catch {
      // ignore
    }
    connectedRef.current = false;
    setConnected(false);
    xtermRef.current?.write("\r\n\x1b[33mDisconnected\x1b[0m\r\n");
  };

  return (
    <div className="glass-card rounded-2xl overflow-hidden flex flex-col">
      <div className="px-4 py-2 border-b border-white/10 flex items-center justify-between">
        <div className="flex items-center gap-2">
          <div className="flex gap-1.5">
            <Button
              size="dot"
              onClick={disconnect}
              disabled={!connected}
              className={connected ? "bg-red-500 hover:bg-red-600" : "bg-red-500/50"}
              title="Disconnect"
            />
            <span className="w-3 h-3 rounded-full bg-yellow-500" />
            <Button
              size="dot"
              onClick={connect}
              disabled={connected || connecting}
              className={
                connected
                  ? "bg-green-500"
                  : connecting
                    ? "bg-yellow-500 animate-pulse"
                    : "bg-gray-500 hover:bg-green-500/50"
              }
              title={connected ? "Connected" : connecting ? "Connecting..." : "Click to connect"}
            />
          </div>
          <span className="text-sm text-gray-500 dark:text-gray-400 ml-2">
            Interactive Terminal{" "}
            {connected ? "(connected)" : connecting ? "(connecting...)" : "(click green dot to connect)"}
          </span>
        </div>
      </div>

      {error && (
        <div className="px-4 py-2 bg-red-500/20 text-red-400 text-sm">{error}</div>
      )}

      <div ref={wrapperRef} className="h-[480px]" style={{ padding: "8px", backgroundColor: "#1a1b26" }}>
        <div
          ref={terminalRef}
          onClick={() => xtermRef.current?.focus()}
          className="h-full cursor-text"
        />
      </div>
    </div>
  );
}
