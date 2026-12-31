import { Notice } from "@/components/infra/bits";
import type { Workload } from "@/types";

const NAMED = 5;

/** Two ways to deploy the same workload undo each other. */
export function ManagedNotice({ workloads }: { workloads: Workload[] }) {
  const managed = workloads.filter((workload) => workload.managed_by);
  if (managed.length === 0) return null;
  const tools = [...new Set(managed.map((workload) => workload.managed_by))].join(" and ");
  const names = managed.slice(0, NAMED).map((workload) => workload.name).join(", ");
  const more = managed.length > NAMED ? ` and ${managed.length - NAMED} more` : "";
  return (
    <Notice kind="warning">
      {`${tools} already deploys workloads that are shown here from git: ${names}${more}. If this pipeline changes the same ones, the two undo each other. Use one way for each workload.`}
    </Notice>
  );
}
