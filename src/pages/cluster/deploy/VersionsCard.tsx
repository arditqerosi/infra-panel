import type { ReactNode } from "react";
import { Button, Card, Pagination, Spinner } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { Notice, SectionTitle, td } from "@/components/infra/bits";
import { formatAge } from "@/lib/format";
import type { Paged } from "@/lib/usePaged";
import type { Version } from "@/types";

interface VersionsCardProps {
  /** The profile says where the versions come from. */
  listed: boolean;
  versions: Version[] | null;
  error: string | null;
  pages: Paged<Version>;
  selected: Version | null;
  onSelect: (version: Version) => void;
  onReload: () => void;
  children: ReactNode;
}

/** What can be deployed; `children`: the chosen version. */
export function VersionsCard({ listed, versions, error, pages, selected, onSelect, onReload, children }: VersionsCardProps) {
  return (
    <Card flat className="-m-1 overflow-x-auto p-1">
      <SectionTitle
        right={
          listed && (
            <div className="flex items-center gap-2">
              <SearchInput className="w-56" placeholder="Search versions" value={pages.search} onChange={pages.setSearch} />
              <Button size="sm" variant="secondary" onClick={onReload}>
                Reload
              </Button>
            </div>
          )
        }
      >
        Versions
      </SectionTitle>
      {!listed ? (
        <Notice>The profile has no `versions` section, so the panel cannot list what can be deployed.</Notice>
      ) : error ? (
        <Notice kind="error">{error}</Notice>
      ) : !versions ? (
        <Spinner />
      ) : (
        <div>
          <table className="w-full">
            <tbody>
              {pages.shown.map((version) => (
                <tr
                  key={version.id}
                  className={`border-t border-line cursor-pointer ${selected?.id === version.id ? "bg-soft" : "hover:bg-well"}`}
                  onClick={() => onSelect(version)}
                >
                  <td className={`${td} font-mono text-xs whitespace-nowrap`}>{version.label}</td>
                  <td className={td}>
                    {version.subject}
                    {version.current && <span className="ml-2 text-xs px-2 py-0.5 rounded-full bg-tag text-tagink">checked out</span>}
                  </td>
                  <td className={`${td} whitespace-nowrap`}>{version.author}</td>
                  <td className={`${td} whitespace-nowrap`}>{formatAge(version.at)} ago</td>
                </tr>
              ))}
            </tbody>
          </table>
          <Pagination {...pages.pager} />
        </div>
      )}

      {children}
    </Card>
  );
}
