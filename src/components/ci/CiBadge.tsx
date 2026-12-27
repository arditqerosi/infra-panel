import type { CiState } from "@/types";

const LOOKS: Record<Exclude<CiState, "none">, { text: string; className: string }> = {
  passed: { text: "CI passed", className: "bg-finebg text-fineink" },
  failed: { text: "CI failed", className: "bg-badbg text-badink" },
  running: { text: "CI running", className: "bg-busybg text-busyink" },
};

/** Nothing for a commit without CI. */
export function CiBadge({ state }: { state?: CiState }) {
  if (!state || state === "none") return null;
  const { text, className } = LOOKS[state];
  return <span className={`h-fit shrink-0 rounded-full px-2 py-0.5 text-xs ${className}`}>{text}</span>;
}
