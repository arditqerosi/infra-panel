import { useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { DnsService } from "@/services/dns.service";
import { DnsProvider, CreateDnsProvider, Domain } from "@/types";
import { Notice } from "@/components/infra/bits";
import { Loading } from "@/components/Loading";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { ConfirmModal } from "@/components/ConfirmModal";
import { PageHeader } from "@/components/PageHeader";
import { DnsProviderForm } from "@/pages/dns/DnsProviderForm";
import { DomainList } from "@/pages/dns/DomainList";

const emptyForm = (): CreateDnsProvider => ({ name: "", provider: "godaddy", api_key: "", api_secret: "" });

export function DnsPage() {
  const dnsService = useService(DnsService);
  const navigate = useNavigate();

  const [providers, setProviders] = useState<DnsProvider[]>([]);
  const [domains, setDomains] = useState<Domain[] | null>(null);
  const latest = useRef<string | null>(null);
  const [activeProvider, setActiveProvider] = useState<DnsProvider | null>(null);

  const [loadingProviders, setLoadingProviders] = useState(true);
  const [loadingDomains, setLoadingDomains] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [showForm, setShowForm] = useState(false);
  const [editing, setEditing] = useState<DnsProvider | null>(null);
  const [form, setForm] = useState<CreateDnsProvider>(emptyForm());
  const [saving, setSaving] = useState(false);
  const [askRemove, setAskRemove] = useState<DnsProvider | null>(null);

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
    latest.current = provider.id;
    // An answer for a provider that is no longer chosen must not show under the new one.
    const current = () => latest.current === provider.id;
    setDomains(null);
    setLoadingDomains(true);
    setError(null);
    try {
      const list = await dnsService.listDomains(provider.id);
      if (current()) setDomains(list);
    } catch (e) {
      if (current()) setError(String(e));
    } finally {
      if (current()) setLoadingDomains(false);
    }
  }

  function openForm(provider: DnsProvider | null) {
    setEditing(provider);
    setForm(provider ? { name: provider.name, provider: provider.provider, api_key: "", api_secret: "" } : emptyForm());
    setShowForm(true);
  }

  async function handleSaveProvider() {
    setSaving(true);
    setError(null);
    try {
      const { provider: _kind, ...change } = form;
      const saved = editing ? await dnsService.updateProvider(editing.id, change) : await dnsService.createProvider(form);
      setProviders((prev) => (editing ? prev.map((p) => (p.id === saved.id ? saved : p)) : [saved, ...prev]));
      setActiveProvider(saved);
      setShowForm(false);
      loadDomains(saved);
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
        latest.current = null;
        setDomains(null);
        setLoadingDomains(false);
        if (remaining[0]) loadDomains(remaining[0]);
      }
      if (editing?.id === id) setShowForm(false);
    } catch (e) {
      setError(String(e));
    }
  }

  function handleSelectProvider(p: DnsProvider) {
    setActiveProvider(p);
    loadDomains(p);
  }

  if (loadingProviders) {
    return <Loading />;
  }

  return (
    <div className="space-y-6">
      <PageHeader title="DNS" note="Records of your domains, changed through the provider's API.">
        <Button onClick={() => openForm(null)}>Add provider</Button>
      </PageHeader>

      {error && <Notice kind="error">{error}</Notice>}

      {showForm && (
        <DnsProviderForm
          form={form}
          editing={!!editing}
          saving={saving}
          onChange={setForm}
          onSubmit={handleSaveProvider}
          onCancel={() => setShowForm(false)}
        />
      )}

      {providers.length > 0 && (
        <div className="flex gap-2 flex-wrap">
          {providers.map((p) => (
            <div key={p.id} className="flex items-center gap-2">
              <Button size="sm" variant="ghost" active={activeProvider?.id === p.id} onClick={() => handleSelectProvider(p)}>
                {p.name}
              </Button>
              <Button variant="ghost" size="sm" onClick={() => openForm(p)}>
                Edit
              </Button>
              <Button
                variant="danger"
                size="sm"
                onClick={() => setAskRemove(p)}
                title="Remove provider"
              >
                ✕
              </Button>
            </div>
          ))}
        </div>
      )}

      {providers.length === 0 && !showForm && (
        <Card className="p-10 text-center">
          <p className="text-muted mb-4">
            No DNS providers configured. Add the API credentials of GoDaddy, Cloudflare, Namecheap or Spaceship to get started.
          </p>
          <Button onClick={() => openForm(null)} variant="primary" size="sm">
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
            <Loading />
          ) : !domains ? null : domains.length === 0 ? (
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

      {askRemove && (
        <ConfirmModal
          open
          danger
          title={`Remove ${askRemove.name} from the app?`}
          message="Its saved API credentials are deleted here. Your domains and their records stay as they are."
          confirmText="Remove"
          onConfirm={() => {
            handleDeleteProvider(askRemove.id);
            setAskRemove(null);
          }}
          onCancel={() => setAskRemove(null)}
        />
      )}
    </div>
  );
}
