import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ServerService } from "@/services/server.service";
import { Select } from "@/components/Select";
import type { Server } from "@/types";

interface Props {
  value: string;
  onChange: (serverId: string) => void;
  /** The server that is edited: it cannot be its own jump server. */
  serverId?: string;
}

/** The server another one is reached through, for one that has no address on the internet. */
export function JumpServerSelect({ value, onChange, serverId }: Props) {
  const serverService = useService(ServerService);
  const [servers, setServers] = useState<Server[]>([]);

  useEffect(() => {
    serverService.listServers().then(setServers).catch(() => {});
  }, []);

  const others = servers.filter((server) => server.id !== serverId);
  if (others.length === 0) return null;
  return (
    <Select
      label="Connect through"
      value={value}
      onChange={onChange}
      options={[{ value: "", label: "Directly" }, ...others.map((s) => ({ value: s.id, label: s.name }))]}
      hint="A jump server, when this one is only reachable from there. The host is then the address as that server sees it."
    />
  );
}
