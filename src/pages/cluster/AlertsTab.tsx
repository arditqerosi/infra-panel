import { useEffect, useState } from "react";
import { api } from "@/api";
import { Button, Card, Pagination, Spinner, TextField } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { formatAge } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import type { Alert, ErrorPage } from "@/types";

const SEVERITY: Record<string, string> = {
  critical: "bg-red-600 text-white",
  warning: "bg-amber-500 text-white",
};

export function AlertsTab() {
  const { cluster, profile, profileError } = useCluster();
  const monitoring = profile?.profile.monitoring;
  const [alerts, setAlerts] = useState<Alert[] | null>(null);
  const [alertsError, setAlertsError] = useState<string | null>(null);
  const [issuePage, setIssuePage] = useState<ErrorPage | null>(null);
  /** Cursors of the pages before this one, in order: the way back, and the page number. */
  const [trail, setTrail] = useState<(string | undefined)[]>([]);
  const [cursor, setCursor] = useState<string | undefined>(undefined);
  const [issueSearch, setIssueSearch] = useState("");
  const alertPages = usePaged(alerts ?? []);
  const [issuesError, setIssuesError] = useState<string | null>(null);
  const [hasToken, setHasToken] = useState<boolean | null>(null);
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState<string | null>(null);

  function loadAlerts() {
    if (!monitoring?.alertmanager) return;
    setAlertsError(null);
    api.listAlerts(cluster.id).then(setAlerts).catch((e) => setAlertsError(String(e)));
  }

  function loadIssues(at: string | undefined = cursor) {
    if (!monitoring?.errors) return;
    setIssuesError(null);
    api.hasErrorsToken(cluster.id).then((has) => {
      setHasToken(has);
      if (has) api.listErrors(cluster.id, at, issueSearch).then(setIssuePage).catch((e) => setIssuesError(String(e)));
    });
  }

  function firstIssues() {
    setTrail([]);
    setCursor(undefined);
    loadIssues(undefined);
  }

  function nextIssues(next: string) {
    setTrail([...trail, cursor]);
    setCursor(next);
    loadIssues(next);
  }

  function previousIssues() {
    const back = trail[trail.length - 1];
    setTrail(trail.slice(0, -1));
    setCursor(back);
    loadIssues(back);
  }

  useEffect(() => {
    setAlerts(null);
    setIssuePage(null);
    loadAlerts();
    const timer = setInterval(loadAlerts, 60_000);
    return () => clearInterval(timer);
  }, [cluster.id, profile]);

  // The errors come from the tracker: ask once the typing has paused, not on every letter.
  useEffect(() => {
    const wait = setTimeout(firstIssues, issueSearch ? 300 : 0);
    return () => clearTimeout(wait);
  }, [cluster.id, profile, issueSearch]);

  async function silence(alert: Alert) {
    setBusy(alert.fingerprint);
    try {
      await api.silenceAlert(cluster.id, alert.labels, 120, "");
      loadAlerts();
    } catch (e) {
      setAlertsError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function saveToken() {
    await api.setErrorsToken(cluster.id, token);
    setToken("");
    firstIssues();
  }

  if (profileError) return <Notice kind="warning">Alerts need the stack's profile: {profileError}</Notice>;
  if (!profile) return <Spinner />;

  return (
    <div className="flex flex-col gap-6">
      <Card className="p-5 hover:!transform-none">
        <SectionTitle
          right={
            monitoring?.alertmanager && (
              <div className="flex items-center gap-2">
                <SearchInput className="w-56" placeholder="Search alerts" value={alertPages.search} onChange={alertPages.setSearch} />
                <Button size="sm" variant="secondary" onClick={loadAlerts}>
                  Reload
                </Button>
              </div>
            )
          }
        >
          Alerts
        </SectionTitle>
        {!monitoring?.alertmanager ? (
          <Notice>The profile names no Alertmanager (monitoring.alertmanager).</Notice>
        ) : alertsError ? (
          <Notice kind="error">{alertsError}</Notice>
        ) : !alerts ? (
          <Spinner />
        ) : alerts.length === 0 ? (
          <p className="text-sm text-gray-500 dark:text-gray-400">No alert is firing.</p>
        ) : (
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>Alert</th>
                <th className={th}>Severity</th>
                <th className={th}>State</th>
                <th className={th}>Since</th>
                <th className={th} />
              </tr>
            </thead>
            <tbody>
              {alertPages.shown.map((alert) => (
                <tr key={alert.fingerprint} className="border-t border-white/10">
                  <td className={td}>
                    <p className="font-medium text-gray-800 dark:text-white">{alert.name}</p>
                    <p className="text-xs">{alert.summary || alert.description}</p>
                  </td>
                  <td className={td}>
                    <span className={`text-xs px-2 py-0.5 rounded-full ${SEVERITY[alert.severity] ?? "bg-gray-500 text-white"}`}>{alert.severity}</span>
                  </td>
                  <td className={td}>{alert.state === "suppressed" ? "silenced" : alert.state}</td>
                  <td className={td}>{formatAge(alert.starts_at)}</td>
                  <td className={`${td} text-right`}>
                    {!cluster.read_only && alert.state === "active" && (
                      <Button size="sm" variant="secondary" loading={busy === alert.fingerprint} onClick={() => silence(alert)}>
                        Silence 2 h
                      </Button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <Pagination {...alertPages.pager} />
      </Card>

      <Card className="p-5 hover:!transform-none">
        <SectionTitle
          right={
            hasToken && (
              <div className="flex items-center gap-2">
                <SearchInput className="w-56" placeholder="Search errors" value={issueSearch} onChange={setIssueSearch} />
                <Button size="sm" variant="secondary" onClick={firstIssues}>
                  Reload
                </Button>
                <Button
                  size="sm"
                  variant="secondary"
                  title="Removes the saved token from the keychain; you can then enter another one"
                  onClick={() => api.setErrorsToken(cluster.id, "").then(firstIssues)}
                >
                  Disconnect
                </Button>
              </div>
            )
          }
        >
          Application errors
        </SectionTitle>
        {!monitoring?.errors ? (
          <Notice>The profile names no error tracker (monitoring.errors).</Notice>
        ) : hasToken === false ? (
          <div className="flex flex-col gap-3">
            <p className="text-sm text-gray-600 dark:text-gray-300">
              The error tracker needs an API token (in GlitchTip or Sentry: Profile → Auth Tokens, scope
              event:read). It is kept in the OS keychain.
            </p>
            <div className="flex gap-2">
              <TextField className="flex-1" type="password" placeholder="API token" value={token} onChange={setToken} />
              <Button disabled={!token.trim()} onClick={saveToken}>
                Save
              </Button>
            </div>
          </div>
        ) : issuesError ? (
          <Notice kind="error">{issuesError}</Notice>
        ) : !issuePage ? (
          <Spinner />
        ) : issuePage.issues.length === 0 ? (
          <p className="text-sm text-gray-500 dark:text-gray-400">{issueSearch ? "Nothing matches the search." : "No unresolved errors."}</p>
        ) : (
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>Error</th>
                <th className={th}>Project</th>
                <th className={th}>Events</th>
                <th className={th}>Last seen</th>
              </tr>
            </thead>
            <tbody>
              {issuePage.issues.map((issue) => (
                <tr key={issue.id} className="border-t border-white/10">
                  <td className={td}>
                    <p className="font-medium text-gray-800 dark:text-white">{issue.title}</p>
                    <p className="text-xs font-mono">{issue.culprit}</p>
                  </td>
                  <td className={td}>{issue.project}</td>
                  <td className={td}>{issue.count}</td>
                  <td className={td}>{formatAge(issue.last_seen)} ago</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {issuePage && hasToken && !issuesError && (
          <Pagination
            page={trail.length + 1}
            onPrevious={trail.length > 0 ? previousIssues : undefined}
            onNext={issuePage.next ? () => nextIssues(issuePage.next!) : undefined}
          />
        )}
      </Card>
    </div>
  );
}
