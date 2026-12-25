import { IconTile } from "@/components/Icon";
import { StatusDot } from "@/components/StatusDot";

type ConnectionStatus = "success" | "failed" | "pending" | "unknown";

interface Props {
  status?: ConnectionStatus;
}

export function ServerIcon({ status = "unknown" }: Props) {
  return (
    <div className="relative">
      <IconTile name="servers" />
      <span className="absolute -bottom-0.5 -right-0.5">
        <StatusDot status={status} />
      </span>
    </div>
  );
}
