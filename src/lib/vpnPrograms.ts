import type { ConnectionTest, VpnDevice, VpnGateway, VpnProgram } from "@/types";

interface Program {
  name: string;
  about: string;
  /** Empty: it cannot connect to a gateway of this app. */
  download: string;
  recommended?: boolean;
}

export const PROGRAMS: Record<VpnProgram, Program> = {
  connect: {
    name: "OpenVPN Connect",
    about: "From the makers of OpenVPN. Free, for Mac, Windows, iPhone and Android.",
    download: "https://openvpn.net/client/",
    recommended: true,
  },
  tunnelblick: { name: "Tunnelblick", about: "Free and open source, for Mac only.", download: "https://tunnelblick.net/downloads.html" },
  gui: { name: "OpenVPN GUI", about: "The program of the OpenVPN community, for Windows.", download: "https://openvpn.net/community/" },
  aws: { name: "AWS VPN Client", about: "Works only with the VPN service of Amazon, not with your own gateway.", download: "" },
  openvpn: { name: "OpenVPN", about: "The package openvpn of your system. Install it with your package manager, for example: sudo apt install openvpn", download: "https://openvpn.net/community/" },
};

export const canConnect = (program: VpnProgram) => PROGRAMS[program].download !== "";

/** What stands between this computer and the gateway, in words. Null while there is nothing to say. */
export function whyNotConnected(test: ConnectionTest, device: VpnDevice, gateway: VpnGateway): string | null {
  if (test.connected) return null;
  if (!test.address) return "This computer has no address in the VPN, so the VPN is not connected.";
  if (test.address !== device.address) {
    return `This computer has the address ${test.address}, not ${device.address}. It is connected with another file, or it is in another network that also uses ${gateway.subnet}.`;
  }
  if (test.ping_error) return `The VPN is connected, but whether ${gateway.name} answers through it could not be tested. ${test.ping_error}`;
  if (!test.reached) return `The VPN is connected, but ${gateway.name} does not answer through it.`;
  if (test.gateway_error) return `This computer reaches ${gateway.name} through the VPN, but the app could not ask ${gateway.name} who is connected. ${test.gateway_error}`;
  if (test.seen === null) return `This computer reaches ${gateway.name} through the VPN, but OpenVPN did not say who is connected. Test again.`;
  return `This computer reaches ${gateway.name}, but ${gateway.name} does not list this device. Test again in a moment.`;
}
