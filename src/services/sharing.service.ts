import { IBackend, Injectable } from "@/di";
import type { Amounts, KeyState, Sharing } from "@/types";

/** Several projects in one cluster: what each may use, and its deploy key. */
@Injectable([IBackend])
export class SharingService {
  constructor(private readonly backend: IBackend) {}

  /** Of a project, or of all projects of a cluster. */
  readonly sharing = (clusterId: string) => this.backend.call<Sharing>("cluster_sharing", { clusterId });
  /** Creates the namespace when it is missing. Null removes the limits that this app set. */
  readonly setLimits = (clusterId: string, namespace: string, amounts: Amounts | null) =>
    this.backend.call<void>("set_project_limits", { clusterId, namespace, amounts });
  readonly key = (clusterId: string) => this.backend.call<KeyState>("project_key", { clusterId });
  /** Asks where to save the file. Returns when the key ends, null when the dialog was closed. */
  readonly createKey = (clusterId: string, days: number) => this.backend.call<string | null>("create_project_key", { clusterId, days });
  readonly endKeys = (clusterId: string) => this.backend.call<void>("end_project_keys", { clusterId });
}
