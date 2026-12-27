import { useEffect, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ServerService } from "@/services/server.service";
import type { AuthType } from "@/types";
import { JumpServerSelect } from "@/components/JumpServerSelect";
import { PageHeader, Button, Card, Spinner, TextField } from "@/components";

export function EditServerPage() {
  const serverService = useService(ServerService);
  const { id } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState({
    name: "",
    host: "",
    port: 22,
    username: "",
    auth_type: "key" as AuthType,
    ssh_private_key: "",
    key_passphrase: "",
    password: "",
    jump_server_id: "",
  });

  useEffect(() => {
    async function load() {
      if (!id) return;
      try {
        const server = await serverService.getServer(id);
        if (server) {
          setForm({
            name: server.name,
            host: server.host,
            port: server.port,
            username: server.username,
            auth_type: server.auth_type,
            ssh_private_key: "",
            key_passphrase: "",
            password: "",
            jump_server_id: server.jump_server_id ?? "",
          });
        }
      } catch (e) {
        console.error("Failed to load server:", e);
      } finally {
        setLoading(false);
      }
    }
    load();
  }, [id]);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setSaving(true);
    setError(null);
    try {
      await serverService.updateServer({
          id: id!,
          name: form.name,
          host: form.host,
          port: form.port,
          username: form.username,
          auth_type: form.auth_type,
          ssh_private_key: form.ssh_private_key || null,
          key_passphrase: form.key_passphrase || null,
          password: form.password || null,
          jump_server_id: form.jump_server_id || null,
        });
      navigate(`/servers/${id}`);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }

  if (loading) {
    return (
      <Card className="p-12 text-center">
        <Spinner size="lg" />
      </Card>
    );
  }

  return (
    <div className="max-w-2xl">
      <Button variant="secondary" onClick={() => navigate("/servers")} className="mb-6">
        Back
      </Button>

      <PageHeader title="Edit server" />
      <Card flat>

        <form onSubmit={handleSubmit} className="space-y-5">
          <div>
            <label className="block text-sm font-medium text-ink mb-2">
              Server Name
            </label>
            <TextField
              value={form.name}
              onChange={(value) => setForm({ ...form, name: value })}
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
            serverId={id}
            value={form.jump_server_id}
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
              required
            />
          </div>

          <div>
            <label className="block text-sm font-medium text-ink mb-2">
              Authentication Method
            </label>
            <div className="flex gap-2">
              <Button variant="ghost" active={form.auth_type === "key"} onClick={() => setForm({ ...form, auth_type: "key" })} className="flex-1">
                SSH Key
              </Button>
              <Button variant="ghost" active={form.auth_type === "password"} onClick={() => setForm({ ...form, auth_type: "password" })} className="flex-1">
                Password
              </Button>
            </div>
          </div>

          {form.auth_type === "key" ? (
            <div>
              <label className="block text-sm font-medium text-ink mb-2">
                New SSH Private Key (leave empty to keep current)
              </label>
              <TextField
                mono
                value={form.ssh_private_key}
                onChange={(value) => setForm({ ...form, ssh_private_key: value })}
                placeholder="-----BEGIN OPENSSH PRIVATE KEY-----"
                rows={6}
              />
              {form.ssh_private_key && (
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
              )}
            </div>
          ) : (
            <div>
              <label className="block text-sm font-medium text-ink mb-2">
                New Password (leave empty to keep current)
              </label>
              <TextField
                type="password"
                value={form.password}
                onChange={(value) => setForm({ ...form, password: value })}
                placeholder="Enter new password"
              />
            </div>
          )}

          {error && (
            <div className="p-4 rounded-xl status-error">
              <span className="text-sm">{error}</span>
            </div>
          )}

          <div className="flex gap-3 pt-4">
            <Button type="submit" loading={saving} className="flex-1 px-6 py-3">
              {saving ? "Saving..." : "Save Changes"}
            </Button>
            <Button type="button" variant="secondary" onClick={() => navigate("/servers")} className="px-6 py-3">
              Cancel
            </Button>
          </div>
        </form>
      </Card>
    </div>
  );
}
