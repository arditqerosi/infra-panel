import { codeColors } from "@/components/CodeArea";
import { CopyButton } from "@/components/CopyButton";

/** Commands for the person to run. */
export function CommandBlock({ children }: { children: string }) {
  return (
    <div className="flex flex-col gap-2">
      <pre className="overflow-x-auto rounded-2xl p-4 font-mono text-xs leading-5" style={codeColors}>
        {children}
      </pre>
      <div className="self-end">
        <CopyButton text={children} />
      </div>
    </div>
  );
}
