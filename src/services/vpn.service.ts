import { IBackend, Injectable } from "@/di";
import type { ConnectionTest, GatewayCheck, GatewayRun, GatewayState, ThisComputer, VpnDevice, VpnDnsPlan, VpnDomain, VpnDomainLines, VpnDomainLook, VpnGateway, VpnInCluster, VpnIngressLook, VpnProgram, VpnRulePlan, WantedGateway } from "@/types";

/** VPN gateways on servers, and the devices that may connect to them. */
@Injectable([IBackend])
export class VpnService {
  constructor(private readonly backend: IBackend) {}

  readonly listGateways = () => this.backend.call<VpnGateway[]>("list_vpn_gateways");
  /** Only looks. */
  readonly checkServer = (wanted: WantedGateway) => this.backend.call<GatewayCheck>("check_vpn_server", { wanted });
  /** Every change of the run arrives as `vpn-run`. */
  readonly installGateway = (wanted: WantedGateway) => this.backend.call<VpnGateway>("install_vpn_gateway", { wanted });
  readonly renewGateway = (gatewayId: string) => this.backend.call<void>("renew_vpn_gateway", { gatewayId });
  readonly continueGateway = (gatewayId: string) => this.backend.call<void>("continue_vpn_gateway", { gatewayId });
  readonly run = (serverId: string) => this.backend.call<GatewayRun | null>("vpn_run", { serverId });
  readonly gatewayState = (gatewayId: string) => this.backend.call<GatewayState>("vpn_gateway_state", { gatewayId });
  readonly changePorts = (gatewayId: string, ports: number[]) => this.backend.call<VpnGateway>("change_vpn_ports", { gatewayId, ports });
  /** Loads the firewall rules and starts OpenVPN, for a gateway that stopped. */
  readonly startGateway = (gatewayId: string) => this.backend.call<void>("start_vpn_gateway", { gatewayId });
  /** `forget`: deletes only what this computer knows, for a server that is lost. */
  readonly removeGateway = (gatewayId: string, forget: boolean) => this.backend.call<void>("remove_vpn_gateway", { gatewayId, forget });
  /** A change made in the background arrives as `vpn-devices`, with the id of the gateway. */
  readonly listDevices = (gatewayId: string) => this.backend.call<VpnDevice[]>("list_vpn_devices", { gatewayId });
  /** Asks where to save its file. null when the dialog was closed. */
  readonly addDevice = (gatewayId: string, name: string) => this.backend.call<VpnDevice | null>("add_vpn_device", { gatewayId, name });
  /** False when the dialog was closed. */
  readonly renewDevice = (deviceId: string) => this.backend.call<boolean>("renew_vpn_device", { deviceId });
  readonly removeDevice = (deviceId: string) => this.backend.call<void>("revoke_vpn_device", { deviceId });
  /** Which VPN programs this computer has. */
  readonly thisComputer = () => this.backend.call<ThisComputer>("vpn_this_computer");
  readonly openProgram = (program: VpnProgram) => this.backend.call<void>("open_vpn_program", { program });
  /** Adds this computer as a device, and gives its file to the program. */
  readonly connectHere = (gatewayId: string, name: string, program: VpnProgram) => this.backend.call<VpnDevice>("connect_vpn_here", { gatewayId, name, program });
  /** A new file for the same device. */
  readonly handOverFile = (deviceId: string, program: VpnProgram) => this.backend.call<void>("hand_over_vpn_file", { deviceId, program });
  /** `waiting`: asks the gateway only once this computer has its address in the VPN. */
  readonly testConnection = (deviceId: string, waiting: boolean) => this.backend.call<ConnectionTest>("test_vpn_connection", { deviceId, waiting });
  /** A test made in the background arrives as `vpn-domains`. */
  readonly listDomains = () => this.backend.call<VpnDomain[]>("list_vpn_domains");
  /** Only looks at what leads to the domain. */
  readonly lookAtDomain = (gatewayId: string, domain: string, projectId: string | null) => this.backend.call<VpnDomainLook>("look_at_vpn_domain", { gatewayId, domain, projectId });
  /** What to put into the project, for each proxy. */
  readonly domainLines = (gatewayId: string, domain: string, inCluster: VpnInCluster | null) =>
    this.backend.call<VpnDomainLines[]>("vpn_domain_lines", { gatewayId, domain, inCluster });
  /** Only looks at what leads to the domain in a cluster. */
  readonly lookAtIngress = (gatewayId: string, clusterId: string, namespace: string, ingress: string, domain: string) =>
    this.backend.call<VpnIngressLook>("look_at_vpn_ingress", { gatewayId, clusterId, namespace, ingress, domain });
  readonly addDomain = (gatewayId: string, domain: string, projectId: string | null, inCluster: VpnInCluster | null) =>
    this.backend.call<VpnDomain>("add_vpn_domain", { gatewayId, domain, projectId, inCluster });
  readonly testDomain = (domainId: string) => this.backend.call<VpnDomain>("test_vpn_domain", { domainId });
  readonly setDomainPaths = (domainId: string, paths: string[]) => this.backend.call<VpnDomain>("set_vpn_domain_paths", { domainId, paths });
  /** Open ports that do not lead to the domain, as the person says. */
  readonly setDomainFinePorts = (domainId: string, ports: number[]) => this.backend.call<VpnDomain>("set_vpn_domain_fine_ports", { domainId, ports });
  /** How DNS would change, to the VPN or back. Empty when no provider in the app has the domain. */
  readonly domainRule = (domainId: string) => this.backend.call<VpnRulePlan>("vpn_domain_rule", { domainId });
  readonly changeDomainRule = (domainId: string, plan: VpnRulePlan) => this.backend.call<VpnDomain>("change_vpn_domain_rule", { domainId, seen: plan.changes, on: plan.on });
  readonly domainDns = (domainId: string) => this.backend.call<VpnDnsPlan[]>("vpn_domain_dns", { domainId });
  readonly changeDomainDns = (domainId: string, plan: VpnDnsPlan, back: boolean) =>
    this.backend.call<VpnDomain>("change_vpn_domain_dns", { domainId, providerId: plan.provider_id, zone: plan.zone, seen: plan.now, back });
  /** The app stops testing it. `loseDns`: also when it keeps the old DNS records. */
  readonly forgetDomain = (domainId: string, loseDns: boolean) => this.backend.call<void>("forget_vpn_domain", { domainId, loseDns });
}
