import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import { DnsProvider, CreateDnsProvider, Domain } from "@/types";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Spinner } from "@/components/Spinner";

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
      <div className="flex items-center justify-between">
        <div>
          <h2 className="text-2xl font-bold text-gray-900 dark:text-white">DNS Management</h2>
          <p className="text-sm text-gray-500 dark:text-gray-400 mt-1">
            Manage DNS records via your domain registrar API
          </p>
        </div>
        <Button onClick={() => setShowAddProvider(true)} variant="primary" size="sm">
          + Add Provider
        </Button>
      </div>

      {error && (
        <div className="glass-card border border-red-400 bg-red-500/10 text-red-400 px-4 py-3 rounded-xl text-sm">
          {error}
        </div>
      )}

      {showAddProvider && (
        <Card className="p-6">
          <h3 className="text-lg font-semibold text-gray-900 dark:text-white mb-4">
            Add DNS Provider
          </h3>
          <form onSubmit={handleAddProvider} className="space-y-4">
            <div>
              <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-1">
                Display Name
              </label>
              <input
                className="glass-input w-full"
                placeholder="e.g. My GoDaddy"
                value={form.name}
                onChange={(e) => setForm({ ...form, name: e.target.value })}
                required
              />
            </div>
            <div>
              <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-1">
                Provider
              </label>
              <select
                className="glass-input w-full"
                value={form.provider}
                onChange={(e) => setForm({ ...form, provider: e.target.value })}
              >
                <option value="godaddy">GoDaddy</option>
              </select>
            </div>
            <div>
              <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-1">
                API Key
              </label>
              <input
                className="glass-input w-full font-mono"
                placeholder="GoDaddy API key"
                value={form.api_key}
                onChange={(e) => setForm({ ...form, api_key: e.target.value })}
                required
              />
            </div>
            <div>
              <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-1">
                API Secret
              </label>
              <input
                className="glass-input w-full font-mono"
                type="password"
                placeholder="GoDaddy API secret"
                value={form.api_secret}
                onChange={(e) => setForm({ ...form, api_secret: e.target.value })}
                required
              />
            </div>
            <p className="text-xs text-gray-500 dark:text-gray-400">
              Get API credentials at{" "}
              <span className="font-mono text-indigo-400">developer.godaddy.com</span> →
              API Keys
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
              <button
                onClick={() => handleSelectProvider(p)}
                className={`px-3 py-1.5 rounded-lg text-sm font-medium transition-colors ${
                  activeProvider?.id === p.id
                    ? "bg-indigo-600 text-white"
                    : "glass text-gray-700 dark:text-gray-300 hover:bg-white/20"
                }`}
              >
                {p.name}
              </button>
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
          <div className="text-4xl mb-3">🌐</div>
          <p className="text-gray-600 dark:text-gray-400 mb-4">
            No DNS providers configured. Add your GoDaddy API credentials to get started.
          </p>
          <Button onClick={() => setShowAddProvider(true)} variant="primary" size="sm">
            Add GoDaddy Provider
          </Button>
        </Card>
      )}

      {activeProvider && (
        <div>
          <h3 className="text-lg font-semibold text-gray-900 dark:text-white mb-3">
            Domains
          </h3>
          {loadingDomains ? (
            <div className="flex justify-center py-10">
              <Spinner />
            </div>
          ) : domains.length === 0 ? (
            <Card className="p-6 text-center text-gray-500 dark:text-gray-400">
              No active domains found on this account.
            </Card>
          ) : (
            <div className="space-y-2">
              {domains.map((d) => (
                <Card
                  key={d.name}
                  className="px-5 py-4 flex items-center justify-between hover:bg-white/10 transition-colors cursor-pointer"
                  onClick={() =>
                    navigate(`/dns/${d.name}`, {
                      state: { providerId: activeProvider.id },
                    })
                  }
                >
                  <div className="flex items-center gap-3">
                    <div className="w-8 h-8 rounded-lg bg-gradient-to-br from-indigo-500 to-purple-600 flex items-center justify-center text-white text-xs font-bold">
                      DNS
                    </div>
                    <div>
                      <p className="font-medium text-gray-900 dark:text-white">{d.name}</p>
                      {d.expires && (
                        <p className="text-xs text-gray-500 dark:text-gray-400">
                          Expires {new Date(d.expires).toLocaleDateString()}
                        </p>
                      )}
                    </div>
                  </div>
                  <div className="flex items-center gap-3">
                    <span
                      className={`text-xs px-2 py-0.5 rounded-full font-medium ${
                        d.status === "ACTIVE"
                          ? "bg-green-500/20 text-green-400"
                          : "bg-gray-500/20 text-gray-400"
                      }`}
                    >
                      {d.status}
                    </span>
                    <span className="text-gray-400 dark:text-gray-500 text-sm">→</span>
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
