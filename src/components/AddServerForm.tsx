import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { CreateServer, Server } from "../types";

interface Props {
  onServerAdded: (server: Server) => void;
  onCancel: () => void;
}

export function AddServerForm({ onServerAdded, onCancel }: Props) {
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState<CreateServer>({
    name: "",
    host: "",
    port: 22,
    username: "root",
    ssh_private_key: "",
  });

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setLoading(true);
    setError(null);

    try {
      const server = await invoke<Server>("create_server", { data: form });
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
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-2">
          Server Name
        </label>
        <input
          type="text"
          value={form.name}
          onChange={(e) => setForm({ ...form, name: e.target.value })}
          placeholder="My Contabo Server"
          required
          className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white placeholder-gray-400"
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
            placeholder="123.456.789.0"
            required
            className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white placeholder-gray-400 font-mono"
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
          placeholder="root"
          required
          className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white placeholder-gray-400 font-mono"
        />
      </div>

      <div>
        <label className="block text-sm font-medium text-gray-700 dark:text-gray-300 mb-2">
          SSH Private Key
        </label>
        <textarea
          value={form.ssh_private_key}
          onChange={(e) =>
            setForm({ ...form, ssh_private_key: e.target.value })
          }
          placeholder={"-----BEGIN OPENSSH PRIVATE KEY-----\n...\n-----END OPENSSH PRIVATE KEY-----"}
          required
          rows={8}
          className="w-full px-4 py-3 rounded-xl glass-input text-gray-800 dark:text-white font-mono text-sm placeholder-gray-400 resize-none"
        />
        <p className="mt-2 text-xs text-gray-500 dark:text-gray-400 flex items-center gap-1">
          <svg className="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M13 16h-1v-4h-1m1-4h.01M21 12a9 9 0 11-18 0 9 9 0 0118 0z" />
          </svg>
          Usually found at ~/.ssh/id_rsa or ~/.ssh/id_ed25519
        </p>
      </div>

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
        <button
          type="submit"
          disabled={loading}
          className="flex-1 px-6 py-3 rounded-xl btn-primary text-sm disabled:cursor-not-allowed"
        >
          {loading ? (
            <span className="flex items-center justify-center gap-2">
              <span className="w-4 h-4 border-2 border-white border-t-transparent rounded-full animate-spin" />
              Adding Server...
            </span>
          ) : (
            "Add Server"
          )}
        </button>
        <button
          type="button"
          onClick={onCancel}
          className="px-6 py-3 rounded-xl btn-secondary text-gray-700 dark:text-gray-200"
        >
          Cancel
        </button>
      </div>
    </form>
  );
}
