import { Form } from "@/components/Form";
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
  onSubmit: () => void;
  onCancel: () => void;
}

/** Adds a DNS provider with its API credentials. */
export function DnsProviderForm({ form, saving, onChange, onSubmit, onCancel }: DnsProviderFormProps) {
  return (
    <Card className="p-6">
      <h3 className="text-lg font-semibold text-ink mb-4">
        Add DNS Provider
      </h3>
      <Form onSubmit={onSubmit} submitText="Save Provider" busyText="Saving..." busy={saving} onCancel={onCancel}>
        <TextField
          label="Display Name"
          placeholder="e.g. My domains"
          value={form.name}
          onChange={(value) => onChange({ ...form, name: value })}
          required
        />
        <Select
          label="Provider"
          value={form.provider}
          onChange={(provider) => onChange({ ...form, provider, api_key: "", api_secret: "" })}
          options={PROVIDERS}
        />
        {form.provider === "godaddy" && (
          <TextField
            label="API Key"
            mono
            placeholder="GoDaddy API key"
            value={form.api_key}
            onChange={(value) => onChange({ ...form, api_key: value })}
            required
          />
        )}
        <TextField
          label={form.provider === "godaddy" ? "API Secret" : "API Token"}
          mono
          type="password"
          placeholder={form.provider === "godaddy" ? "GoDaddy API secret" : "Cloudflare API token"}
          value={form.api_secret}
          onChange={(value) => onChange({ ...form, api_secret: value })}
          required
        />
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
      </Form>
    </Card>
  );
}
