import { useState } from "react";
import { useService } from "@/di";
import { ServerService } from "@/services/server.service";
import type { AuthType, CreateServer, Server } from "@/types";
import { Button } from "@/components/Button";
import { JumpServerSelect } from "@/components/JumpServerSelect";
import { TextField } from "@/components/TextField";

interface Props {
  onServerAdded: (server: Server) => void;
  onCancel: () => void;
}

export function AddServerForm({ onServerAdded, onCancel }: Props) {
  const serverService = useService(ServerService);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState<CreateServer>({
    name: "",
    host: "",
    port: 22,
    username: "root",
    auth_type: "key",
    ssh_private_key: "",
    key_passphrase: "",
    password: "",
    jump_server_id: "",
  });

  const setAuthType = (auth_type: AuthType) => {
    setForm({ ...form, auth_type });
  };

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setLoading(true);
    setError(null);

    try {
      const server = await serverService.createServer(form);
      onServerAdded(server);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }

  return (
    <form onSubmit={handleSubmit} className="space-y-5">
      <div>
        <label className="block text-sm font-medium text-ink mb-2">
          Server Name
        </label>
        <TextField
          value={form.name}
          onChange={(value) => setForm({ ...form, name: value })}
          placeholder="My Contabo Server"
          required
        />
      </div>

      <div className="grid gap-4 sm:grid-cols-4">
        <div className="sm:col-span-3">
          <label className="block text-sm font-medium text-ink mb-2">
            Host / IP Address
          </label>
          <TextField
            mono
            value={form.host}
            onChange={(value) => setForm({ ...form, host: value })}
            placeholder="123.456.789.0"
            required
          />
        </div>
        <div>
          <label className="block text-sm font-medium text-ink mb-2">
            Port
          </label>
          <TextField
            type="number"
            value={form.port}
            onChange={(value) => setForm({ ...form, port: Number(value) })}
          />
        </div>
      </div>

      <JumpServerSelect
        value={form.jump_server_id ?? ""}
        onChange={(jump_server_id) => setForm({ ...form, jump_server_id })}
      />

      <div>
        <label className="block text-sm font-medium text-ink mb-2">
          Username
        </label>
        <TextField
          mono
          value={form.username}
          onChange={(value) => setForm({ ...form, username: value })}
          placeholder="root"
          required
        />
      </div>

      <div>
        <label className="block text-sm font-medium text-ink mb-2">
          Authentication Method
        </label>
        <div className="flex gap-2">
          <Button variant="ghost" active={form.auth_type === "key"} onClick={() => setAuthType("key")} className="flex-1">
            SSH Key
          </Button>
          <Button variant="ghost" active={form.auth_type === "password"} onClick={() => setAuthType("password")} className="flex-1">
            Password
          </Button>
        </div>
      </div>

      {form.auth_type === "key" ? (
        <div>
          <label className="block text-sm font-medium text-ink mb-2">
            SSH Private Key
          </label>
          <TextField
            mono
            value={form.ssh_private_key}
            onChange={(value) =>
              setForm({ ...form, ssh_private_key: value })
            }
            placeholder={"-----BEGIN OPENSSH PRIVATE KEY-----\n...\n-----END OPENSSH PRIVATE KEY-----"}
            required
            rows={8}
          />
          <p className="mt-2 text-xs text-muted flex items-center gap-1">
            <svg className="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M13 16h-1v-4h-1m1-4h.01M21 12a9 9 0 11-18 0 9 9 0 0118 0z" />
            </svg>
            Usually found at ~/.ssh/id_rsa or ~/.ssh/id_ed25519
          </p>
          <div className="mt-3">
            <label className="block text-sm font-medium text-ink mb-2">
              Key Passphrase <span className="text-muted">(if encrypted)</span>
            </label>
            <TextField
              type="password"
              value={form.key_passphrase}
              onChange={(value) => setForm({ ...form, key_passphrase: value })}
              placeholder="Leave empty if key has no passphrase"
            />
          </div>
        </div>
      ) : (
        <div>
          <label className="block text-sm font-medium text-ink mb-2">
            Password
          </label>
          <TextField
            type="password"
            value={form.password}
            onChange={(value) => setForm({ ...form, password: value })}
            placeholder="Enter server password"
            required
          />
        </div>
      )}

      {error && (
        <div className="p-4 rounded-xl status-error">
          <div className="flex items-center gap-2">
            <svg className="w-5 h-5 flex-shrink-0" fill="currentColor" viewBox="0 0 20 20">
              <path fillRule="evenodd" d="M10 18a8 8 0 100-16 8 8 0 000 16zM8.707 7.293a1 1 0 00-1.414 1.414L8.586 10l-1.293 1.293a1 1 0 101.414 1.414L10 11.414l1.293 1.293a1 1 0 001.414-1.414L11.414 10l1.293-1.293a1 1 0 00-1.414-1.414L10 8.586 8.707 7.293z" clipRule="evenodd" />
            </svg>
            <span className="text-sm">{error}</span>
          </div>
        </div>
      )}

      <div className="flex gap-3 pt-4">
        <Button type="submit" loading={loading} className="flex-1 px-6 py-3">
          {loading ? "Adding Server..." : "Add Server"}
        </Button>
        <Button type="button" variant="secondary" onClick={onCancel} className="px-6 py-3">
          Cancel
        </Button>
      </div>
    </form>
  );
}
