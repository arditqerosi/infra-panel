import { IBackend, Injectable } from "@/di";
import { Store } from "@/lib/store";
import { ClusterService } from "@/services/cluster.service";
import { NotificationService } from "@/services/notification.service";
import { ServerService } from "@/services/server.service";
import type { AppUpdate, AuditPage, ImportResult, LockState } from "@/types";

export interface UpdateState {
  found: AppUpdate | null;
  installing: boolean;
}

/** The app itself: its lock, updates, settings and audit log. */
@Injectable([IBackend, NotificationService, ServerService, ClusterService])
export class AppService {
  /** Kept here and not in a page, so that it outlives leaving the page. */
  readonly updates = new Store<UpdateState>({ found: null, installing: false });
  private installError: number | null = null;

  constructor(
    private readonly backend: IBackend,
    private readonly notifications: NotificationService,
    private readonly serverService: ServerService,
    private readonly clusterService: ClusterService,
  ) {}

  readonly lockState = () => this.backend.call<LockState>("lock_state");
  readonly unlockApp = () => this.backend.call<void>("unlock_app");
  readonly lockActivity = () => this.backend.call<void>("lock_activity");
  readonly lockApp = () => this.backend.call<void>("lock_app");
  /** Null turns the lock off. */
  readonly setAppLock = (minutes: number | null) => this.backend.call<void>("set_app_lock", { minutes });
  readonly appVersion = () => this.backend.call<string>("app_version");
  /** null = this is the newest version. */
  readonly checkUpdate = async () => {
    const found = await this.backend.call<AppUpdate | null>("check_update");
    this.updates.set({ ...this.updates.get(), found });
    return found;
  };
  /** The app starts again when it is done. A failure is a notification, because any page can be open by then. */
  readonly installUpdate = async () => {
    if (this.updates.get().installing) return;
    if (this.installError !== null) this.notifications.dismiss(this.installError);
    this.updates.set({ ...this.updates.get(), installing: true });
    try {
      await this.backend.call<void>("install_update");
    } catch (e) {
      this.installError = this.notifications.error("Update not installed", String(e));
    } finally {
      this.updates.set({ ...this.updates.get(), installing: false });
    }
  };
  /** Asks where to save; false = the dialog was closed. */
  readonly exportSettings = (passphrase: string) => this.backend.call<boolean>("export_settings", { passphrase });
  /** Asks for the file; null = the dialog was closed. */
  readonly importSettings = (passphrase: string) =>
    this.serverService.servers.reloadAfter(
      this.clusterService.clusters.reloadAfter(this.backend.call<ImportResult | null>("import_settings", { passphrase })),
    );
  /** Asks where to save; false = the dialog was closed. */
  readonly saveTextFile = (suggestedName: string, contents: string) =>
    this.backend.call<boolean>("save_text_file", { suggestedName, contents });
  readonly listAudit = (scopeId: string, limit: number, offset: number, search: string) =>
    this.backend.call<AuditPage>("list_audit", { scopeId, limit, offset, search });
}
