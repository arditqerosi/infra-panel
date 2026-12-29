import { IBackend, Injectable } from "@/di";
import { CachedList } from "@/lib/cachedList";
import type { ContainerHistory, CreateServer, Series, Server, ServerHealth, UpdateServer } from "@/types";

/** Saved servers and how they are doing. */
@Injectable([IBackend])
export class ServerService {
  constructor(private readonly backend: IBackend) {}

  readonly servers = new CachedList(() => this.backend.call<Server[]>("list_servers"));
  readonly serverHealth = () => this.backend.call<Record<string, ServerHealth>>("server_health");
  readonly setServerMonitored = (serverId: string, monitored: boolean) =>
    this.servers.reloadAfter(this.backend.call<void>("set_server_monitored", { serverId, monitored }));
  readonly serverHistory = (serverId: string, minutes: number) =>
    this.backend.call<Series[]>("server_history", { serverId, minutes });
  /** In how many days the disk is full; null = it does not grow, or too little is known. */
  readonly diskForecast = (serverId: string) => this.backend.call<number | null>("disk_forecast", { serverId });
  readonly containerHistory = (serverId: string, minutes: number) =>
    this.backend.call<ContainerHistory>("container_history", { serverId, minutes });
  readonly testServerConnection = (id: string) => this.backend.call<string>("test_server_connection", { id });
  readonly deleteServer = (id: string) => this.servers.reloadAfter(this.backend.call<void>("delete_server", { id }));
  readonly createServer = (data: CreateServer) => this.servers.reloadAfter(this.backend.call<Server>("create_server", { data }));
  readonly getServer = (id: string) => this.backend.call<Server | null>("get_server", { id });
  readonly updateServer = (data: UpdateServer) => this.servers.reloadAfter(this.backend.call<void>("update_server", { data }));
}
