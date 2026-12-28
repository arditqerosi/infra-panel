import { ReactNode, useCallback, useEffect, useState } from "react";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { FindingList } from "@/components/FindingList";
import { Spinner } from "@/components/Spinner";
import { Notice, SectionTitle } from "@/components/infra/bits";
import type { SecurityFinding } from "@/types";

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
      {findings && <FindingList findings={findings} action={action} />}
      <p className="mt-4 text-xs text-muted">{note}</p>
    </Card>
  );
}
