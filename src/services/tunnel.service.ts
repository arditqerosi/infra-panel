import { IBackend, Injectable } from "@/di";
import type { TunnelInfo } from "@/types";

/** Ports of a cluster that are open on this computer. */
@Injectable([IBackend])
export class TunnelService {
  constructor(private readonly backend: IBackend) {}

  readonly openTunnel = (clusterId: string, name: string, service: string, localPort?: number) =>
    this.backend.call<TunnelInfo>("open_tunnel", { clusterId, name, service, localPort });
  readonly listTunnels = (scopeId?: string) => this.backend.call<TunnelInfo[]>("list_tunnels", { scopeId });
  readonly closeTunnel = (id: string) => this.backend.call<void>("close_tunnel", { id });
}
