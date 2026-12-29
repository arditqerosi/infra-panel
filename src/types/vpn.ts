import type { DnsRecord } from "@/types/dns";
import type { SecurityFinding } from "@/types/server";

export interface VpnGateway {
  id: string;
  server_id: string;
  /** The name of the server. */
  name: string;
  /** Where devices connect to: an address or a name. */
  endpoint: string;
  port: number;
  subnet: string;
  /** Private networks behind the gateway. */
  routes: string[];
  /** Ports of the gateway besides 80 and 443 that devices may reach. */
  open_ports: number[];
  /** `failed`: it stopped halfway, and `message` says why. */
  status: "installing" | "ready" | "removing" | "failed";
  message: string | null;
  server_cert_expires_at: string | null;
  created_at: string;
}

export interface WantedGateway {
  server_id: string;
  endpoint: string;
  port: number;
  /** Empty: the app chooses a free one. */
  subnet: string;
  routes: string[];
}

export interface GatewayCheck {
  subnet: string | null;
  findings: SecurityFinding[];
  ready: boolean;
  /** What the installation would write. */
  files: { path: string; text: string }[];
}

export interface GatewayRun {
  server_id: string;
  status: "running" | "success" | "failed";
  /** It takes the gateway away. */
  removes: boolean;
  /** It only renews the certificate of the server. */
  renews: boolean;
  log: string;
  message: string | null;
}

export interface GatewayState {
  /** The server has no gateway of this app any more. */
  gone: boolean;
  running: boolean;
  at_boot: boolean;
  /** Seconds since 1970 */
  since: number | null;
  rules: boolean;
  /** null: OpenVPN did not say. */
  connected: { device_id: string; from: string; address: string; since: number | null }[] | null;
}

export interface VpnDevice {
  id: string;
  gateway_id: string;
  name: string;
  address: string;
  expires_at: string;
  /** It is to be removed, but the gateway has not confirmed it: it may still get in. */
  removing: boolean;
  created_at: string;
}

export type VpnProgram = "connect" | "tunnelblick" | "gui" | "openvpn" | "aws";

export interface VpnClient {
  program: VpnProgram;
  installed: boolean;
  /** The app can give it the file. Otherwise the person imports it. */
  takes_file: boolean;
}

export interface ThisComputer {
  /** Suggested as the name of the device. */
  name: string;
  clients: VpnClient[];
}

export interface ConnectionTest {
  /** The address of this computer in the range of the VPN. */
  address: string | null;
  /** The gateway answered through the VPN. */
  reached: boolean;
  ms: number | null;
  /** Why it could not be asked whether it answers. */
  ping_error: string | null;
  /** The gateway lists the device. null: it was not asked, or did not say. */
  seen: boolean | null;
  gateway_error: string | null;
  connected: boolean;
}

export type VpnAnswer =
  | { kind: "answers"; status: number }
  | { kind: "only_https" }
  | { kind: "refuses"; why: string }
  | { kind: "silent" }
  | { kind: "not_known"; why: string };

export type VpnVerdict = "vpn_only" | "public" | "unknown";

/** One way from the VPN to a cluster. */
export interface VpnWay {
  target: string;
  /** The gateway, behind which the devices are hidden. */
  allow: string;
}

export interface VpnInCluster extends VpnWay {
  cluster_id: string;
  namespace: string;
  ingress: string;
}

export interface VpnRuleChange {
  place: string;
  before: string;
  after: string;
}

/** What the app would write. */
export interface VpnRulePlan {
  /** The rule is there: the changes take it away. */
  on: boolean;
  changes: VpnRuleChange[];
  notes: string[];
}

export interface VpnDomain {
  id: string;
  gateway_id: string;
  project_id: string | null;
  domain: string;
  /** null: the server of the gateway serves it. */
  in_cluster: VpnInCluster | null;
  /** Tested besides `/`. */
  paths: string[];
  /** The same, but found in the Ingresses of the cluster. */
  found_paths: string[];
  /** Published by the project, so they lead past the rule. */
  ports: number[];
  fine_ports: number[];
  addresses: string[];
  /** null: never tested. */
  state: VpnVerdict | null;
  was_private: boolean;
  why: string | null;
  result: {
    finding: {
      verdict: VpnVerdict;
      why: string;
      closed: boolean;
      outside: {
        address: string;
        from: "here" | "other_server" | "it_self";
        https: VpnAnswer;
        http: VpnAnswer;
        alive: boolean;
        open_ports: number[];
        /** The app does not know whether they lead to the domain. */
        unsure_ports: number[];
        paths: { path: string; https: VpnAnswer; http: VpnAnswer }[];
      }[];
      /** null: this computer was not on the VPN. */
      inside: VpnAnswer | null;
    };
    rule_is_live: boolean;
    leads_to: string[];
    leads_to_vpn: boolean;
  } | null;
  tested_at: string | null;
  /** The DNS records before the app changed them. */
  dns_before: { provider_id: string; zone: string; records: DnsRecord[] } | null;
  created_at: string;
}

/** How the records of a name would change. */
export interface VpnDnsPlan {
  provider_id: string;
  provider_name: string;
  zone: string;
  /** Other names that are touched, in words. */
  also: string[];
  now: DnsRecord[];
  then: DnsRecord[];
}

export type VpnProxy = "nginx" | "traefik" | "caddy";

export interface VpnDomainLook {
  findings: SecurityFinding[];
  /** Nothing found that leads past the rule. */
  ready: boolean;
  proxy: VpnProxy | null;
  ports: number[];
  unsure: number[];
  addresses: string[];
}

export interface VpnIngressLook {
  findings: SecurityFinding[];
  ready: boolean;
  proxy: VpnProxy | null;
  ways: VpnWay[];
  addresses: string[];
  paths: string[];
  unsure: number[];
}

export interface VpnDomainLines {
  proxy: VpnProxy;
  place: string;
  text: string;
  note: string;
}
