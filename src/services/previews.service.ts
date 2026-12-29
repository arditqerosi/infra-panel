import { IBackend, Injectable } from "@/di";
import type {
  DnsRecord,
  PreviewBranch,
  PreviewDetail,
  PreviewList,
  PreviewNews,
  PreviewPlan,
  PreviewPrograms,
  PreviewRemoval,
  PreviewSettings,
  PreviewSetup,
  VpnDnsPlan,
} from "@/types";

/** Temporary copies of a project, one for each branch. */
@Injectable([IBackend])
export class PreviewsService {
  constructor(private readonly backend: IBackend) {}

  readonly list = (clusterId: string) => this.backend.call<PreviewList>("list_previews", { clusterId });
  readonly setup = (clusterId: string) => this.backend.call<PreviewSetup>("preview_setup", { clusterId });
  /** `token`: for Cloudflare. Empty keeps the one in the cluster. */
  readonly setUp = (clusterId: string, settings: PreviewSettings, token: string) =>
    this.backend.call<void>("set_up_previews", { clusterId, settings, token });
  readonly removeSetup = (clusterId: string) => this.backend.call<void>("remove_preview_setup", { clusterId });
  /** Where names under the domain lead now. */
  readonly resolve = (domain: string) => this.backend.call<string[]>("resolve_preview_domain", { domain });
  readonly planDns = (domain: string, target: string) => this.backend.call<VpnDnsPlan[]>("plan_preview_dns", { domain, target });
  readonly addDns = (clusterId: string, domain: string, target: string, providerId: string, zone: string, seen: DnsRecord[]) =>
    this.backend.call<void>("add_preview_dns", { clusterId, domain, target, providerId, zone, seen });

  readonly branches = (clusterId: string) => this.backend.call<PreviewBranch[]>("list_preview_branches", { clusterId });
  readonly news = (clusterId: string) => this.backend.call<PreviewNews>("preview_news", { clusterId });
  readonly plan = (clusterId: string, branch: string, name: string, days: number | null) =>
    this.backend.call<PreviewPlan>("plan_preview", { clusterId, branch, name, days });
  /** Resolves with the namespace of the copy, while its steps still run. */
  readonly create = (clusterId: string, plan: PreviewPlan) =>
    this.backend.call<string>("create_preview", {
      clusterId,
      branch: plan.branch.name,
      name: plan.name,
      days: plan.days,
      version: plan.branch.version,
    });
  /** False = nothing was done: the copy would now get the registry token, and `giveToken` did not agree. */
  readonly update = (clusterId: string, namespace: string, giveToken: boolean) =>
    this.backend.call<boolean>("update_preview", { clusterId, namespace, giveToken });

  readonly details = (clusterId: string, namespace: string) => this.backend.call<PreviewDetail>("get_preview", { clusterId, namespace });
  readonly log = (clusterId: string, namespace: string, step: string) =>
    this.backend.call<string>("preview_step_log", { clusterId, namespace, step });
  readonly programs = (clusterId: string, namespace: string) =>
    this.backend.call<PreviewPrograms>("preview_programs", { clusterId, namespace });
  /** Holds the password of the copy. */
  readonly link = (clusterId: string, namespace: string) => this.backend.call<string>("preview_link", { clusterId, namespace });
  /** Fails with the reason why the address does not work (yet). */
  readonly checkAddress = (clusterId: string, namespace: string) =>
    this.backend.call<string>("check_preview_address", { clusterId, namespace });
  readonly newPassword = (clusterId: string, namespace: string) =>
    this.backend.call<void>("new_preview_password", { clusterId, namespace });
  readonly keep = (clusterId: string, namespace: string, days: number) =>
    this.backend.call<string>("keep_preview", { clusterId, namespace, days });

  readonly planRemoval = (clusterId: string, namespace: string) =>
    this.backend.call<PreviewRemoval>("plan_preview_removal", { clusterId, namespace });
  /** Null when it is gone, else what it still waits for. */
  readonly remove = (clusterId: string, namespace: string, uid: string) =>
    this.backend.call<string | null>("remove_preview", { clusterId, namespace, uid });
}
