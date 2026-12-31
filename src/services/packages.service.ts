import { IBackend, Injectable } from "@/di";
import type {
  ChartSource,
  ChartVersion,
  HelmDetails,
  HelmProgram,
  HelmRelease,
  HelmSource,
  OpenedPackages,
  PackageNews,
  PackagePreview,
  PackageRemoval,
  WantedPackage,
} from "@/types";

/** Helm packages of a cluster, and the places they come from. */
@Injectable([IBackend])
export class PackagesService {
  constructor(private readonly backend: IBackend) {}

  readonly listPackages = (clusterId: string) => this.backend.call<HelmRelease[]>("list_helm_releases", { clusterId });
  readonly packageDetails = (clusterId: string, namespace: string, name: string) =>
    this.backend.call<HelmDetails>("get_helm_release", { clusterId, namespace, name });
  readonly helmProgram = (clusterId: string) => this.backend.call<HelmProgram>("helm_program", { clusterId });
  readonly installHelmProgram = (clusterId: string) => this.backend.call<HelmProgram>("install_helm_program", { clusterId });
  readonly news = (clusterId: string) => this.backend.call<PackageNews[]>("helm_news", { clusterId });
  readonly noteSource = (clusterId: string, namespace: string, name: string, source: HelmSource) =>
    this.backend.call<void>("note_helm_source", { clusterId, namespace, name, source });

  /** `look`: ask all sources now, not only those that were not asked for a day. */
  readonly listSources = (look: boolean) => this.backend.call<ChartSource[]>("list_chart_sources", { look });
  readonly addSource = (address: string, username = "", password = "") =>
    this.backend.call<ChartSource[]>("add_chart_source", { address, username, password });
  readonly removeSource = (id: string) => this.backend.call<void>("remove_chart_source", { id });
  readonly chartVersions = (source: HelmSource) =>
    this.backend.call<ChartVersion[]>("list_chart_versions", { address: source.source, chart: source.chart });
  readonly chartDefaults = async (source: HelmSource, version: string) =>
    (await this.backend.call<{ defaults: string }>("chart_contents", { source, version })).defaults;

  readonly preview = (clusterId: string, wanted: WantedPackage) =>
    this.backend.call<PackagePreview>("preview_helm_change", { clusterId, wanted });
  /** Resolves when Helm has ended, with what it said. */
  readonly change = (clusterId: string, wanted: WantedPackage, preview: PackagePreview, why: string, confirmed: string) =>
    this.backend.call<string>("change_helm_package", {
      clusterId,
      wanted,
      why,
      revision: preview.revision,
      digest: preview.digest,
      confirmed,
    });
  readonly previewBack = (clusterId: string, namespace: string, name: string, to: number) =>
    this.backend.call<PackagePreview>("preview_helm_rollback", { clusterId, namespace, name, to });
  readonly goBack = (
    clusterId: string,
    namespace: string,
    name: string,
    to: number,
    revision: number,
    overwrite: boolean,
    confirmed: string,
  ) => this.backend.call<string>("rollback_helm_package", { clusterId, namespace, name, to, revision, overwrite, confirmed });
  readonly previewRemoval = (clusterId: string, namespace: string, name: string) =>
    this.backend.call<PackageRemoval>("preview_helm_removal", { clusterId, namespace, name });
  readonly remove = (clusterId: string, namespace: string, name: string, revision: number, confirmed: string) =>
    this.backend.call<string>("remove_helm_package", { clusterId, namespace, name, revision, confirmed });

  readonly createPasswordSecret = (clusterId: string, namespace: string, name: string, values: Record<string, string>) =>
    this.backend.call<void>("create_password_secret", { clusterId, namespace, name, values });

  /** False when the dialog was closed. Without a passphrase the passwords stay out of the file. */
  readonly saveAll = (clusterId: string, passphrase: string | null) =>
    this.backend.call<boolean>("save_helm_packages", { clusterId, passphrase });
  /** Null when the dialog was closed. */
  readonly openFile = (clusterId: string, passphrase: string) =>
    this.backend.call<OpenedPackages | null>("open_helm_packages", { clusterId, passphrase });
  /** Forgets the passwords of the opened file. */
  readonly closeFile = () => this.backend.call<void>("close_helm_packages");
  readonly installSaved = (clusterId: string, file: string, index: number, confirmed: string) =>
    this.backend.call<string>("install_saved_package", { clusterId, file, index, confirmed });
}
