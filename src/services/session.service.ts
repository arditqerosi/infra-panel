import { IBackend, Injectable } from "@/di";
import type { Scope } from "@/types";

/** A terminal that is open: `sessionId` is the one it was started with. */
export interface OpenTerminal {
  write: (sessionId: string, data: number[]) => Promise<void>;
  resize: (sessionId: string, cols: number, rows: number) => Promise<void>;
  close: (sessionId: string) => Promise<void>;
}

/** Output that keeps coming: logs, shells and terminals. */
@Injectable([IBackend])
export class SessionService {
  constructor(private readonly backend: IBackend) {}

  /** The terminal of a server. */
  readonly pty: OpenTerminal = {
    write: (sessionId, data) => this.backend.call("write_pty", { sessionId, data }),
    resize: (sessionId, cols, rows) => this.backend.call("resize_pty", { sessionId, cols, rows }),
    close: (sessionId) => this.backend.call("close_pty", { sessionId }),
  };

  /** A shell in a pod or a container. */
  readonly shell: OpenTerminal = {
    write: (sessionId, data) => this.backend.call("shell_write", { sessionId, data }),
    resize: (sessionId, cols, rows) => this.backend.call("shell_resize", { sessionId, cols, rows }),
    close: (sessionId) => this.backend.call("shell_close", { sessionId }),
  };

  readonly logsStart = (
    scope: Scope,
    sessionId: string,
    target: { instance: string; namespace?: string; container?: string; tail?: number; previous: boolean },
  ) => this.backend.call<void>("runtime_logs_start", { scope, sessionId, target });
  readonly logsStop = (sessionId: string) => this.backend.call<void>("runtime_logs_stop", { sessionId });
  readonly shellStart = (
    scope: Scope,
    sessionId: string,
    target: { instance: string; namespace?: string; container?: string; cols: number; rows: number },
  ) => this.backend.call<void>("runtime_shell_start", { scope, sessionId, target });
  readonly connectServer = (serverId: string) => this.backend.call<string>("connect_server", { serverId });
  readonly disconnectServer = (serverId: string) => this.backend.call<void>("disconnect_server", { serverId });
  readonly executeCommand = (serverId: string, command: string) => this.backend.call<string>("execute_command", { serverId, command });
  readonly startPty = (sessionId: string, serverId: string, cols: number, rows: number) => this.backend.call<void>("start_pty", { sessionId, serverId, cols, rows });
}
