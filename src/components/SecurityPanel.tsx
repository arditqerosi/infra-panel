import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ServerUpkeepService } from "@/services/server-upkeep.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Country, CountrySource } from "@/components/Country";
import { ImageScanCard } from "@/components/ImageScanCard";
import { InstallUpdatesModal } from "@/components/InstallUpdatesModal";
import { RestartServerButton } from "@/components/RestartServer";
import { RunCard } from "@/components/RunCard";
import { SecurityCheckCard } from "@/components/SecurityCheckCard";
import { SignInKeysCard } from "@/components/SignInKeysCard";
import { Spinner } from "@/components/Spinner";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { useServerRun } from "@/lib/useServerRun";
import type { SecurityFinding, SignIns, UpdatesRun } from "@/types";

const SHOWN = 10;

/** The log of a server has its own way to write a time. */
function logTime(text: string): string {
  return /^\d{4}-/.test(text) ? formatTime(text.replace(/([+-]\d\d)(\d\d)$/, "$1:$2")) : text;
}

function SignInsCard({ serverId }: { serverId: string }) {
  const serverUpkeepService = useService(ServerUpkeepService);
  const [found, setFound] = useState<SignIns | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [all, setAll] = useState(false);

  useEffect(() => {
    serverUpkeepService.listSignIns(serverId).then(setFound).catch((e) => setError(String(e)));
  }, [serverId]);

  const tries = found?.refused.reduce((sum, attempts) => sum + attempts.count, 0) ?? 0;

  return (
    <Card className="p-5">
      <SectionTitle>Sign-ins in the last 7 days</SectionTitle>
      {error && <Notice kind="error">{error}</Notice>}
      {!found && !error && <Spinner />}
      {found && (
        <div className="flex flex-col gap-6">
          <div className="overflow-x-auto">
            {found.accepted.length === 0 ? (
              <p className="text-sm text-muted">Nobody signed in, as far as the log goes back.</p>
            ) : (
              <table className="w-full">
                <thead>
                  <tr>
                    <th className={th}>User</th>
                    <th className={th}>From</th>
                    <th className={th}>Country</th>
                    <th className={th}>With</th>
                    <th className={th}>Times</th>
                    <th className={th}>Last</th>
                  </tr>
                </thead>
                <tbody>
                  {found.accepted.map((signIn) => (
                    <tr key={`${signIn.user} ${signIn.address} ${signIn.method}`} className="border-t border-line">
                      <td className={td}>{signIn.user}</td>
                      <td className={`${td} font-mono text-xs`}>
                        {signIn.address}
                        {signIn.new && <span className="ml-2 rounded-full bg-warnbg px-2 py-0.5 font-sans font-semibold text-warnink">new address</span>}
                      </td>
                      <td className={td}><Country code={signIn.country} /></td>
                      <td className={td}>{signIn.method === "publickey" ? "key" : signIn.method}</td>
                      <td className={td}>{signIn.count}</td>
                      <td className={td}>{logTime(signIn.last)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
          <div>
            <h4 className="mb-1 font-semibold text-ink">
              {tries === 0 ? "No failed tries" : `${tries} failed tries from ${found.refused.length} addresses`}
            </h4>
            {tries > 0 && (
              <>
                <p className="mb-2 text-sm text-muted">Normal for a server on the internet, and harmless when only keys can sign in.</p>
                <table className="w-full">
                  <tbody>
                    {found.refused.slice(0, all ? undefined : SHOWN).map((attempts) => (
                      <tr key={attempts.address} className="border-t border-line">
                        <td className={`${td} font-mono text-xs`}>{attempts.address}</td>
                        <td className={td}><Country code={attempts.country} /></td>
                        <td className={td}>{attempts.count}</td>
                        <td className={`${td} break-all text-muted`}>{attempts.users.join(", ")}</td>
                        <td className={`${td} whitespace-nowrap`}>{logTime(attempts.last)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                {found.refused.length > SHOWN && (
                  <Button size="sm" variant="secondary" className="mt-2" onClick={() => setAll(!all)}>
                    {all ? "Show fewer" : `Show all ${found.refused.length}`}
                  </Button>
                )}
              </>
            )}
          </div>
          {found.accepted.length + tries > 0 && <CountrySource />}
        </div>
      )}
    </Card>
  );
}

export function SecurityPanel({ serverId, serverName, username }: { serverId: string; serverName: string; username: string }) {
  const serverUpkeepService = useService(ServerUpkeepService);
  const [run, reload] = useServerRun<UpdatesRun>("updates-run", serverId, serverUpkeepService.updatesRun);
  const [installing, setInstalling] = useState(false);
  const running = run?.status === "running";

  function action(finding: SecurityFinding) {
    if (finding.title === "Restart needed") return <RestartServerButton serverId={serverId} serverName={serverName} size="sm" />;
    if (finding.title !== "System updates" || finding.level === "fine" || finding.level === "unknown") return null;
    return (
      <Button size="sm" disabled={running} onClick={() => setInstalling(true)}>
        Install updates
      </Button>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      {run && <RunCard title={running ? "Installing updates" : "Last installation of updates"} run={run} />}
      {/* A run that ended changed what the check finds. */}
      <SecurityCheckCard
        key={run?.status === "success" || run?.status === "failed" ? "after" : "before"}
        id={serverId}
        check={serverUpkeepService.securityCheck}
        note="The check only reads, and changes nothing on the server."
        action={action}
      />
      {installing && (
        <InstallUpdatesModal
          serverId={serverId}
          serverName={serverName}
          onClose={() => setInstalling(false)}
          onStarted={() => {
            setInstalling(false);
            reload();
          }}
        />
      )}
      <SignInKeysCard serverId={serverId} username={username} />
      <SignInsCard serverId={serverId} />
      <ImageScanCard scan={(session) => serverUpkeepService.scanImages(serverId, session)} empty="No container runs on this server." where="on the server, for the images of running containers" />
    </div>
  );
}
