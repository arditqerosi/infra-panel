import { useState } from "react";
import { useService } from "@/di";
import { ProjectService } from "@/services/project.service";
import { Button } from "@/components/Button";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import type { Deployment, Project } from "@/types";

/** A deploy without cached layers, after a question. */
export function RebuildButton({ project, onStarted }: { project: Project; onStarted: (deployment: Deployment) => void }) {
  const projectService = useService(ProjectService);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function rebuild() {
    setBusy(true);
    setError(null);
    try {
      const deployment = await projectService.rebuildProject(project.id);
      setOpen(false);
      onStarted(deployment);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <Button
        variant="secondary"
        size="sm"
        title="A deploy without cached layers, so that security fixes in base images arrive"
        onClick={() => {
          setError(null);
          setOpen(true);
        }}
      >
        Rebuild with fresh images
      </Button>
      {open && (
        <Modal title={`Rebuild with fresh images · ${project.name}`} onClose={() => setOpen(false)}>
          <div className="flex flex-col gap-4 text-sm text-ink">
            <p>A normal deploy reuses cached layers, so security fixes in base images do not arrive. This downloads the base images again and builds every step anew.</p>
            <p className="text-muted">
              {project.repo_url ? `Otherwise it is a normal deploy, with the newest commit of ${project.branch}` : "Otherwise it is a normal deploy"}: the old
              version runs until the new one is built, and comes back when the new one fails. It takes longer, and needs more disk space.
            </p>
            {error && <Notice kind="error">{error}</Notice>}
            <div className="flex justify-end gap-3">
              <Button variant="secondary" onClick={() => setOpen(false)}>
                Cancel
              </Button>
              <Button loading={busy} onClick={rebuild}>
                Rebuild
              </Button>
            </div>
          </div>
        </Modal>
      )}
    </>
  );
}
