export interface DnsProvider {
  id: string;
  name: string;
  provider: string;
  created_at: string;
}

/** An empty key or secret keeps the saved one. */
export type UpdateDnsProvider = Omit<CreateDnsProvider, "provider">;

export interface CreateDnsProvider {
  name: string;
  provider: string;
  api_key: string;
  api_secret: string;
}

export interface Domain {
  name: string;
  status: string;
  expires?: string;
  renew_auto?: boolean;
}

export interface DnsRecord {
  id?: string | null;
  record_type: string;
  name: string;
  data: string;
  ttl?: number;
  priority?: number;
  /** Cloudflare: visitors reach Cloudflare instead of the address. */
  proxied?: boolean | null;
}
