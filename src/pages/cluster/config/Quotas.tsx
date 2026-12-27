import { useMemo } from "react";
import { useService } from "@/di";
import { ClusterObjectsService } from "@/services/cluster-objects.service";
import { Pagination } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { Notice, SectionTitle, UsageBar, td, th } from "@/components/infra/bits";
import { usePaged } from "@/lib/usePaged";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import type { LimitInfo, QuotaInfo, QuotaUse, Quotas as QuotaList } from "@/types";

type Row = QuotaUse & Pick<QuotaInfo, "namespace" | "name" | "scopes">;

function Use({ row }: { row: Row }) {
  if (row.used == null) return <span className="text-muted">Not counted yet, {row.allowed} allowed</span>;
  const label = `${row.used} of ${row.allowed}`;
  // A quota of 0 forbids the resource: there is nothing to fill.
  if (row.percent == null) return <span>{label}</span>;
  return <UsageBar value={Math.min(100, row.percent)} label={`${label} (${Math.round(row.percent)}%)`} />;
}

function QuotaTable({ quotas }: { quotas: QuotaInfo[] }) {
  const rows = useMemo<Row[]>(
    () =>
      quotas
        .flatMap(({ uses, namespace, name, scopes }) => uses.map((use) => ({ ...use, namespace, name, scopes })))
        .sort((a, b) => Number(b.near_full) - Number(a.near_full)),
    [quotas],
  );
  const pages = usePaged(rows);
  return (
    <section>
      <SectionTitle
        right={<SearchInput className="w-56" placeholder="Search quotas" value={pages.search} onChange={pages.setSearch} />}
      >
        Quotas
      </SectionTitle>
      {rows.length === 0 ? (
        <p className="text-sm text-muted">No quota in the shown namespaces: they can use all that the nodes have.</p>
      ) : (
        <table className="w-full">
          <thead>
            <tr>
              <th className={th}>Namespace</th>
              <th className={th}>Resource</th>
              <th className={`${th} w-64`}>Used of allowed</th>
              <th className={th}>State</th>
            </tr>
          </thead>
          <tbody>
            {pages.shown.map((row) => (
              <tr key={`${row.namespace}/${row.name}/${row.resource}`} className="border-t border-line">
                <td className={td}>
                  <span className="font-medium">{row.namespace}</span>
                  <span className="block text-xs text-muted">{[row.name, ...row.scopes].join(" · ")}</span>
                </td>
                <td className={`${td} font-mono text-xs`}>{row.resource}</td>
                <td className={td}>
                  <Use row={row} />
                </td>
                <td className={td}>
                  {!row.near_full ? (
                    <span className="text-muted">–</span>
                  ) : row.percent! >= 100 ? (
                    <span className="font-medium text-badink">Full: nothing new can use it</span>
                  ) : (
                    <span className="font-medium text-warnink">Almost full</span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <Pagination {...pages.pager} />
    </section>
  );
}

function LimitTable({ limits }: { limits: LimitInfo[] }) {
  const pages = usePaged(limits);
  return (
    <section>
      <SectionTitle
        right={<SearchInput className="w-56" placeholder="Search limits" value={pages.search} onChange={pages.setSearch} />}
      >
        Limit ranges
      </SectionTitle>
      {limits.length === 0 ? (
        <p className="text-sm text-muted">No limit range in the shown namespaces.</p>
      ) : (
        <table className="w-full">
          <thead>
            <tr>
              <th className={th}>Namespace</th>
              <th className={th}>For each</th>
              <th className={th}>Resource</th>
              <th className={th}>At least</th>
              <th className={th}>At most</th>
              <th className={th}>Request when none is set</th>
              <th className={th}>Limit when none is set</th>
              <th className={th}>Limit per request</th>
            </tr>
          </thead>
          <tbody>
            {pages.shown.map((row) => (
              <tr key={`${row.namespace}/${row.name}/${row.kind}/${row.resource}`} className="border-t border-line">
                <td className={td}>
                  <span className="font-medium">{row.namespace}</span>
                  <span className="block text-xs text-muted">{row.name}</span>
                </td>
                <td className={td}>{row.kind}</td>
                <td className={`${td} font-mono text-xs`}>{row.resource}</td>
                <td className={td}>{row.min ?? "–"}</td>
                <td className={td}>{row.max ?? "–"}</td>
                <td className={td}>{row.default_request ?? "–"}</td>
                <td className={td}>{row.default_limit ?? "–"}</td>
                <td className={td}>{row.max_ratio ? `${row.max_ratio} times at most` : "–"}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <Pagination {...pages.pager} />
    </section>
  );
}

export function Quotas({ clusterId }: { clusterId: string }) {
  const clusterObjectsService = useService(ClusterObjectsService);
  const { data, error } = useLoad<QuotaList>(() => clusterObjectsService.listQuotas(clusterId), [clusterId]);
  if (!data) return <Loading error={error} />;
  return (
    <div className="flex flex-col gap-10">
      {data.errors.length > 0 && <Notice kind="error">{data.errors.join("\n")}</Notice>}
      {data.quotas && <QuotaTable quotas={data.quotas} />}
      {data.limits && <LimitTable limits={data.limits} />}
    </div>
  );
}
