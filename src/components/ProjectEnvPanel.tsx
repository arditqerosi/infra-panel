import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ProjectService } from "@/services/project.service";
import { Button } from "@/components/Button";
import { TextField } from "@/components/TextField";
import { Notice } from "@/components/infra/bits";

/** A project's own variables. Values can be replaced but never read back. */
export function ProjectEnvPanel({ projectId }: { projectId: string }) {
  const projectService = useService(ProjectService);
  const [names, setNames] = useState<string[]>([]);
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    projectService.listProjectEnv(projectId).then(setNames).catch((e) => setError(String(e)));
  }, [projectId]);

  async function change(target: string, next: string | null) {
    setBusy(true);
    setError(null);
    try {
      setNames(await projectService.setProjectEnv(projectId, target, next));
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
      <h2 className="text-xl font-semibold text-ink mb-2">Environment variables</h2>
      <p className="text-sm text-muted mb-4">
        {
          "Kept in the OS keychain. Each deploy writes them to .env.panel on the server, and Compose fills them in where the Compose file says ${NAME}."
        }
      </p>
      {names.map((existing) => (
        <div key={existing} className="flex items-center gap-3 py-2 border-t border-line">
          <span className="font-mono text-sm text-ink">{existing}</span>
          <span className="text-sm text-muted">••••••</span>
          <Button size="sm" variant="secondary" className="ml-auto" onClick={() => setName(existing)}>
            Replace
          </Button>
          <Button size="sm" variant="danger" disabled={busy} onClick={() => change(existing, null)}>
            Remove
          </Button>
        </div>
      ))}
      <div className="flex flex-wrap items-end gap-3 mt-4">
        <TextField className="w-56" mono label="Name" placeholder="DATABASE_URL" value={name} onChange={setName} />
        <TextField className="min-w-48 flex-1" mono type="password" label="Value" value={value} onChange={setValue} />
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
