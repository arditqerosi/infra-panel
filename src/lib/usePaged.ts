import { useMemo, useState } from "react";
import type { PaginationProps } from "@/components/Pagination";

export const PAGE_SIZE = 25;

/** What `Pagination` needs for page `page` (from 1) of `total` rows. */
export function pagerOf(page: number, total: number, size: number, go: (page: number) => void): PaginationProps {
  const pageCount = Math.max(1, Math.ceil(total / size));
  return {
    page,
    pageCount,
    total,
    onPrevious: page > 1 ? () => go(page - 1) : undefined,
    onNext: page < pageCount ? () => go(page + 1) : undefined,
  };
}

export interface Paged<T> {
  /** The rows of the current page. */
  shown: T[];
  pager: PaginationProps;
  /** For a `SearchInput` over the list. */
  search: string;
  setSearch: (search: string) => void;
}

/**
 * Pages and a search over rows that are already in memory.
 * The search looks in every field of a row (its JSON), so a screen needs no matching code of its own.
 */
export function usePaged<T>(rows: T[], size: number = PAGE_SIZE): Paged<T> {
  const [wanted, setWanted] = useState(1);
  const [search, setSearch] = useState("");
  const found = useMemo(() => {
    const text = search.trim().toLowerCase();
    return text ? rows.filter((row) => JSON.stringify(row).toLowerCase().includes(text)) : rows;
  }, [rows, search]);
  // The list may shrink under the reader (a search, a live update): stay on the last page that exists.
  const page = Math.min(wanted, Math.max(1, Math.ceil(found.length / size)));
  return {
    shown: found.slice((page - 1) * size, page * size),
    pager: pagerOf(page, found.length, size, setWanted),
    search,
    setSearch,
  };
}
