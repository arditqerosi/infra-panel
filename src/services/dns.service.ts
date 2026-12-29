import { IBackend, Injectable } from "@/di";
import type { CreateDnsProvider, DnsProvider, DnsRecord, Domain, UpdateDnsProvider } from "@/types";

/** Domains and their records. */
@Injectable([IBackend])
export class DnsService {
  constructor(private readonly backend: IBackend) {}

  readonly listProviders = () => this.backend.call<DnsProvider[]>("list_dns_providers");
  readonly listDomains = (providerId: string) => this.backend.call<Domain[]>("list_domains", { providerId });
  readonly createProvider = (payload: CreateDnsProvider) => this.backend.call<DnsProvider>("create_dns_provider", { payload });
  readonly updateProvider = (id: string, payload: UpdateDnsProvider) => this.backend.call<DnsProvider>("update_dns_provider", { id, payload });
  readonly deleteProvider = (id: string) => this.backend.call<void>("delete_dns_provider", { id });
  readonly listRecords = (providerId: string, domain: string) => this.backend.call<DnsRecord[]>("list_dns_records", { providerId, domain });
  readonly addRecord = (providerId: string, domain: string, record: DnsRecord) => this.backend.call<void>("add_dns_record", { providerId, domain, record });
  readonly updateRecord = (providerId: string, domain: string, original: DnsRecord, record: DnsRecord) => this.backend.call<void>("update_dns_record", { providerId, domain, original, record });
  readonly deleteRecord = (providerId: string, domain: string, original: DnsRecord) => this.backend.call<void>("delete_dns_record", { providerId, domain, original });
}
