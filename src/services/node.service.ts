import { IBackend, Injectable } from "@/di";
import type { DrainPlan, GonePlan, NodeUpdates } from "@/types";

/** The machines of a cluster. */
@Injectable([IBackend])
export class NodeService {
  constructor(private readonly backend: IBackend) {}

  readonly cordonNode = (clusterId: string, node: string, closed: boolean) => this.backend.call<void>("cordon_node", { clusterId, node, closed });
  readonly planDrain = (clusterId: string, node: string) => this.backend.call<DrainPlan>("plan_drain", { clusterId, node });
  /** The pod it is at arrives as `drain-<sessionId>`; `logsStop` stops it. */
  readonly drainNode = (clusterId: string, node: string, sessionId: string) => this.backend.call<void>("drain_node", { clusterId, node, sessionId });
  /** `null`: the node is not one of the saved servers. */
  readonly nodeUpdates = (clusterId: string, node: string) => this.backend.call<NodeUpdates | null>("node_updates", { clusterId, node });
  readonly planGone = (clusterId: string, node: string) => this.backend.call<GonePlan>("plan_gone_server", { clusterId, node });
  /** `typed`: the name of the node, which says that it is off. Returns the claims that got an empty volume. */
  readonly freeGone = (clusterId: string, node: string, typed: string, startEmpty: boolean) =>
    this.backend.call<string[]>("free_gone_server", { clusterId, node, typed, startEmpty });
  /** It is back, and takes apps again. */
  readonly takeBackGone = (clusterId: string, node: string) => this.backend.call<void>("take_back_gone_server", { clusterId, node });
  /** Returns the id of the change, which has its own page. */
  readonly removeGone = (clusterId: string, node: string, typed: string) => this.backend.call<string>("remove_gone_server", { clusterId, node, typed });
}
