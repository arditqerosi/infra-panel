import { packageState } from "@/lib/packageState";
import type { HelmRelease } from "@/types";

const COLORS = { fine: "text-fineink", warn: "text-warnink", bad: "text-badink", idle: "text-muted" };

export function StateText({ version }: { version: HelmRelease }) {
  const { text, level } = packageState(version);
  return <span className={`font-medium ${COLORS[level]}`}>{text}</span>;
}
