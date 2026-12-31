import { useState } from "react";
import { useService } from "@/di";
import { PackagesService } from "@/services/packages.service";
import { Button } from "@/components";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Notice } from "@/components/infra/bits";
import { useAction } from "@/lib/useAction";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { useLoad } from "@/pages/cluster/config/useLoad";
import type { HelmProgram } from "@/types";

/** Shown only when packages cannot be changed yet, because the program `helm` is missing or too old. */
export function HelmProgramNotice() {
  const packagesService = useService(PackagesService);
  const { cluster } = useCluster();
  const { data: found } = useLoad(() => packagesService.helmProgram(cluster.id), [cluster.id]);
  const { busy, error, run } = useAction();
  const [installed, setInstalled] = useState<HelmProgram | null>(null);
  const [asking, setAsking] = useState(false);

  if (installed) {
    return (
      <Notice>
        Helm {installed.version} is installed on {installed.place}.
      </Notice>
    );
  }
  // When the look itself failed, the preview of a change says why.
  if (!found || found.works) return null;

  function install() {
    setAsking(false);
    run(async () => setInstalled(await packagesService.installHelmProgram(cluster.id)));
  }

  return (
    <div className="flex flex-col gap-3 items-start">
      <Notice kind="warning">
        {found.version
          ? `${found.place} has Helm ${found.version}, and this app works with Helm 4.`
          : `Packages need the program Helm, and it is not on ${found.place} yet.`}
        {!found.offered && ` ${found.hint}`}
      </Notice>
      {found.offered && (
        <Button size="sm" loading={busy} onClick={() => setAsking(true)}>
          {busy ? "Installing Helm…" : "Install Helm"}
        </Button>
      )}
      {error && <Notice kind="error">{error}</Notice>}
      <ConfirmModal
        open={asking}
        title={`Install Helm ${found.offered}?`}
        message={`The app downloads it from get.helm.sh, checks its checksum, and writes /usr/local/bin/helm on ${found.place}. Nothing in the cluster changes.`}
        confirmText="Install Helm"
        onConfirm={install}
        onCancel={() => setAsking(false)}
      />
    </div>
  );
}
