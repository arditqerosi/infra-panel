import { useCallback, useEffect, useState } from "react";
import { api } from "@/api";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { ImageScanCard } from "@/components/ImageScanCard";
import { SignInKeysCard } from "@/components/SignInKeysCard";
import { Spinner } from "@/components/Spinner";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import type { SecurityFinding, SignIns } from "@/types";

const LEVELS: Record<SecurityFinding["level"], { name: string; className: string }> = {
  bad: { name: "Fix this", className: "bg-badbg text-badink" },
  warning: { name: "Look at this", className: "bg-warnbg text-warnink" },
  unknown: { name: "Not known", className: "bg-well text-muted" },
  fine: { name: "Fine", className: "bg-finebg text-fineink" },
};

const SHOWN = 10;

/** The log of a server has its own way to write a time. */
function logTime(text: string): string {
  return /^\d{4}-/.test(text) ? formatTime(text.replace(/([+-]\d\d)(\d\d)$/, "$1:$2")) : text;
}

function CheckCard({ serverId }: { serverId: string }) {
  const [findings, setFindings] = useState<SecurityFinding[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      setFindings(await api.securityCheck(serverId));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }, [serverId]);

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
      <ul className="flex flex-col gap-3">
        {findings?.map((finding) => (
          <li key={finding.title} className="flex flex-wrap items-start gap-x-4 gap-y-1">
            <span className={`w-28 shrink-0 rounded-full px-2.5 py-1 text-center text-xs font-semibold ${LEVELS[finding.level].className}`}>{LEVELS[finding.level].name}</span>
            <div className="min-w-0 flex-[1_1_16rem]">
              <p className="text-sm font-medium text-ink">{finding.title}</p>
              <p className="text-sm text-muted">{finding.detail}</p>
            </div>
          </li>
        ))}
      </ul>
      <p className="mt-4 text-xs text-muted">Only reads, and changes nothing on the server.</p>
    </Card>
  );
}

function SignInsCard({ serverId }: { serverId: string }) {
  const [found, setFound] = useState<SignIns | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [all, setAll] = useState(false);

  useEffect(() => {
    api.listSignIns(serverId).then(setFound).catch((e) => setError(String(e)));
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
        </div>
      )}
    </Card>
  );
}

export function SecurityPanel({ serverId, username }: { serverId: string; username: string }) {
  return (
    <div className="flex flex-col gap-4">
      <CheckCard serverId={serverId} />
      <SignInKeysCard serverId={serverId} username={username} />
      <SignInsCard serverId={serverId} />
      <ImageScanCard serverId={serverId} />
    </div>
  );
}
