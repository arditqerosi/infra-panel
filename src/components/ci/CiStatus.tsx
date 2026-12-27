import type { CiState } from "@/types";

const COLORS: Record<CiState, { dot: string; text: string }> = {
  passed: { dot: "bg-fine", text: "text-fineink" },
  failed: { dot: "bg-bad", text: "text-badink" },
  running: { dot: "bg-busy animate-pulse", text: "text-busyink" },
  none: { dot: "bg-muted", text: "text-muted" },
};

/** The color says how it went, the text is the host's own word. */
export function CiStatus({ state, detail, small = false }: { state: CiState; detail: string; small?: boolean }) {
  const color = COLORS[state];
  return (
    <span className={`inline-flex w-32 shrink-0 items-center gap-1.5 ${small ? "text-xs" : "text-sm"}`}>
      <span className={`shrink-0 rounded-full ${small ? "h-1.5 w-1.5" : "h-2.5 w-2.5"} ${color.dot}`} />
      <span className={`font-medium ${color.text}`}>{detail.replace(/_/g, " ")}</span>
    </span>
  );
}
