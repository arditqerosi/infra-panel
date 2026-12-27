import { Button, TextField } from "@/components";
import { Notice } from "@/components/infra/bits";
import type { ImageCheck, Version } from "@/types";

export interface RegistryLogin {
  user: string;
  token: string;
}

interface SelectedVersionProps {
  selected: Version;
  checks: ImageCheck[] | null;
  checksError: string | null;
  registry: RegistryLogin | null;
  isRollback: boolean;
  running: boolean;
  canWrite: boolean;
  onRegistry: (registry: RegistryLogin | null) => void;
  onSaveRegistry: (registry: RegistryLogin) => Promise<void>;
  onPreview: () => void;
  onRun: (skipImageCheck: boolean) => void;
}

/** The chosen version: are its images there, and what can be done with it. */
export function SelectedVersion({ selected, checks, checksError, registry, isRollback, running, canWrite, onRegistry, onSaveRegistry, onPreview, onRun }: SelectedVersionProps) {
  const missing = checks?.filter((c) => !c.present) ?? [];

  return (
    <div className="mt-4 pt-4 border-t border-line flex flex-col gap-3">
      <p className="text-sm text-ink">
        <span className="font-mono">{selected.label}</span> · {selected.subject}
      </p>
      {checksError ? (
        <Notice kind="error">{checksError}</Notice>
      ) : !checks ? (
        <p className="text-sm text-muted">Asking the registry for this version's images…</p>
      ) : checks.length === 0 ? (
        <p className="text-sm text-muted">The profile names no images to check.</p>
      ) : missing.length === 0 ? (
        <p className="text-sm text-fineink">All {checks.length} images are in the registry.</p>
      ) : (
        <Notice kind="warning">
          {missing.length} of {checks.length} images{" "}
          {missing.every((c) => c.error) ? "could not be checked" : "are missing or could not be checked"} for this version:
          {"\n"}
          {missing.map((c) => `${c.image}${c.error ? ` — ${c.error}` : ""}`).join("\n")}
        </Notice>
      )}
      {missing.some((c) => c.error) && (
        <div>
          {registry ? (
            <div className="flex gap-2">
              <TextField className="flex-1" placeholder="Registry user" value={registry.user} onChange={(user) => onRegistry({ ...registry, user })} />
              <TextField className="flex-1" type="password" placeholder="Read-only token" value={registry.token} onChange={(token) => onRegistry({ ...registry, token })} />
              <Button
                onClick={() => onSaveRegistry(registry)}
              >
                Save
              </Button>
            </div>
          ) : (
            <Button size="sm" variant="secondary" onClick={() => onRegistry({ user: "", token: "" })}>
              Set a registry token (private images)
            </Button>
          )}
        </div>
      )}
      <div>
        <Button size="sm" variant="secondary" onClick={onPreview}>
          {canWrite ? "What changes, or deploy later" : "What changes"}
        </Button>
      </div>
      {canWrite ? (
        <div className="flex gap-2">
          <Button
            disabled={running || !checks || missing.length > 0}
            variant={isRollback ? "danger" : "primary"}
            onClick={() => onRun(false)}
          >
            {isRollback ? "Roll back to this version" : "Deploy this version"}
          </Button>
          {checks && missing.length > 0 && (
            <Button
              variant="secondary"
              disabled={running}
              onClick={() => onRun(true)}
              title="For a registry the panel cannot ask. The rollout fails if an image really is missing."
            >
              Run without the image check
            </Button>
          )}
        </div>
      ) : (
        <Notice>This cluster is read-only: deploys are off.</Notice>
      )}
    </div>
  );
}
