import { useState } from "react";
import { useService } from "@/di";
import { PackagesService } from "@/services/packages.service";
import { Button } from "@/components";
import { Card } from "@/components/Card";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { PACKAGE_CHOICES, type PackageChoice } from "@/lib/packageChoices";
import { useAction } from "@/lib/useAction";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { Loading } from "@/pages/cluster/config/useLoad";
import { ChangePackage } from "@/pages/cluster/packages/ChangePackage";
import { PackagePage } from "@/pages/cluster/packages/PackagePage";
import { SourcesCard } from "@/pages/cluster/packages/SourcesCard";
import { useSources } from "@/pages/cluster/packages/useSources";
import type { WantedPackage } from "@/types";

const NOTHING: WantedPackage = {
  namespace: "",
  name: "",
  source: { source: "", chart: "" },
  version: "",
  settings: "",
  overwrite: false,
  install: true,
};

function Choice({ choice, busy, onChoose }: { choice: PackageChoice; busy: boolean; onChoose: () => void }) {
  return (
    <Card className="p-5 flex flex-col gap-2">
      <h4 className="font-semibold text-ink">{choice.title}</h4>
      <p className="text-sm text-ink">{choice.about}</p>
      <p className="text-sm text-muted">Needs: {choice.needs}</p>
      <p className="text-sm text-muted">{choice.limits}</p>
      <div className="mt-auto pt-2">
        <Button size="sm" variant="secondary" disabled={busy} aria-label={`Choose ${choice.source.chart}`} onClick={onChoose}>
          Choose
        </Button>
      </div>
    </Card>
  );
}

export function InstallPackage() {
  const packagesService = useService(PackagesService);
  const { cluster } = useCluster();
  const { sources, setSources, error } = useSources();
  const { busy, error: choiceError, run } = useAction();
  const [start, setStart] = useState<WantedPackage | null>(null);

  const choose = (choice: PackageChoice) =>
    run(async () => {
      if (!sources?.some((one) => one.address === choice.source.source)) setSources(await packagesService.addSource(choice.source.source));
      setStart({ ...NOTHING, namespace: choice.namespace, name: choice.source.chart, source: choice.source, settings: choice.settings });
    });

  return (
    <PackagePage
      title="Install a package"
      about="Helm installs it where the commands of this cluster run. You see everything it would create first."
    >
      {!sources ? (
        <Loading error={error} />
      ) : start ? (
        <>
          <div>
            <Button size="sm" variant="secondary" onClick={() => setStart(null)}>
              Choose something else
            </Button>
          </div>
          <ChangePackage cluster={cluster} sources={sources} start={start} />
        </>
      ) : (
        <>
          <section>
            <SectionTitle>Usual parts of a cluster</SectionTitle>
            {cluster.part_of && (
              <div className="mb-4">
                <Notice>These are for a whole cluster. Install them in the cluster, not in one of its projects.</Notice>
              </div>
            )}
            {!cluster.part_of && (
              <div className="grid gap-4 md:grid-cols-2">
                {PACKAGE_CHOICES.map((choice) => (
                  <Choice key={choice.source.chart} choice={choice} busy={busy} onChoose={() => choose(choice)} />
                ))}
              </div>
            )}
            {choiceError && (
              <div className="mt-4">
                <Notice kind="error">{choiceError}</Notice>
              </div>
            )}
          </section>
          <section className="flex flex-col gap-4 items-start">
            <div>
              <SectionTitle>Something else</SectionTitle>
              <p className="text-sm text-muted">
                Any chart from one of your sources. A chart can do in the cluster whatever its maker wrote into it, so take only those you
                trust.
              </p>
            </div>
            <Button size="sm" disabled={sources.length === 0} onClick={() => setStart(NOTHING)}>
              Choose from my sources
            </Button>
          </section>
          <SourcesCard sources={sources} onChanged={setSources} />
        </>
      )}
    </PackagePage>
  );
}
