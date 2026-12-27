import { ReactNode, useCallback, useEffect, useState } from "react";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Spinner } from "@/components/Spinner";
import { Notice, SectionTitle } from "@/components/infra/bits";
import type { SecurityFinding } from "@/types";

const LEVELS: Record<SecurityFinding["level"], { name: string; className: string }> = {
  bad: { name: "Fix this", className: "bg-badbg text-badink" },
  warning: { name: "Look at this", className: "bg-warnbg text-warnink" },
  unknown: { name: "Not known", className: "bg-well text-muted" },
  fine: { name: "Fine", className: "bg-finebg text-fineink" },
};

/** More than this many are folded. */
const SHOWN = 3;

function Items({ items }: { items: string[] }) {
  const [all, setAll] = useState(false);
  if (items.length === 0) return null;
  return (
    <div className="mt-1">
      <ul className="font-mono text-xs text-ink">
        {items.slice(0, all ? undefined : SHOWN).map((item) => (
          <li key={item} className="break-all py-0.5">
            {item}
          </li>
        ))}
      </ul>
      {items.length > SHOWN && (
        <Button size="sm" variant="secondary" className="mt-1" onClick={() => setAll(!all)}>
          {all ? "Show fewer" : `Show all ${items.length}`}
        </Button>
      )}
    </div>
  );
}

/** What a check of a server or a cluster found, the worst first. */
export function SecurityCheckCard({
  id,
  check,
  note,
  action,
}: {
  id: string;
  check: (id: string) => Promise<SecurityFinding[]>;
  note: string;
  /** What can be done about a finding. */
  action?: (finding: SecurityFinding) => ReactNode;
}) {
  const [findings, setFindings] = useState<SecurityFinding[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      setFindings(await check(id));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }, [id, check]);

  useEffect(() => {
    load();
  }, [load]);

  return (
    <Card className="p-5">
      <SectionTitle
        right={
          <Button size="sm" variant="secondary" loading={busy} onClick={load}>
            Check again
          </Button>
        }
      >
        Security check
      </SectionTitle>
      {error && <Notice kind="error">{error}</Notice>}
      {!findings && !error && <Spinner />}
      <ul className="flex flex-col gap-3">
        {findings?.map((finding) => (
          <li key={finding.title} className="flex flex-wrap items-start gap-x-4 gap-y-1">
            <span className={`w-28 shrink-0 rounded-full px-2.5 py-1 text-center text-xs font-semibold ${LEVELS[finding.level].className}`}>
              {LEVELS[finding.level].name}
            </span>
            <div className="min-w-0 flex-[1_1_16rem]">
              <p className="text-sm font-medium text-ink">{finding.title}</p>
              <p className="text-sm text-muted">{finding.detail}</p>
              <Items items={finding.items} />
            </div>
            {action?.(finding)}
          </li>
        ))}
      </ul>
      <p className="mt-4 text-xs text-muted">{note}</p>
    </Card>
  );
}
