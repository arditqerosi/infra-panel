import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Select } from "@/components/Select";
import { TextField } from "@/components/TextField";
import type { CreateDnsProvider } from "@/types";

const PROVIDERS = [
  { value: "godaddy", label: "GoDaddy" },
  { value: "cloudflare", label: "Cloudflare" },
];

interface DnsProviderFormProps {
  form: CreateDnsProvider;
  saving: boolean;
  onChange: (form: CreateDnsProvider) => void;
  onSubmit: (e: React.FormEvent) => void;
  onCancel: () => void;
}

/** Adds a DNS provider with its API credentials. */
export function DnsProviderForm({ form, saving, onChange, onSubmit, onCancel }: DnsProviderFormProps) {
  return (
    <Card className="p-6">
      <h3 className="text-lg font-semibold text-ink mb-4">
        Add DNS Provider
      </h3>
      <form onSubmit={onSubmit} className="space-y-4">
        <div>
          <label className="block text-sm font-medium text-ink mb-1">
            Display Name
          </label>
          <TextField
            placeholder="e.g. My domains"
            value={form.name}
            onChange={(value) => onChange({ ...form, name: value })}
            required
          />
        </div>
        <div>
          <label className="block text-sm font-medium text-ink mb-1">
            Provider
          </label>
          <Select
            value={form.provider}
            onChange={(provider) => onChange({ ...form, provider, api_key: "", api_secret: "" })}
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
              onChange={(value) => onChange({ ...form, api_key: value })}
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
            onChange={(value) => onChange({ ...form, api_secret: value })}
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
            onClick={onCancel}
          >
            Cancel
          </Button>
        </div>
      </form>
    </Card>
  );
}
