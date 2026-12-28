import { useState } from "react";
import { Tabs } from "@/components/Tabs";
import { Notice } from "@/components/infra/bits";
import type { ServerFate } from "@/types";

function Names({ title, names }: { title: string; names: string[] }) {
  if (names.length === 0) return null;
  return (
    <div className="min-w-0 rounded-2xl bg-well px-4 py-3">
      <p className="text-sm text-muted">
        {title} ({names.length})
      </p>
      <ul className="mt-1 max-h-40 overflow-auto text-sm text-ink">
        {names.map((name) => (
          <li key={name} className="break-all">
            {name}
          </li>
        ))}
      </ul>
    </div>
  );
}

/** One server at a time: what stops with it. */
export function ServerFates({ fates }: { fates: ServerFate[] }) {
  const [node, setNode] = useState(fates[0].node);
  const fate = fates.find((one) => one.node === node) ?? fates[0];
  return (
    <div className="flex flex-col gap-4">
      <div>
        <Tabs tabs={fates.map((one) => [one.node, one.node] as const)} value={fate.node} onChange={setNode} />
      </div>
      <Notice kind={fate.danger === null ? "info" : fate.danger === "weaker" ? "warning" : "error"}>{fate.summary}</Notice>
      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
        <Names title="Stay away" names={fate.stays_away} />
        <Names title="Away for about 5 minutes" names={fate.away} />
        <Names title="Data that is only there" names={fate.data} />
        <Names title="Domains that point only there" names={fate.domains} />
        <Names title="Lose a copy and go on" names={fate.weaker} />
      </div>
    </div>
  );
}
