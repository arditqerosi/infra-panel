import { codeColors } from "@/components/CodeArea";
import { CopyButton } from "@/components/CopyButton";
import type { RestoreStep } from "@/types";

/** Commands for the person to run, one server after another. */
export function StepList({ steps }: { steps: RestoreStep[] }) {
  return (
    <ol className="flex flex-col gap-4">
      {steps.map(({ title, server, commands }, i) => (
        <li key={i} className="flex flex-col gap-2">
          <div className="flex items-center justify-between gap-3">
            <p className="text-sm text-ink">
              {i + 1}. On <span className="font-semibold">{server}</span>: {title}.
            </p>
            <CopyButton text={commands} />
          </div>
          <pre className="overflow-x-auto rounded-2xl p-4 font-mono text-xs leading-5" style={codeColors}>
            {commands}
          </pre>
        </li>
      ))}
    </ol>
  );
}
