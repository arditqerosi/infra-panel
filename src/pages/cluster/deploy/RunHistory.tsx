import { Card, Pagination } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { SectionTitle, StatusBadge, td, th } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { PAGE_SIZE, pagerOf } from "@/lib/usePaged";
import type { PipelineRun } from "@/types";

interface RunHistoryProps {
  runs: PipelineRun[];
  total: number;
  page: number;
  search: string;
  onSearch: (text: string) => void;
  onPage: (page: number) => void;
  onOpen: (runId: string) => void;
}

/** The runs of this panel, newest first. */
export function RunHistory({ runs, total, page, search, onSearch, onPage, onOpen }: RunHistoryProps) {
  return (
    <Card flat className="-m-1 overflow-x-auto p-1">
      <SectionTitle
        right={
          <SearchInput
            className="w-64"
            placeholder="Search version, kind, result"
            value={search}
            onChange={onSearch}
          />
        }
      >
        History
      </SectionTitle>
      {total === 0 ? (
        <p className="text-sm text-muted">{search ? "Nothing matches the search." : "Nothing was run from this panel yet."}</p>
      ) : (
        <table className="w-full">
          <thead>
            <tr>
              <th className={th}>When</th>
              <th className={th}>What</th>
              <th className={th}>Version</th>
              <th className={th}>Result</th>
            </tr>
          </thead>
          <tbody>
            {runs.map((run) => (
              <tr key={run.id} className="border-t border-line cursor-pointer hover:bg-well" onClick={() => onOpen(run.id)}>
                <td className={`${td} whitespace-nowrap`}>{formatTime(run.started_at)}</td>
                <td className={td}>{run.kind}</td>
                <td className={`${td} font-mono text-xs`}>{run.version.slice(0, 12)}</td>
                <td className={td}>
                  <StatusBadge status={run.status} detail={run.error} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <Pagination {...pagerOf(page, total, PAGE_SIZE, onPage)} />
    </Card>
  );
}
