import { codeBox, codeColors } from "@/components/CodeArea";
import type { DiffLine } from "@/lib/lineDiff";

const LINE = {
  same: { sign: "  ", className: "" },
  added: { sign: "+ ", className: "bg-green-500/20 text-green-300" },
  removed: { sign: "- ", className: "bg-red-500/20 text-red-300" },
};

/** What `changedLines` found; `null` marks a gap. */
export function DiffLines({ lines, className = "" }: { lines: (DiffLine | null)[]; className?: string }) {
  return (
    <div className={`${codeBox} ${className}`} style={codeColors}>
      {lines.length === 0 && "No changes."}
      {lines.map((line, index) =>
        line ? (
          <div key={index} className={LINE[line.kind].className}>
            {LINE[line.kind].sign}
            {line.text}
          </div>
        ) : (
          <div key={index} className="opacity-50">
            …
          </div>
        ),
      )}
    </div>
  );
}
