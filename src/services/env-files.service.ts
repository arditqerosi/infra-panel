import { IBackend, Injectable } from "@/di";
import { Store } from "@/lib/store";
import type { EnvFile, EnvFiles, EnvPlaces } from "@/types";

/** The env files with the passwords of a project, on the machine that deploys it. */
@Injectable([IBackend])
export class EnvFilesService {
  /** By the id of the cluster: its profile says where the files are. */
  readonly named = new Store<Record<string, boolean>>({});

  constructor(private readonly backend: IBackend) {}

  readonly know = (clusterId: string, named: boolean) => this.named.set({ ...this.named.get(), [clusterId]: named });

  readonly list = (clusterId: string) => this.backend.call<EnvFiles>("list_env_files", { clusterId });
  readonly show = (clusterId: string, file: string, name: string) => this.backend.call<string>("show_env_value", { clusterId, file, name });
  readonly places = (clusterId: string, file: string, name: string) =>
    this.backend.call<EnvPlaces>("env_value_places", { clusterId, file, name });
  /** `value` null: the app makes a random one. `replace`: the person knows that the old value is lost. */
  readonly set = (clusterId: string, file: EnvFile, name: string, value: string | null, replace: boolean, confirmed: string) =>
    this.backend.call<void>("set_env_value", { clusterId, file: file.name, name, value, seen: file.mark, replace, confirmed });
}
