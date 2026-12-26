import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import { DnsProvider, CreateDnsProvider, Domain } from "@/types";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { PageHeader } from "@/components/PageHeader";
import { Select } from "@/components/Select";
import { Spinner } from "@/components/Spinner";
import { TextField } from "@/components/TextField";

const PROVIDERS = [
  { value: "godaddy", label: "GoDaddy" },
  { value: "cloudflare", label: "Cloudflare" },
];

export function DnsPage() {
  const navigate = useNavigate();

  const [providers, setProviders] = useState<DnsProvider[]>([]);
  const [domains, setDomains] = useState<Domain[]>([]);
  const [activeProvider, setActiveProvider] = useState<DnsProvider | null>(null);

  const [loadingProviders, setLoadingProviders] = useState(true);
  const [loadingDomains, setLoadingDomains] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [showAddProvider, setShowAddProvider] = useState(false);
  const [form, setForm] = useState<CreateDnsProvider>({
    name: "",
    provider: "godaddy",
    api_key: "",
    api_secret: "",
  });
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    loadProviders();
  }, []);

  async function loadProviders() {
    setLoadingProviders(true);
    try {
      const list = await invoke<DnsProvider[]>("list_dns_providers");
      setProviders(list);
      if (list.length > 0) {
        setActiveProvider(list[0]);
        loadDomains(list[0]);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setLoadingProviders(false);
    }
  }

  async function loadDomains(provider: DnsProvider) {
    setLoadingDomains(true);
    setError(null);
    try {
      const list = await invoke<Domain[]>("list_domains", {
        providerId: provider.id,
      });
      setDomains(list);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoadingDomains(false);
    }
  }

  async function handleAddProvider(e: React.FormEvent) {
    e.preventDefault();
    setSaving(true);
    setError(null);
    try {
      const created = await invoke<DnsProvider>("create_dns_provider", {
        payload: form,
      });
      setProviders((prev) => [created, ...prev]);
      setActiveProvider(created);
      setShowAddProvider(false);
      setForm({ name: "", provider: "godaddy", api_key: "", api_secret: "" });
      loadDomains(created);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }

  async function handleDeleteProvider(id: string) {
    try {
      await invoke("delete_dns_provider", { id });
      const remaining = providers.filter((p) => p.id !== id);
      setProviders(remaining);
      if (activeProvider?.id === id) {
        setActiveProvider(remaining[0] ?? null);
        setDomains([]);
        if (remaining[0]) loadDomains(remaining[0]);
      }
    } catch (e) {
      setError(String(e));
    }
  }

  function handleSelectProvider(p: DnsProvider) {
    setActiveProvider(p);
    loadDomains(p);
  }

  if (loadingProviders) {
    return (
      <div className="flex justify-center py-20">
        <Spinner />
      </div>
    );
  }

  return (
    <div className="space-y-6">
      <PageHeader title="DNS" note="Records of your domains, changed through the provider's API.">
        <Button onClick={() => setShowAddProvider(true)}>Add provider</Button>
      </PageHeader>

      {error && (
        <div className="bg-badbg text-badink px-4 py-3 rounded-xl text-sm">
          {error}
        </div>
      )}

      {showAddProvider && (
        <Card className="p-6">
          <h3 className="text-lg font-semibold text-ink mb-4">
            Add DNS Provider
          </h3>
          <form onSubmit={handleAddProvider} className="space-y-4">
            <div>
              <label className="block text-sm font-medium text-ink mb-1">
                Display Name
              </label>
              <TextField
                placeholder="e.g. My domains"
                value={form.name}
                onChange={(value) => setForm({ ...form, name: value })}
                required
              />
            </div>
            <div>
              <label className="block text-sm font-medium text-ink mb-1">
                Provider
              </label>
              <Select
                value={form.provider}
                onChange={(provider) => setForm({ ...form, provider, api_key: "", api_secret: "" })}
                options={PROVIDERS}
              />
            </div>
            {form.provider === "godaddy" && (
              <div>
                <label className="block text-sm font-medium text-ink mb-1">
                  API Key
                </label>
                <TextField
                  mono
                  placeholder="GoDaddy API key"
                  value={form.api_key}
                  onChange={(value) => setForm({ ...form, api_key: value })}
                  required
                />
              </div>
            )}
            <div>
              <label className="block text-sm font-medium text-ink mb-1">
                {form.provider === "godaddy" ? "API Secret" : "API Token"}
              </label>
              <TextField
                mono
                type="password"
                placeholder={form.provider === "godaddy" ? "GoDaddy API secret" : "Cloudflare API token"}
                value={form.api_secret}
                onChange={(value) => setForm({ ...form, api_secret: value })}
                required
              />
            </div>
            <p className="text-xs text-muted">
              {form.provider === "godaddy" ? (
                <>
                  Get API credentials at{" "}
                  <span className="font-mono text-accent">developer.godaddy.com</span> →
                  API Keys
                </>
              ) : (
                <>
                  Make a token at{" "}
                  <span className="font-mono text-accent">dash.cloudflare.com/profile/api-tokens</span> with the
                  template "Edit zone DNS"
                </>
              )}
            </p>
            <div className="flex gap-3">
              <Button type="submit" variant="primary" size="sm" disabled={saving}>
                {saving ? "Saving..." : "Save Provider"}
              </Button>
              <Button
                type="button"
                variant="secondary"
                size="sm"
                onClick={() => setShowAddProvider(false)}
              >
                Cancel
              </Button>
            </div>
          </form>
        </Card>
      )}

      {providers.length > 0 && (
        <div className="flex gap-2 flex-wrap">
          {providers.map((p) => (
            <div key={p.id} className="flex items-center gap-2">
              <Button size="sm" variant="ghost" active={activeProvider?.id === p.id} onClick={() => handleSelectProvider(p)}>
                {p.name}
              </Button>
              <Button
                variant="danger"
                size="sm"
                onClick={() => handleDeleteProvider(p.id)}
                title="Remove provider"
              >
                ✕
              </Button>
            </div>
          ))}
        </div>
      )}

      {providers.length === 0 && !showAddProvider && (
        <Card className="p-10 text-center">
          <p className="text-muted mb-4">
            No DNS providers configured. Add the API credentials of GoDaddy or Cloudflare to get started.
          </p>
          <Button onClick={() => setShowAddProvider(true)} variant="primary" size="sm">
            Add provider
          </Button>
        </Card>
      )}

      {activeProvider && (
        <div>
          <h3 className="text-lg font-semibold text-ink mb-3">
            Domains
          </h3>
          {loadingDomains ? (
            <div className="flex justify-center py-10">
              <Spinner />
            </div>
          ) : domains.length === 0 ? (
            <Card className="p-6 text-center text-muted">
              No active domains found on this account.
            </Card>
          ) : (
            <div className="space-y-2">
              {domains.map((d) => (
                <Card
                  key={d.name}
                  className="px-5 py-4 flex items-center justify-between hover:bg-well transition-colors cursor-pointer"
                  onClick={() =>
                    navigate(`/dns/${d.name}`, {
                      state: { providerId: activeProvider.id, provider: activeProvider.provider },
                    })
                  }
                >
                  <div className="flex items-center gap-3">
                    <div>
                      <p className="font-medium text-ink">{d.name}</p>
                      {d.expires && (
                        <p className="text-xs text-muted">
                          Expires {new Date(d.expires).toLocaleDateString()}
                        </p>
                      )}
                    </div>
                  </div>
                  <div className="flex items-center gap-3">
                    <span
                      className={`text-xs px-2 py-0.5 rounded-full font-medium ${
                        d.status === "ACTIVE"
                          ? "bg-finebg text-fineink"
                          : "bg-well text-muted"
                      }`}
                    >
                      {d.status}
                    </span>
                    <span className="text-muted text-sm">→</span>
                  </div>
                </Card>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
