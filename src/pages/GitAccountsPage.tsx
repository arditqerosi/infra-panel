import { useEffect, useState } from "react";
import { useService } from "@/di";
import { GitService } from "@/services/git.service";
import { Button, Card, ConfirmModal, PageHeader, Select, Spinner, TextField } from "@/components";
import { Notice, SectionTitle } from "@/components/infra/bits";
import type { GitAccount } from "@/types";

/** `ci`: what the CI of a project needs on top. */
const PROVIDERS: Record<string, { label: string; token: string; ci: string }> = {
  github: {
    label: "GitHub",
    token: "A fine-grained token with read access to Contents and Metadata, or a classic token with the repo scope.",
    ci: "To see CI, a fine-grained token also needs read access to Actions and Commit statuses. To start, repeat and cancel runs it needs Actions: read and write. A classic token with the repo scope can do all of this. In a private repository, only a classic token sees the checks of services that do not use commit statuses.",
  },
  gitlab: {
    label: "GitLab",
    token: "A personal access token with the read_api scope.",
    ci: "That is enough to see CI. To start, repeat and cancel pipelines it needs the api scope, which can change everything you can.",
  },
  bitbucket: {
    label: "Bitbucket",
    token: "An API token with the scopes read:workspace:bitbucket and read:repository:bitbucket.",
    ci: "To see the runs of a project it also needs read:pipeline:bitbucket. To start, repeat and stop them it needs write:pipeline:bitbucket as well.",
  },
};

export function GitAccountsPage() {
  const gitService = useService(GitService);
  const [accounts, setAccounts] = useState<GitAccount[] | null>(null);
  const [provider, setProvider] = useState("github");
  const [login, setLogin] = useState("");
  const [address, setAddress] = useState("");
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [removing, setRemoving] = useState<GitAccount | null>(null);

  function load() {
    return gitService.listGitAccounts().then(setAccounts);
  }

  useEffect(() => {
    load().catch((e) => setError(String(e)));
  }, []);

  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    setError(null);
    try {
      await action();
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  function add(event: React.FormEvent) {
    event.preventDefault();
    run(async () => {
      await gitService.addGitAccount(provider, provider === "bitbucket" ? login : "", provider === "gitlab" ? address : "", token);
      setToken("");
    });
  }

  return (
    <div className="flex max-w-2xl flex-col gap-10">
      <Card flat>
        <PageHeader title="Git accounts" note="Used to choose a repository, to show its latest commit, and to see and start its CI. Servers still clone with their own key." />
        {!accounts && !error && <Spinner />}
        {accounts?.length === 0 && <p className="text-sm text-muted">No accounts yet.</p>}
        {accounts?.map((account) => (
          <div key={account.id} className="flex items-center gap-3 py-2 border-t border-line">
            <span className="font-medium text-ink">{account.name}</span>
            <span className="text-sm text-muted">
              {PROVIDERS[account.provider]?.label}
              {account.address && ` at ${account.address.replace("https://", "")}`}
            </span>
            <Button size="sm" variant="danger" className="ml-auto" onClick={() => setRemoving(account)}>
              Remove
            </Button>
          </div>
        ))}
      </Card>

      <Card flat>
        <SectionTitle>Add an account</SectionTitle>
        <form onSubmit={add} className="flex flex-col gap-4">
          <Select
            label="Host"
            value={provider}
            onChange={setProvider}
            options={Object.entries(PROVIDERS).map(([value, { label }]) => ({ value, label }))}
          />
          {provider === "bitbucket" && (
            <TextField label="Account e-mail" value={login} onChange={setLogin} required />
          )}
          {provider === "gitlab" && (
            <TextField
              label="Address"
              value={address}
              onChange={setAddress}
              placeholder="https://git.example.com"
              hint="Only for your own GitLab. Leave it empty for gitlab.com."
              mono
            />
          )}
          <TextField
            label="Access token"
            type="password"
            value={token}
            onChange={setToken}
            hint={`${PROVIDERS[provider].token} It is kept in the OS keychain.`}
            required
          />
          <p className="text-xs text-muted">{PROVIDERS[provider].ci}</p>
          {error && <Notice kind="error">{error}</Notice>}
          <Button type="submit" loading={busy} className="self-start">
            Add
          </Button>
        </form>
      </Card>

      <ConfirmModal
        open={!!removing}
        danger
        title={`Remove ${removing?.name ?? ""}?`}
        message="Its token is deleted from the keychain. Projects and servers are not affected."
        confirmText="Remove"
        onConfirm={() => {
          if (removing) run(() => gitService.deleteGitAccount(removing.id));
          setRemoving(null);
        }}
        onCancel={() => setRemoving(null)}
      />
    </div>
  );
}
