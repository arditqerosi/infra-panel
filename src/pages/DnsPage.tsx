import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { DnsService } from "@/services/dns.service";
import { DnsProvider, CreateDnsProvider, Domain } from "@/types";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { PageHeader } from "@/components/PageHeader";
import { Spinner } from "@/components/Spinner";
import { DnsProviderForm } from "@/pages/dns/DnsProviderForm";
import { DomainList } from "@/pages/dns/DomainList";

export function DnsPage() {
  const dnsService = useService(DnsService);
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
      const list = await dnsService.listProviders();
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
      const list = await dnsService.listDomains(provider.id);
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
      const created = await dnsService.createProvider(form);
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
      await dnsService.deleteProvider(id);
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
        <DnsProviderForm
          form={form}
          saving={saving}
          onChange={setForm}
          onSubmit={handleAddProvider}
          onCancel={() => setShowAddProvider(false)}
        />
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
            <DomainList
              domains={domains}
              onOpen={(domain) =>
                navigate(`/dns/${domain.name}`, {
                  state: { providerId: activeProvider.id, provider: activeProvider.provider },
                })
              }
            />
          )}
        </div>
      )}
    </div>
  );
}
