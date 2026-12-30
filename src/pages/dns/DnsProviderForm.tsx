import type { ReactNode } from "react";
import { Form } from "@/components/Form";
import { Card } from "@/components/Card";
import { Select } from "@/components/Select";
import { TextField } from "@/components/TextField";
import type { CreateDnsProvider } from "@/types";

interface ProviderFields {
  label: string;
  /** Not there for a provider that signs in with one token. */
  key?: string;
  secret: string;
  help: ReactNode;
}

const place = (text: string) => <span className="font-mono text-accent">{text}</span>;

const PROVIDERS: Record<string, ProviderFields> = {
  godaddy: {
    label: "GoDaddy",
    key: "API Key",
    secret: "API Secret",
    help: <>Get API credentials at {place("developer.godaddy.com")} → API Keys</>,
  },
  cloudflare: {
    label: "Cloudflare",
    secret: "API Token",
    help: <>Make a token at {place("dash.cloudflare.com/profile/api-tokens")} with the template "Edit zone DNS"</>,
  },
  namecheap: {
    label: "Namecheap",
    key: "Username",
    secret: "API Key",
    help: (
      <>
        Turn on API access at {place("ap.www.namecheap.com/settings/tools/apiaccess")} and add the public IPv4 address of
        this computer to the whitelist there. When that address changes, add the new one.
      </>
    ),
  },
  spaceship: {
    label: "Spaceship",
    key: "API Key",
    secret: "API Secret",
    help: (
      <>
        Make a key at {place("spaceship.com/application/api-manager")} with the scopes {place("domains:read")},{" "}
        {place("dnsrecords:read")} and {place("dnsrecords:write")}
      </>
    ),
  },
};

interface DnsProviderFormProps {
  form: CreateDnsProvider;
  /** The provider is saved already: an empty key keeps the saved one. */
  editing: boolean;
  saving: boolean;
  onChange: (form: CreateDnsProvider) => void;
  onSubmit: () => void;
  onCancel: () => void;
}

/** Adds or changes a DNS provider with its API credentials. */
export function DnsProviderForm({ form, editing, saving, onChange, onSubmit, onCancel }: DnsProviderFormProps) {
  const fields = PROVIDERS[form.provider];
  const kept = editing ? "empty keeps the saved one" : undefined;
  return (
    <Card className="p-6">
      <h3 className="text-lg font-semibold text-ink mb-4">
        {editing ? "Edit DNS Provider" : "Add DNS Provider"}
      </h3>
      <Form onSubmit={onSubmit} submitText="Save Provider" busyText="Saving..." busy={saving} onCancel={onCancel}>
        <TextField
          label="Display Name"
          placeholder="e.g. My domains"
          value={form.name}
          onChange={(value) => onChange({ ...form, name: value })}
          required
        />
        {!editing && (
          <Select
            label="Provider"
            value={form.provider}
            onChange={(provider) => onChange({ ...form, provider, api_key: "", api_secret: "" })}
            options={Object.entries(PROVIDERS).map(([value, { label }]) => ({ value, label }))}
          />
        )}
        {fields.key && (
          <TextField
            label={fields.key}
            note={kept}
            mono
            placeholder={`${fields.label} ${fields.key}`}
            value={form.api_key}
            onChange={(value) => onChange({ ...form, api_key: value })}
            required={!editing}
          />
        )}
        <TextField
          label={fields.secret}
          note={kept}
          mono
          type="password"
          placeholder={`${fields.label} ${fields.secret}`}
          value={form.api_secret}
          onChange={(value) => onChange({ ...form, api_secret: value })}
          required={!editing}
        />
        <p className="text-xs text-muted">{fields.help}</p>
      </Form>
    </Card>
  );
}
