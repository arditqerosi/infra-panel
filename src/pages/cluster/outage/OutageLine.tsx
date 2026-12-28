import { Link } from "react-router-dom";
import { serious, seriousText } from "@/pages/cluster/outage/serious";
import type { OutageReport } from "@/types";

/** One line about the whole check, with the way to it. */
export function OutageLine({ clusterId, report }: { clusterId: string; report: OutageReport }) {
  const bad = report.only_server !== null || serious(report) > 0;
  return (
    <p className="text-sm text-muted">
      <Link to={`/clusters/${clusterId}/outage`} className="font-medium text-ink underline">
        If a server dies
      </Link>
      : <span className={bad ? "text-warnink" : ""}>{seriousText(report)}</span>
    </p>
  );
}
