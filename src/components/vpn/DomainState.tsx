import { Tag } from "@/components/Tag";
import type { VpnDomain } from "@/types";

/** "VPN only" comes from a test, never from a saved setting. */
export function DomainState({ domain }: { domain: VpnDomain }) {
  if (domain.state === null) return <Tag tone="idle">Not tested</Tag>;
  if (domain.state === "vpn_only") return <Tag tone="fine">VPN only</Tag>;
  if (domain.state === "public") return domain.was_private ? <Tag tone="bad">Public</Tag> : <Tag tone="warn">Still public</Tag>;
  return <Tag tone="idle">Unknown</Tag>;
}
