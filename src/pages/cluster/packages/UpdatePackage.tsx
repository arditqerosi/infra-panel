import { useParams } from "react-router-dom";
import { useService } from "@/di";
import { PackagesService } from "@/services/packages.service";
import { Button } from "@/components";
import { FateNotice } from "@/components/infra/FateNotice";
import { Notice } from "@/components/infra/bits";
import { useAction } from "@/lib/useAction";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import { ChangePackage } from "@/pages/cluster/packages/ChangePackage";
import { PackagePage } from "@/pages/cluster/packages/PackagePage";
import { SourcesCard } from "@/pages/cluster/packages/SourcesCard";
import { usePackageGuard } from "@/pages/cluster/packages/usePackageGuard";
import { useSources } from "@/pages/cluster/packages/useSources";
import type { HelmDetails } from "@/types";

export function UpdatePackage() {
  const packagesService = useService(PackagesService);
  const { cluster } = useCluster();
  const { namespace = "", name = "" } = useParams<{ namespace: string; name: string }>();
  const { sources, setSources, error } = useSources();
  const { busy, error: addError, run } = useAction();
  const { data, error: detailsError } = useLoad<HelmDetails>(
    () => packagesService.packageDetails(cluster.id, namespace, name),
    [cluster.id, namespace, name],
  );
  const guarded = usePackageGuard(cluster.id, namespace, name);
  const noted = data?.source;
  const known = noted && sources?.some((one) => one.address === noted.source);
  const newest = data?.versions[0];
  return (
    <PackagePage
      title={`Update ${name}`}
      back={`/${namespace}/${name}`}
      about={newest?.chart_version && `Version ${newest.chart_version} of ${newest.chart} is installed in the namespace ${namespace}.`}
    >
      {!data || !sources ? (
        <Loading error={error ?? detailsError} />
      ) : data.settings_problem ? (
        // Without the installed settings an update would silently lose them.
        <Notice kind="error">{`Its settings cannot be read, so an update would lose them. ${data.settings_problem}`}</Notice>
      ) : (
        <>
          <FateNotice guarded={guarded} change="update" />
          {noted && !known && (
            <div className="flex flex-col gap-3 items-start">
              <Notice kind="warning">{`Somebody noted in the cluster that it comes from ${noted.source}. This address is not in your list, so the app did not ask it. Add it only if you trust it.`}</Notice>
              <Button size="sm" loading={busy} onClick={() => run(async () => setSources(await packagesService.addSource(noted.source)))}>
                Add this source
              </Button>
              {addError && <Notice kind="error">{addError}</Notice>}
            </div>
          )}
          {!noted && (
            <Notice>
              Helm does not keep where a package came from. Choose its source once: it is then noted in the cluster for everyone.
            </Notice>
          )}
          {sources.length > 0 && (
            <ChangePackage
              key={known ? "known" : "open"}
              cluster={cluster}
              sources={sources}
              installed={newest?.chart_version ?? "?"}
              start={{
                namespace,
                name,
                source: known ? noted : { source: "", chart: "" },
                version: "",
                settings: data.settings ?? "",
                overwrite: false,
                install: false,
              }}
            />
          )}
          {!known && <SourcesCard sources={sources} onChanged={setSources} />}
        </>
      )}
    </PackagePage>
  );
}
