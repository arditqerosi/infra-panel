import { Button } from "@/components/Button";

export interface PaginationProps {
  /** Shown as "Page 2 of 7", or "Page 2" when the number of pages is not known. */
  page: number;
  pageCount?: number;
  /** Rows in all pages together, when known. */
  total?: number;
  /** Left out = there is no such page. */
  onPrevious?: () => void;
  onNext?: () => void;
}

/** Previous / next under a table. Renders nothing when everything fits on one page. */
export function Pagination({ page, pageCount, total, onPrevious, onNext }: PaginationProps) {
  if (!onPrevious && !onNext) return null;
  return (
    <div className="mt-3 flex items-center justify-end gap-3 text-xs text-gray-500 dark:text-gray-400">
      <span>
        Page {page}
        {pageCount ? ` of ${pageCount}` : ""}
        {total != null ? ` · ${total} rows` : ""}
      </span>
      <Button size="sm" variant="secondary" disabled={!onPrevious} onClick={onPrevious}>
        Previous
      </Button>
      <Button size="sm" variant="secondary" disabled={!onNext} onClick={onNext}>
        Next
      </Button>
    </div>
  );
}
