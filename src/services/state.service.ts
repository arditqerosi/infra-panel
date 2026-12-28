import { IBackend, Injectable } from "@/di";
import type { PreparedServer, RestorePlan, StateCopies, StateSettings } from "@/types";

/** Copies of a cluster's own state. `file` names a copy. */
@Injectable([IBackend])
export class StateService {
  constructor(private readonly backend: IBackend) {}

  readonly list = (clusterId: string) => this.backend.call<StateCopies>("list_state_copies", { clusterId });
  readonly setSettings = (clusterId: string, settings: StateSettings) => this.backend.call<void>("set_state_settings", { clusterId, settings });
  readonly copyNow = (clusterId: string) => this.backend.call<void>("copy_state_now", { clusterId });
  readonly delete = (clusterId: string, file: string) => this.backend.call<void>("delete_state_copy", { clusterId, file });
  readonly plan = (clusterId: string, file: string) => this.backend.call<RestorePlan>("plan_state_restore", { clusterId, file });
  /** On the first control server. Nothing is restored by that. */
  readonly put = (clusterId: string, file: string) => this.backend.call<void>("put_state_copy", { clusterId, file });
  /** Installs k3s on a new server without starting it. */
  readonly prepareServer = (clusterId: string, file: string, serverId: string) => this.backend.call<PreparedServer>("prepare_state_server", { clusterId, file, serverId });
  /** After the person ran the commands: the app uses the new server. */
  readonly useServer = (clusterId: string, file: string, serverId: string) => this.backend.call<void>("use_state_server", { clusterId, file, serverId });
}
