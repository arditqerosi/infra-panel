import { useEffect, useState } from "react";
import { api } from "@/api";
import { Button } from "@/components/Button";
import { TextField } from "@/components/TextField";
import { Notice } from "@/components/infra/bits";

/** A project's own variables. Values can be replaced but never read back. */
export function ProjectEnvPanel({ projectId }: { projectId: string }) {
  const [names, setNames] = useState<string[]>([]);
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api.listProjectEnv(projectId).then(setNames).catch((e) => setError(String(e)));
  }, [projectId]);

  async function change(target: string, next: string | null) {
    setBusy(true);
    setError(null);
    try {
      setNames(await api.setProjectEnv(projectId, target, next));
      if (next !== null) {
        setName("");
        setValue("");
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <h2 className="text-xl font-semibold text-gray-900 dark:text-white mb-2">Environment variables</h2>
      <p className="text-sm text-gray-600 dark:text-gray-300 mb-4">
        {
          "Kept in the OS keychain. Each deploy writes them to .env.panel on the server, and Compose fills them in where the Compose file says ${NAME}."
        }
      </p>
      {names.map((existing) => (
        <div key={existing} className="flex items-center gap-3 py-2 border-t border-white/10">
          <span className="font-mono text-sm text-gray-800 dark:text-white">{existing}</span>
          <span className="text-sm text-gray-400">••••••</span>
          <Button size="sm" variant="secondary" className="ml-auto" onClick={() => setName(existing)}>
            Replace
          </Button>
          <Button size="sm" variant="danger" disabled={busy} onClick={() => change(existing, null)}>
            Remove
          </Button>
        </div>
      ))}
      <div className="flex items-end gap-3 mt-4">
        <TextField className="w-56" mono label="Name" placeholder="DATABASE_URL" value={name} onChange={setName} />
        <TextField className="flex-1" mono type="password" label="Value" value={value} onChange={setValue} />
        <Button loading={busy} disabled={!name.trim()} onClick={() => change(name.trim(), value)}>
          {names.includes(name.trim()) ? "Replace" : "Add"}
        </Button>
      </div>
      {error && (
        <div className="mt-3">
          <Notice kind="error">{error}</Notice>
        </div>
      )}
    </div>
  );
}
