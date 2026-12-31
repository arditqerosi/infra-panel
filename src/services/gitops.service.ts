import { IBackend, Injectable } from "@/di";
import { Store } from "@/lib/store";
import type { GitopsObject, GitopsOverview, GitopsTool, Guard, ManagedPackage } from "@/types";

/** Argo CD and Flux in a cluster: their objects, and what they do with changes made by hand. */
@Injectable([IBackend])
export class GitopsService {
  /** By the id of the cluster. Not there: not asked yet, or the cluster did not answer. */
  readonly tools = new Store<Record<string, GitopsTool[]>>({});

  constructor(private readonly backend: IBackend) {}

  readonly lookForTools = async (clusterId: string) => {
    const found = await this.backend.call<GitopsTool[]>("gitops_tools", { clusterId });
    this.tools.set({ ...this.tools.get(), [clusterId]: found });
  };

  readonly list = (clusterId: string) => this.backend.call<GitopsOverview>("list_gitops", { clusterId });
  readonly guardObject = (clusterId: string, kind: string, namespace: string, name: string) =>
    this.backend.call<Guard>("guard_object", { clusterId, kind, namespace, name });
  readonly guardPackage = (clusterId: string, namespace: string, name: string) =>
    this.backend.call<Guard>("guard_package", { clusterId, namespace, name });
  readonly managedPackages = (clusterId: string) => this.backend.call<ManagedPackage[]>("managed_packages", { clusterId });

  /** Both resolve with what was done, for the screen. */
  readonly sync = (clusterId: string, { kind, namespace, name }: GitopsObject, confirmed: string) =>
    this.backend.call<string>("sync_gitops", { clusterId, kind, namespace, name, confirmed });
  readonly pause = (clusterId: string, { kind, namespace, name }: GitopsObject, paused: boolean, confirmed: string) =>
    this.backend.call<string>("pause_gitops", { clusterId, kind, namespace, name, paused, confirmed });
}
