import type { Danger } from "@/types";

const LOOKS: Record<Danger, [string, string]> = {
  data: ["Data can be lost", "bg-badbg text-badink"],
  stops: ["Stops", "bg-badbg text-badink"],
  weaker: ["Weaker", "bg-warnbg text-warnink"],
};

export function DangerTag({ danger }: { danger: Danger }) {
  const [text, look] = LOOKS[danger];
  return <span className={`whitespace-nowrap rounded-full px-2.5 py-1 text-xs font-semibold ${look}`}>{text}</span>;
}
