import { IBackend, Injectable } from "@/di";
import type { DrainPlan, NodeUpdates } from "@/types";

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
}
