import { Tag } from "@/components/Tag";
import { GITOPS_STATES } from "@/lib/gitops";
import type { GitopsObject } from "@/types";

export function StateTags({ item }: { item: GitopsObject }) {
  const { text, tone } = GITOPS_STATES[item.state];
  return (
    <span className="inline-flex flex-wrap gap-1.5">
      <Tag tone={tone}>{text}</Tag>
      {item.paused && <Tag tone="warn">paused</Tag>}
    </span>
  );
}
