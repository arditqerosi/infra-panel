import { IBackend, Injectable } from "@/di";
import type { ExpiryList, SiteState } from "@/types";

/** Websites that are watched, and dates that run out. */
@Injectable([IBackend])
export class SiteService {
  constructor(private readonly backend: IBackend) {}

  readonly listSites = (refresh: boolean) => this.backend.call<SiteState[]>("list_sites", { refresh });
  readonly listExpiry = (refresh: boolean) => this.backend.call<ExpiryList>("list_expiry", { refresh });
  readonly addWatchedSite = (address: string) => this.backend.call<void>("add_watched_site", { address });
  readonly deleteWatchedSite = (id: string) => this.backend.call<void>("delete_watched_site", { id });
}
