import { useEffect, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import type { Server, AuthType } from "@/types";
import { Button, Card, Spinner } from "@/components";

export function EditServerPage() {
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
  });

  useEffect(() => {
    async function load() {
      if (!id) return;
      try {
        const server = await invoke<Server | null>("get_server", { id });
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
      await invoke("update_server", {
        data: {
          id,
          name: form.name,
          host: form.host,
          port: form.port,
          username: form.username,
          auth_type: form.auth_type,
          ssh_private_key: form.ssh_private_key || null,
          key_passphrase: form.key_passphrase || null,
          password: form.password || null,
        },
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
    <div>
      <Button variant="secondary" onClick={() => navigate("/servers")} className="mb-6">
        ← Back
      </Button>

      <Card className="p-8">
        <h2 className="text-xl font-semibold text-gray-800 dark:text-white mb-6">
          Edit Server
        </h2>

        <form onSubmit={handleSubmit} className="space-y-5">
          <div>
            <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-2">
              Server Name
            </label>
            <input
              type="text"
              value={form.name}
              onChange={(e) => setForm({ ...form, name: e.target.value })}
              required
              className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white"
            />
          </div>

          <div className="grid grid-cols-4 gap-4">
            <div className="col-span-3">
              <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-2">
                Host / IP Address
              </label>
              <input
                type="text"
                value={form.host}
                onChange={(e) => setForm({ ...form, host: e.target.value })}
                required
                className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white font-mono"
              />
            </div>
            <div>
              <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-2">
                Port
              </label>
              <input
                type="number"
                value={form.port}
                onChange={(e) => setForm({ ...form, port: Number(e.target.value) })}
                className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white text-center"
              />
            </div>
          </div>

          <div>
            <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-2">
              Username
            </label>
            <input
              type="text"
              value={form.username}
              onChange={(e) => setForm({ ...form, username: e.target.value })}
              required
              className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white font-mono"
            />
          </div>

          <div>
            <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-2">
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
              <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-2">
                New SSH Private Key (leave empty to keep current)
              </label>
              <textarea
                value={form.ssh_private_key}
                onChange={(e) => setForm({ ...form, ssh_private_key: e.target.value })}
                placeholder="-----BEGIN OPENSSH PRIVATE KEY-----"
                rows={6}
                className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white font-mono text-sm resize-none"
              />
              {form.ssh_private_key && (
                <div className="mt-3">
                  <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-2">
                    Key Passphrase <span className="text-gray-400">(if encrypted)</span>
                  </label>
                  <input
                    type="password"
                    value={form.key_passphrase}
                    onChange={(e) => setForm({ ...form, key_passphrase: e.target.value })}
                    placeholder="Leave empty if key has no passphrase"
                    className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white placeholder-gray-400"
                  />
                </div>
              )}
            </div>
          ) : (
            <div>
              <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-2">
                New Password (leave empty to keep current)
              </label>
              <input
                type="password"
                value={form.password}
                onChange={(e) => setForm({ ...form, password: e.target.value })}
                placeholder="Enter new password"
                className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white"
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
