import { IBackend, Injectable } from "@/di";
import type { SaveCommand, SavedCommand } from "@/types";

/** Commands on a server, typed or saved. */
@Injectable([IBackend])
export class CommandService {
  constructor(private readonly backend: IBackend) {}

  /** Output arrives as `command-output-<sessionId>`; `logsStop` stops it. */
  readonly runCommand = (serverId: string, command: string, sessionId: string) =>
    this.backend.call<void>("run_command", { serverId, command, sessionId });
  /** Of one server, or of all without one. */
  readonly listSavedCommands = (serverId?: string) => this.backend.call<SavedCommand[]>("list_saved_commands", { serverId });
  readonly saveCommand = (data: SaveCommand) => this.backend.call<SavedCommand>("save_command", { data });
  readonly deleteSavedCommand = (id: string) => this.backend.call<void>("delete_saved_command", { id });
  /** `logsStop` with the same session id stops it. */
  readonly runSavedCommand = (id: string, sessionId: string) => this.backend.call<void>("run_saved_command", { id, sessionId });
}
