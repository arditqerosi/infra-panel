import { useEffect, useRef, useState } from "react";
import { UnlistenFn } from "@tauri-apps/api/event";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { IBackend, useService } from "@/di";
import { SessionService } from "@/services/session.service";
import { Button } from "@/components/Button";
import "@xterm/xterm/css/xterm.css";

/** A shell that is not the server's own PTY (a pod, a container): how to start it. */
export interface ShellSource {
  start: (cols: number, rows: number) => Promise<void>;
  label: string;
}

interface Props {
  /** The server whose PTY this is. Not needed with `shell`. */
  serverId?: string;
  shell?: ShellSource;
  /** Unique per terminal tab. Used as the backend PTY session key. */
  sessionId: string;
  /** Whether this terminal's tab is currently visible. Triggers a refit. */
  active?: boolean;
  /** Connects by itself and writes this command, without starting it. */
  typed?: string;
}

/** Wheel events closer together than this belong to one scroll, momentum included. */
const SCROLL_GAP_MS = 200;
/** Time for a shell to show its prompt, where a command is written for the person to start. */
const TYPE_AFTER_MS = 800;

export function InteractiveTerminal({ serverId, shell, sessionId, active = true, typed }: Props) {
  const backend = useService(IBackend);
  const sessionService = useService(SessionService);
  const terminal = shell ? sessionService.shell : sessionService.pty;
  const terminalRef = useRef<HTMLDivElement>(null);
  const wrapperRef = useRef<HTMLDivElement>(null);
  const xtermRef = useRef<Terminal | null>(null);
  const fitAddonRef = useRef<FitAddon | null>(null);
  const connectedRef = useRef(false);
  const typedRef = useRef(typed);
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
        background: "#08161c",
        foreground: "#cfe3e5",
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

    // Cmd+K clears the screen and scrollback, as in the macOS Terminal.
    term.attachCustomKeyEventHandler((event) => {
      const isClear =
        event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "k";
      if (!isClear) return true;
      event.preventDefault();
      if (event.type === "keydown") term.clear();
      return false;
    });

    term.onData((data) => {
      if (connectedRef.current) {
        const encoder = new TextEncoder();
        terminal.write(sessionId, Array.from(encoder.encode(data))).catch(console.error);
      }
    });

    const handleResize = () => {
      if (fitAddonRef.current && xtermRef.current) {
        fitAddonRef.current.fit();
        if (connectedRef.current) {
          terminal.resize(sessionId, xtermRef.current.cols, xtermRef.current.rows).catch(console.error);
        }
      }
    };

    window.addEventListener("resize", handleResize);

    return () => {
      window.removeEventListener("resize", handleResize);
      term.dispose();
      if (connectedRef.current) {
        terminal.close(sessionId).catch(console.error);
      }
    };
  }, [sessionId]);

  useEffect(() => {
    if (!xtermRef.current) return;

    let unlisten: UnlistenFn | null = null;
    let cancelled = false;

    const setupListener = async () => {
      const unlistenFn = await backend.listen<number[]>(`pty-output-${sessionId}`, (event) => {
        if (!cancelled && xtermRef.current && event.payload.length > 0) {
          const decoder = new TextDecoder();
          xtermRef.current.write(decoder.decode(new Uint8Array(event.payload)));
        }
      });
      // A pod shell ends by itself (`exit`, the pod is replaced): show it as disconnected.
      const unlistenExit = await backend.listen(`pty-exit-${sessionId}`, () => {
        if (cancelled || !connectedRef.current) return;
        connectedRef.current = false;
        setConnected(false);
        xtermRef.current?.write("\r\n\x1b[33mSession ended\x1b[0m\r\n");
      });
      if (cancelled) {
        unlistenFn();
        unlistenExit();
      } else {
        unlisten = () => {
          unlistenFn();
          unlistenExit();
        };
      }
    };

    void setupListener().then(() => {
      if (!cancelled && typedRef.current) void connect();
    });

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

    let lastWheelAt = -Infinity;
    let startedInside = false;

    // Runs before onWheel: notes where the current scroll began.
    const trackScrollStart = (e: WheelEvent) => {
      if (e.timeStamp - lastWheelAt > SCROLL_GAP_MS) {
        startedInside = wrapper.contains(e.target as Node);
      }
      lastWheelAt = e.timeStamp;
    };

    const onWheel = (e: WheelEvent) => {
      // A page scroll that runs over the terminal stays a page scroll: hide it from xterm.
      if (!startedInside) {
        e.stopPropagation();
        return;
      }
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

    window.addEventListener("wheel", trackScrollStart, { passive: true, capture: true });
    wrapper.addEventListener("wheel", onWheel, { passive: false, capture: true });
    return () => {
      window.removeEventListener("wheel", trackScrollStart, { capture: true });
      wrapper.removeEventListener("wheel", onWheel, { capture: true });
    };
  }, []);

  // Refit when this tab becomes visible — a hidden xterm can't measure itself.
  useEffect(() => {
    if (!active || !fitAddonRef.current || !xtermRef.current) return;
    fitAddonRef.current.fit();
    xtermRef.current.focus();
    if (connectedRef.current) {
      terminal.resize(sessionId, xtermRef.current.cols, xtermRef.current.rows).catch(console.error);
    }
  }, [active, sessionId]);

  function typeOnce() {
    const command = typedRef.current;
    if (!command) return;
    typedRef.current = undefined;
    window.setTimeout(() => {
      if (connectedRef.current) void terminal.write(sessionId, Array.from(new TextEncoder().encode(command))).catch(console.error);
    }, TYPE_AFTER_MS);
  }

  const connect = async () => {
    if (!xtermRef.current || !fitAddonRef.current) return;

    setConnecting(true);
    setError(null);

    try {
      fitAddonRef.current.fit();
      if (shell) {
        await shell.start(xtermRef.current.cols, xtermRef.current.rows);
      } else {
        await sessionService.startPty(sessionId, serverId!, xtermRef.current.cols, xtermRef.current.rows);
      }
      connectedRef.current = true;
      setConnected(true);
      typeOnce();
      xtermRef.current.focus();
    } catch (e) {
      setError(String(e));
    } finally {
      setConnecting(false);
    }
  };

  const disconnect = async () => {
    try {
      await terminal.close(sessionId);
    } catch {
      // ignore
    }
    connectedRef.current = false;
    setConnected(false);
    xtermRef.current?.write("\r\n\x1b[33mDisconnected\x1b[0m\r\n");
  };

  return (
    <div className="bg-sheet border border-line rounded-3xl overflow-hidden flex flex-col">
      <div className="px-4 py-2 border-b border-line flex items-center justify-between">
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
          <span className="text-sm text-muted ml-2">
            {shell ? shell.label : "Interactive Terminal"}{" "}
            {connected ? "(connected)" : connecting ? "(connecting...)" : "(click green dot to connect)"}
          </span>
        </div>
      </div>

      {error && (
        <div className="px-4 py-2 bg-badbg text-badink text-sm">{error}</div>
      )}

      <div ref={wrapperRef} className="h-[480px]" style={{ padding: "8px", backgroundColor: "#08161c" }}>
        <div
          ref={terminalRef}
          onClick={() => xtermRef.current?.focus()}
          className="h-full cursor-text"
        />
      </div>
    </div>
  );
}
