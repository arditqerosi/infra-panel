import { IBackend, Injectable } from "@/di";
import type { CertificateInfo, ConfigMapContent, ConfigMapInfo, HelmRelease, IngressInfo, PolicyRule, Quotas, SecretInfo, Services, Volumes } from "@/types";

/** What is set up in a cluster next to its workloads. */
@Injectable([IBackend])
export class ClusterObjectsService {
  constructor(private readonly backend: IBackend) {}

  readonly listVolumes = (clusterId: string) => this.backend.call<Volumes>("list_volumes", { clusterId });
  readonly listSecrets = (clusterId: string) => this.backend.call<SecretInfo[]>("list_secrets", { clusterId });
  readonly listConfigMaps = (clusterId: string) => this.backend.call<ConfigMapInfo[]>("list_configmaps", { clusterId });
  readonly configMap = (clusterId: string, namespace: string, name: string) =>
    this.backend.call<ConfigMapContent>("get_configmap", { clusterId, namespace, name });
  /** `changes`: the new value of each changed key, null removes it. With `dryRun` the cluster only checks it. */
  readonly changeConfigMap = (clusterId: string, map: ConfigMapContent, changes: Record<string, string | null>, dryRun: boolean) =>
    this.backend.call<ConfigMapContent>("change_configmap", {
      clusterId,
      namespace: map.namespace,
      name: map.name,
      version: map.version,
      changes,
      dryRun,
    });
  readonly listServices = (clusterId: string) => this.backend.call<Services>("list_services", { clusterId });
  readonly listQuotas = (clusterId: string) => this.backend.call<Quotas>("list_quotas", { clusterId });
  readonly listHelmReleases = (clusterId: string) => this.backend.call<HelmRelease[]>("list_helm_releases", { clusterId });
  readonly listNetworkPolicies = (clusterId: string) =>
    this.backend.call<PolicyRule[]>("list_network_policies", { clusterId });
  readonly listIngresses = (clusterId: string) => this.backend.call<IngressInfo[]>("list_ingresses", { clusterId });
  readonly listCertificates = (clusterId: string) =>
    this.backend.call<CertificateInfo[]>("list_certificates", { clusterId });
}
