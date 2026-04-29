type Status = "success" | "failed" | "pending" | "unknown";

interface Props {
  status: Status;
  size?: "sm" | "md";
}

const statusColors: Record<Status, string> = {
  success: "bg-green-500",
  failed: "bg-red-500",
  pending: "bg-yellow-500 animate-pulse",
  unknown: "bg-gray-400",
};

const statusTitles: Record<Status, string> = {
  success: "Connected",
  failed: "Connection failed",
  pending: "Testing...",
  unknown: "Not tested",
};

const sizeClasses = {
  sm: "w-2.5 h-2.5",
  md: "w-3.5 h-3.5",
};

export function StatusDot({ status, size = "md" }: Props) {
  return (
    <span
      className={`block ${sizeClasses[size]} rounded-full border-2 border-white dark:border-gray-800 ${statusColors[status]}`}
      title={statusTitles[status]}
    />
  );
}
