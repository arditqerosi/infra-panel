import { Notice } from "@/components/infra/bits";
import { fateText, type Guarded } from "@/lib/gitops";
import type { GuardedChange } from "@/types";

/** Says before a change what Argo CD or Flux does with it. Shows nothing where neither is involved. */
export function FateNotice({ guarded, change }: { guarded: Guarded; change: GuardedChange }) {
  const fate = fateText(guarded, change);
  return fate && <Notice kind={fate.kind}>{fate.text}</Notice>;
}
