import { CommandBlock } from "@/components/CommandBlock";
import type { RestoreStep } from "@/types";

/** Commands for the person to run, one server after another. */
export function StepList({ steps }: { steps: RestoreStep[] }) {
  return (
    <ol className="flex flex-col gap-4">
      {steps.map(({ title, server, commands }, i) => (
        <li key={i} className="flex flex-col gap-2">
          <p className="text-sm text-ink">
            {i + 1}. On <span className="font-semibold">{server}</span>: {title}.
          </p>
          <CommandBlock>{commands}</CommandBlock>
        </li>
      ))}
    </ol>
  );
}
