import type { ChartSource, PackageNews } from "@/types";

export interface NewsText {
  text: string;
  level: "fine" | "warn" | "idle";
  /** The person can say where it came from. */
  asksSource?: boolean;
}

/** Whether a package has a newer version, for people. Never "newest" when nobody could tell. */
export function newsText(news: PackageNews): NewsText {
  if (news.standing === "newer") {
    return { text: news.large_jump ? `${news.newest}, a large step` : `${news.newest}`, level: "warn" };
  }
  switch (news.standing) {
    case "newest":
      return { text: news.deprecated ? "Newest, but its maker gave it up" : "Newest", level: news.deprecated ? "warn" : "fine" };
    case "source_not_known":
      return { text: news.problem ?? "Nobody noted where it came from", level: "idle", asksSource: true };
    case "source_not_listed":
      return { text: `Its source is not in your list: ${news.source?.source}`, level: "idle", asksSource: true };
    case "chart_not_there":
      return { text: "Its source no longer has it", level: "warn", asksSource: true };
    case "not_known":
      return { text: news.problem ? `Not known: ${news.problem}` : "Not known", level: "warn" };
  }
}

/** One sentence about newer versions, or null when there are none. */
export function newsSummary(all: PackageNews[]): string | null {
  const count = all.filter((news) => news.standing === "newer").length;
  if (count === 0) return null;
  return count === 1 ? "One package has a newer version." : `${count} packages have a newer version.`;
}

/** What is worth knowing about a source before trusting it. */
export function sourceTrouble(source: ChartSource): string | null {
  if (source.error) return source.error;
  if (source.quiet) return "Nothing new for more than a year. Look whether its maker still takes care of it.";
  return null;
}
