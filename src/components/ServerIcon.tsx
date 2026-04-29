import { StatusDot } from "@/components/StatusDot";

type ConnectionStatus = "success" | "failed" | "pending" | "unknown";

interface Props {
  status?: ConnectionStatus;
}

export function ServerIcon({ status = "unknown" }: Props) {
  return (
    <div className="relative">
      <div className="w-12 h-12 rounded-xl bg-gradient-to-br from-emerald-400 to-cyan-500 flex items-center justify-center shadow-lg">
        <svg
          className="w-6 h-6 text-white"
          fill="none"
          stroke="currentColor"
          viewBox="0 0 24 24"
        >
          <path
            strokeLinecap="round"
            strokeLinejoin="round"
            strokeWidth={2}
            d="M5 12h14M5 12a2 2 0 01-2-2V6a2 2 0 012-2h14a2 2 0 012 2v4a2 2 0 01-2 2M5 12a2 2 0 00-2 2v4a2 2 0 002 2h14a2 2 0 002-2v-4a2 2 0 00-2-2"
          />
        </svg>
      </div>
      <span className="absolute -bottom-0.5 -right-0.5">
        <StatusDot status={status} />
      </span>
    </div>
  );
}
