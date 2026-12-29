import { useEffect, useState } from "react";
import { useService } from "@/di";
import { AppService } from "@/services/app.service";
import { Button, Card, Pagination, Spinner } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { PAGE_SIZE, pagerOf } from "@/lib/usePaged";
import type { AuditPage } from "@/types";

/** What was done from the app on one thing: a cluster, or a domain. */
export function AuditLog({ scopeId }: { scopeId: string }) {
  const appService = useService(AppService);
  const [found, setFound] = useState<AuditPage | null>(null);
  const [page, setPage] = useState(1);
  const [search, setSearch] = useState("");
  const [error, setError] = useState<string | null>(null);

  function load() {
    appService
      .listAudit(scopeId, PAGE_SIZE, (page - 1) * PAGE_SIZE, search)
      .then(setFound)
      .catch((e) => setError(String(e)));
  }
  useEffect(load, [scopeId, page, search]);

  if (error) return <Notice kind="error">{error}</Notice>;
  if (!found) return <Spinner />;
  const entries = found.entries;

  return (
    <Card flat className="-m-1 overflow-x-auto p-1">
      <SectionTitle
        right={
          <div className="flex items-center gap-2">
            <SearchInput
              className="w-64"
              placeholder="Search action, target, detail"
              value={search}
              onChange={(text) => {
                setSearch(text);
                setPage(1);
              }}
            />
            <Button size="sm" variant="secondary" onClick={load}>
              Reload
            </Button>
          </div>
        }
      >
        What was done from this panel
      </SectionTitle>
      {found.total === 0 && search ? (
        <p className="text-sm text-muted">Nothing matches the search.</p>
      ) : found.total === 0 ? (
        <p className="text-sm text-muted">Nothing yet. Every change made from here is written down, with its result.</p>
      ) : (
        <table className="w-full">
          <thead>
            <tr>
              <th className={th}>When</th>
              <th className={th}>Action</th>
              <th className={th}>On</th>
              <th className={th}>Detail</th>
              <th className={th}>Result</th>
            </tr>
          </thead>
          <tbody>
            {entries.map((entry) => (
              <tr key={entry.id} className="border-t border-line">
                <td className={`${td} whitespace-nowrap`}>{formatTime(entry.at)}</td>
                <td className={td}>{entry.action}</td>
                <td className={`${td} font-mono text-xs`}>{entry.target}</td>
                <td className={`${td} font-mono text-xs`}>{entry.detail ?? ""}</td>
                <td className={td}>
                  {entry.ok ? <span className="text-fineink">ok</span> : <span className="text-badink" title={entry.error ?? ""}>failed: {entry.error}</span>}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <Pagination {...pagerOf(page, found.total, PAGE_SIZE, setPage)} />
    </Card>
  );
}
