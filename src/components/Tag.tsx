import { ReactNode } from "react";

const TONES = {
  fine: "bg-finebg text-fineink",
  busy: "bg-busybg text-busyink",
  warn: "bg-warnbg text-warnink",
  bad: "bg-badbg text-badink",
  idle: "bg-well text-muted",
};

/** A state in one or two words. */
export function Tag({ tone, children }: { tone: keyof typeof TONES; children: ReactNode }) {
  return <span className={`whitespace-nowrap rounded-full px-2.5 py-1 text-xs font-semibold ${TONES[tone]}`}>{children}</span>;
}
