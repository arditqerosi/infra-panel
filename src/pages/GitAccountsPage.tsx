import { useEffect, useState } from "react";
import { api } from "@/api";
import { Button, Card, ConfirmModal, Select, Spinner, TextField } from "@/components";
import { Notice, SectionTitle } from "@/components/infra/bits";
import type { GitAccount } from "@/types";

const PROVIDERS: Record<string, { label: string; token: string }> = {
  github: {
    label: "GitHub",
    token: "A fine-grained token with read access to Contents and Metadata, or a classic token with the repo scope.",
  },
  gitlab: { label: "GitLab", token: "A personal access token with the read_api scope." },
  bitbucket: {
    label: "Bitbucket",
    token: "An API token with the scopes read:workspace:bitbucket and read:repository:bitbucket.",
  },
};

export function GitAccountsPage() {
  const [accounts, setAccounts] = useState<GitAccount[] | null>(null);
  const [provider, setProvider] = useState("github");
  const [login, setLogin] = useState("");
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [removing, setRemoving] = useState<GitAccount | null>(null);

  function load() {
    return api.listGitAccounts().then(setAccounts);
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
      await api.addGitAccount(provider, provider === "bitbucket" ? login : "", token);
      setToken("");
    });
  }

  return (
    <div className="flex flex-col gap-6">
      <Card className="p-6 hover:!transform-none">
        <SectionTitle>Git accounts</SectionTitle>
        <p className="text-sm text-gray-600 dark:text-gray-300 mb-4">
          Used to choose a repository and to show its latest commit. Servers still clone with their own key.
        </p>
        {!accounts && !error && <Spinner />}
        {accounts?.length === 0 && <p className="text-sm text-gray-500 dark:text-gray-400">No accounts yet.</p>}
        {accounts?.map((account) => (
          <div key={account.id} className="flex items-center gap-3 py-2 border-t border-white/10">
            <span className="font-medium text-gray-800 dark:text-white">{account.name}</span>
            <span className="text-sm text-gray-500 dark:text-gray-400">{PROVIDERS[account.provider]?.label}</span>
            <Button size="sm" variant="danger" className="ml-auto" onClick={() => setRemoving(account)}>
              Remove
            </Button>
          </div>
        ))}
      </Card>

      <Card className="p-6 hover:!transform-none">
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
          <TextField
            label="Access token"
            type="password"
            value={token}
            onChange={setToken}
            hint={`${PROVIDERS[provider].token} It is kept in the OS keychain.`}
            required
          />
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
          if (removing) run(() => api.deleteGitAccount(removing.id));
          setRemoving(null);
        }}
        onCancel={() => setRemoving(null)}
      />
    </div>
  );
}
