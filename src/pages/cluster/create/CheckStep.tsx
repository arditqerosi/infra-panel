import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { Button, PageHeader } from "@/components";
import { FindingList } from "@/components/FindingList";
import { Loading } from "@/components/Loading";
import { EnvironmentTag, Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { formatBytes } from "@/lib/format";
import { CreateSteps } from "@/pages/cluster/create/CreateSteps";
import type { NewCluster } from "@/pages/cluster/create/CreateClusterPage";
import type { CheckedServer, ChosenServer, ClusterCheck, SecurityFinding } from "@/types";

interface Props {
  cluster: NewCluster;
  chosen: ChosenServer[];
  onLeaveOut: (serverId: string) => void;
  onContinue: (check: ClusterCheck) => void;
  onBack: () => void;
}

const count = (findings: SecurityFinding[], level: SecurityFinding["level"]) => findings.filter((f) => f.level === level).length;

function Result({ findings }: { findings: SecurityFinding[] }) {
  const problems = count(findings, "bad");
  const warnings = count(findings, "warning");
  const [text, look] =
    problems > 0
      ? [`${problems} problem${problems === 1 ? "" : "s"}`, "bg-badbg text-badink"]
      : warnings > 0
        ? [`${warnings} warning${warnings === 1 ? "" : "s"}`, "bg-warnbg text-warnink"]
        : ["Fine", "bg-finebg text-fineink"];
  return <span className={`whitespace-nowrap rounded-full px-2.5 py-1 text-xs font-semibold ${look}`}>{text}</span>;
}

/** Commands to run on the server, all at once. */
function CopyLines({ finding }: { finding: SecurityFinding }) {
  const [copied, setCopied] = useState(false);
  if (!finding.items.some((item) => item.startsWith("sudo "))) return null;
  return (
    <Button
      size="sm"
      variant="secondary"
      onClick={() => navigator.clipboard.writeText(finding.items.join("\n")).then(() => setCopied(true)).catch(() => setCopied(false))}
    >
      {copied ? "Copied" : "Copy the lines"}
    </Button>
  );
}

function networkText({ network, servers, slowest_ms }: ClusterCheck): string {
  const slowest = slowest_ms === null ? "" : ` Slowest answer between two servers: ${slowest_ms.toFixed(1)} ms.`;
  return network === "private"
    ? `The ${servers.length} servers use their private network for the cluster.${slowest}`
    : `The servers do not all share a private network, so they use their public addresses. What apps send each other is encrypted with WireGuard.${slowest}`;
}

/** Looks at the chosen servers, and says what has to be solved before the installation. */
export function CheckStep({ cluster, chosen, onLeaveOut, onContinue, onBack }: Props) {
  const clusterService = useService(ClusterService);
  const [check, setCheck] = useState<ClusterCheck | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [round, setRound] = useState(0);
  const [busy, setBusy] = useState(true);
  const choice = JSON.stringify(chosen);

  useEffect(() => {
    let current = true;
    setBusy(true);
    setError(null);
    clusterService
      .checkClusterServers(chosen)
      .then((result) => current && setCheck(result))
      .catch((e) => {
        if (!current) return;
        setCheck(null);
        setError(String(e));
      })
      .finally(() => current && setBusy(false));
    return () => {
      current = false;
    };
  }, [choice, round]);

  const isStopped = ({ findings }: CheckedServer) => count(findings, "bad") > 0;
  const stopped = check?.servers.filter(isStopped) ?? [];
  const toSolve = check?.servers.filter(({ findings }) => findings.length > 0) ?? [];
  const worstFirst = [...toSolve].sort((a, b) => Number(isStopped(b)) - Number(isStopped(a)));

  return (
    <div>
      <PageHeader
        title="Check the servers"
        tags={<EnvironmentTag environment={cluster.environment} />}
        note={`${cluster.name}, ${chosen.length} server${chosen.length === 1 ? "" : "s"}. The check only looks. It changes nothing.`}
      >
        <Button variant="secondary" loading={busy} onClick={() => setRound(round + 1)}>
          Check again
        </Button>
      </PageHeader>
      <CreateSteps current={1} />
      <div className="flex flex-col gap-8">
        {error && <Notice kind="error">{error}</Notice>}
        {!check && !error && <Loading />}
        {check && (
          <>
            {stopped.length > 0 && (
              <Notice kind="error">
                {stopped.map(({ name }) => name).join(", ")} cannot be used yet. Solve the problems below, or leave {stopped.length === 1 ? "it" : "them"} out.
              </Notice>
            )}
            {check.ready && <Notice>All servers can be used.</Notice>}

            <div className="overflow-x-auto">
              <table className="w-full">
                <thead>
                  <tr>
                    {["Server", "Role", "System", "Size", "Free disk", "Address", "Result"].map((name) => (
                      <th key={name} className={th}>
                        {name}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {check.servers.map((server) => (
                    <tr key={server.server_id} className="border-t border-line">
                      <td className={`${td} font-semibold`}>{server.name}</td>
                      <td className={td}>{server.role === "control" ? "Control server" : "Worker"}</td>
                      <td className={td}>{server.system ?? "–"}</td>
                      <td className={td}>{server.cores === null ? "–" : `${server.cores} core${server.cores === 1 ? "" : "s"}, ${formatBytes(server.memory)}`}</td>
                      <td className={td}>{formatBytes(server.free_disk)}</td>
                      <td className={td}>{server.address ?? "–"}</td>
                      <td className={td}>
                        <Result findings={server.findings} />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>

            {check.findings.length > 0 && (
              <section>
                <SectionTitle>All servers</SectionTitle>
                <FindingList findings={check.findings} />
              </section>
            )}

            {worstFirst.map((server) => (
              <section key={server.server_id}>
                <SectionTitle
                  right={
                    chosen.length > 1 && (
                      <Button size="sm" variant="secondary" disabled={busy} onClick={() => onLeaveOut(server.server_id)}>
                        Leave {server.name} out
                      </Button>
                    )
                  }
                >
                  {server.name}
                </SectionTitle>
                <FindingList findings={server.findings} action={(finding) => <CopyLines finding={finding} />} />
              </section>
            ))}

            {check.network && (
              <section>
                <SectionTitle>Network</SectionTitle>
                <Notice>{networkText(check)}</Notice>
              </section>
            )}
          </>
        )}
        <div className="flex flex-wrap gap-3">
          <Button disabled={busy || !check?.ready} onClick={() => check && onContinue(check)}>
            Continue
          </Button>
          <Button variant="secondary" onClick={onBack}>
            Back
          </Button>
        </div>
      </div>
    </div>
  );
}
