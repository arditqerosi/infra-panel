type Status = "success" | "failed" | "pending" | "unknown";

interface Props {
  status: Status;
  size?: "sm" | "md";
}

const statusColors: Record<Status, string> = {
  success: "bg-fine",
  failed: "bg-bad",
  pending: "bg-busy animate-pulse",
  unknown: "bg-muted",
};

const statusTitles: Record<Status, string> = {
  success: "No problems",
  failed: "Something is wrong",
  pending: "Testing...",
  unknown: "Not checked",
};

const sizeClasses = {
  sm: "w-2.5 h-2.5",
  md: "w-3.5 h-3.5",
};

export function StatusDot({ status, size = "md" }: Props) {
  return (
    <span
      className={`block ${sizeClasses[size]} rounded-full border-2 border-sheet ${statusColors[status]}`}
      title={statusTitles[status]}
    />
  );
}
