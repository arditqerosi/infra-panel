import { Tag } from "@/components/Tag";
import type { VpnGateway } from "@/types";

const STATES = {
  ready: ["fine", "Installed"],
  installing: ["busy", "Installing"],
  removing: ["busy", "Removing"],
  failed: ["bad", "Not finished"],
} as const;

export function GatewayStatus({ status }: { status: VpnGateway["status"] }) {
  const [tone, text] = STATES[status];
  return <Tag tone={tone}>{text}</Tag>;
}

/** What the VPN leads to, in one sentence. */
export function leadsTo({ name, routes }: VpnGateway): string {
  return routes.length === 0 ? `Leads to the websites on ${name}.` : `Leads to ${name} and to ${routes.join(", ")}.`;
}
