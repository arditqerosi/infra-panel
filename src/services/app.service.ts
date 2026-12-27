import { IBackend, Injectable } from "@/di";
import type { AppUpdate, AuditPage, ImportResult, LockState } from "@/types";

/** The app itself: its lock, updates, settings and audit log. */
@Injectable([IBackend])
export class AppService {
  constructor(private readonly backend: IBackend) {}

  readonly lockState = () => this.backend.call<LockState>("lock_state");
  readonly unlockApp = () => this.backend.call<void>("unlock_app");
  readonly lockActivity = () => this.backend.call<void>("lock_activity");
  readonly lockApp = () => this.backend.call<void>("lock_app");
  /** Null turns the lock off. */
  readonly setAppLock = (minutes: number | null) => this.backend.call<void>("set_app_lock", { minutes });
  readonly appVersion = () => this.backend.call<string>("app_version");
  /** null = this is the newest version. */
  readonly checkUpdate = () => this.backend.call<AppUpdate | null>("check_update");
  /** The app starts again when it is done. */
  readonly installUpdate = () => this.backend.call<void>("install_update");
  /** Asks where to save; false = the dialog was closed. */
  readonly exportSettings = (passphrase: string) => this.backend.call<boolean>("export_settings", { passphrase });
  /** Asks for the file; null = the dialog was closed. */
  readonly importSettings = (passphrase: string) => this.backend.call<ImportResult | null>("import_settings", { passphrase });
  /** Asks where to save; false = the dialog was closed. */
  readonly saveTextFile = (suggestedName: string, contents: string) =>
    this.backend.call<boolean>("save_text_file", { suggestedName, contents });
  readonly listAudit = (scopeId: string, limit: number, offset: number, search: string) =>
    this.backend.call<AuditPage>("list_audit", { scopeId, limit, offset, search });
}
