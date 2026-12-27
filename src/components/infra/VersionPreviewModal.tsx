import { useEffect, useState } from "react";
import { useService } from "@/di";
import { PipelineService } from "@/services/pipeline.service";
import { Button } from "@/components/Button";
import { Spinner } from "@/components/Spinner";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { ChangedFiles, Commits, LostCommits, tonight } from "@/components/infra/VersionChanges";
import { Notice } from "@/components/infra/bits";
import type { DeployPreview, Version } from "@/types";

interface Props {
  clusterId: string;
  version: Version;
  kind: "deploy" | "rollback";
  canPlan: boolean;
  onClose: () => void;
  onPlanned: () => void;
}

/** What a version changes, compared with the one checked out, and a deploy of it later. */
export function VersionPreviewModal({ clusterId, version, kind, canPlan, onClose, onPlanned }: Props) {
  const pipelineService = useService(PipelineService);
  const [preview, setPreview] = useState<DeployPreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [at, setAt] = useState(tonight);

  useEffect(() => {
    pipelineService.previewVersion(clusterId, version.id).then(setPreview).catch((e) => setError(String(e)));
  }, [clusterId, version.id]);

  function plan() {
    setPlanError(null);
    pipelineService
      .planRun(clusterId, version.id, kind, new Date(at).toISOString())
      .then(onPlanned)
      .catch((e) => setPlanError(String(e)));
  }

  return (
    <Modal title={`What changes · ${version.label}`} onClose={onClose} wide>
      <div className="flex flex-col gap-6">
        {error && <Notice kind="error">{error}</Notice>}
        {!preview && !error && <Spinner />}
        {preview && (
          <>
            {preview.overwritten.length > 0 && (
              <Notice kind="warning">
                {`These files in the repository were edited by hand. The deploy stops at its first step until they are committed or discarded:\n${preview.overwritten.join("\n")}`}
              </Notice>
            )}
            <LostCommits text="These commits run now and are not in this version. They are taken back:" commits={preview.dropped} />
            <section>
              <h4 className="mb-2 font-semibold text-ink">
                {preview.commits.length === 0 ? "No new commits" : `New commits (${preview.commits.length >= 100 ? "100 newest" : preview.commits.length})`}
              </h4>
              <Commits commits={preview.commits} />
            </section>
            <ChangedFiles files={preview.files} more={preview.more_files} />
            <p className="text-xs text-muted">Compared with the version that is checked out in the repository now.</p>
          </>
        )}
        {canPlan && (
          <section className="border-t border-line pt-5">
            {planError && (
              <div className="mb-3">
                <Notice kind="error">{planError}</Notice>
              </div>
            )}
            <div className="flex flex-wrap items-end gap-3">
              <TextField type="datetime-local" label={kind === "rollback" ? "Roll back later" : "Deploy later"} value={at} onChange={setAt} />
              <Button variant="secondary" disabled={!at} onClick={plan}>
                Plan
              </Button>
            </div>
            <p className="mt-2 text-xs text-muted">
              Exactly this version, with the same lock, image check and backup as by hand. One plan per cluster. The app must run and
              the computer must be awake then; up to 15 minutes late still counts, after that you get a notification instead.
            </p>
          </section>
        )}
      </div>
    </Modal>
  );
}
