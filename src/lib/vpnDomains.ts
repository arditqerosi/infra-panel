import type { VpnAnswer, VpnGateway, VpnWay } from "@/types";

/** Two parts, with `www.` in front, or two parts under an ending like co.uk. A guess, so it only asks. */
export function isMainDomain(domain: string): boolean {
  const parts = domain.replace(/^www\./, "").split(".").filter(Boolean);
  const short = parts.length === 3 && parts[2].length === 2 && ["co", "com", "net", "org", "gov", "edu", "ac"].includes(parts[1]);
  return parts.length === 2 || short;
}

export function answerText(answer: VpnAnswer): string {
  switch (answer.kind) {
    case "answers":
      return `Answers, ${answer.status}`;
    case "only_https":
      return "Only leads to HTTPS";
    case "refuses":
      return `Refused. ${answer.why}`;
    case "silent":
      return "No answer";
    case "not_known":
      return `Not known. ${answer.why}`;
  }
}

/** Where the name has to lead: the first address of the VPN, or an address of the cluster. */
export function vpnTarget(gateway: VpnGateway, way: VpnWay | null): string {
  return way?.target ?? gateway.subnet.replace(/\.0\/24$/, ".1");
}
