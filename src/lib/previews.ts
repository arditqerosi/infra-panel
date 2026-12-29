import type { Preview, PreviewNews } from "@/types";

const DAY = 24 * 60 * 60 * 1000;

export const PREVIEW_STATES: Record<Preview["state"], { tone: "fine" | "busy" | "bad" | "idle"; text: string }> = {
  starting: { tone: "busy", text: "Starting" },
  running: { tone: "busy", text: "Steps run" },
  ready: { tone: "fine", text: "Ready" },
  failed: { tone: "bad", text: "Failed" },
  removing: { tone: "idle", text: "Being removed" },
};

/** Something is still happening, so it is worth asking again soon. */
export const isMoving = (state: Preview["state"]) => state === "starting" || state === "running" || state === "removing";

export function endsIn(until: string | null, now = Date.now()): string {
  const end = until ? Date.parse(until) : NaN;
  if (Number.isNaN(end)) return "No end date";
  const left = end - now;
  if (left <= 0) return "Time is over";
  if (left < DAY) return "Within a day";
  const days = Math.round(left / DAY);
  return days === 1 ? "In 1 day" : `In ${days} days`;
}

export type BranchNews = "unknown" | "gone" | "newest" | { newer: number | null };

export function branchNews(copy: Pick<Preview, "branch" | "version">, news: PreviewNews | null): BranchNews {
  const found = news?.[`${copy.branch} ${copy.version}`];
  if (found === undefined) return "unknown";
  if (found === null) return "gone";
  return found[0] === copy.version ? "newest" : { newer: found[1] };
}

export function newsWords(news: BranchNews): string {
  if (news === "unknown") return "";
  if (news === "gone") return "The branch is gone";
  if (news === "newest") return "Newest version";
  if (!news.newer) return "The branch has another version";
  return news.newer === 1 ? "1 commit newer" : `${news.newer} commits newer`;
}

/** How long a step took. */
export function took(started: string | null, finished: string | null): string {
  if (!started || !finished) return "";
  const seconds = Math.max(0, Math.round((Date.parse(finished) - Date.parse(started)) / 1000));
  return seconds < 60 ? `${seconds} s` : `${Math.floor(seconds / 60)} min ${seconds % 60} s`;
}
