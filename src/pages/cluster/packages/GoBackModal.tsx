import { useService } from "@/di";
import { PackagesService } from "@/services/packages.service";
import { Modal } from "@/components/infra/Modal";
import { FateNotice } from "@/components/infra/FateNotice";
import { Notice } from "@/components/infra/bits";
import type { Guarded } from "@/lib/gitops";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import { ChangePreview } from "@/pages/cluster/packages/ChangePreview";
import { ConfirmChange } from "@/pages/cluster/packages/ConfirmChange";
import type { Cluster, HelmRelease, PackagePreview } from "@/types";

interface Props {
  cluster: Cluster;
  /** The version to go back to. */
  to: HelmRelease;
  guarded: Guarded;
  onClose: () => void;
  onDone: () => void;
}

export function GoBackModal({ cluster, to, guarded, onClose, onDone }: Props) {
  const packagesService = useService(PackagesService);
  const { data, error } = useLoad<PackagePreview>(
    () => packagesService.previewBack(cluster.id, to.namespace, to.name, to.revision),
    [cluster.id, to.revision],
  );
  return (
    <Modal title={`Go back to change ${to.revision} of ${to.name}`} wide onClose={onClose}>
      {!data ? (
        <Loading error={error} />
      ) : (
        <div className="flex flex-col gap-6">
          <FateNotice guarded={guarded} change="update" />
          <Notice kind="warning">
            This brings back the objects and the settings, not the data. A database that the newer version changed stays changed, and the
            older program may not understand it.
          </Notice>
          <ChangePreview preview={data} />
          <ConfirmChange
            name={to.name}
            asksName={cluster.environment === "production"}
            preview={data}
            submitText={`Go back to ${to.chart_version ?? `change ${to.revision}`}`}
            onConfirm={async ({ confirmed, overwrite }) => {
              await packagesService.goBack(cluster.id, to.namespace, to.name, to.revision, data.revision, overwrite, confirmed);
              onDone();
            }}
          />
        </div>
      )}
    </Modal>
  );
}
