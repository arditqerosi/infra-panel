import { useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { useService } from "@/di";
import { PackagesService } from "@/services/packages.service";
import { Button } from "@/components";
import { codeBox, codeColors } from "@/components/CodeArea";
import { CommandBlock } from "@/components/CommandBlock";
import { FateNotice } from "@/components/infra/FateNotice";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { canGoBackTo, packageState } from "@/lib/packageState";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import { GoBackModal } from "@/pages/cluster/packages/GoBackModal";
import { RemoveModal } from "@/pages/cluster/packages/RemoveModal";
import { StateText } from "@/pages/cluster/packages/StateText";
import { usePackageGuard } from "@/pages/cluster/packages/usePackageGuard";
import type { HelmDetails, HelmRelease } from "@/types";

interface HistoryProps {
  versions: HelmRelease[];
  older: number;
  /** Without it nothing can be changed. */
  onGoBack?: (to: HelmRelease) => void;
}

function History({ versions, older, onGoBack }: HistoryProps) {
  return (
    <section>
      <SectionTitle>History</SectionTitle>
      <div className="overflow-x-auto">
        <table className="w-full">
          <thead>
            <tr>
              <th className={th}>Change</th>
              <th className={th}>Version</th>
              <th className={th}>State</th>
              <th className={th}>When</th>
              <th className={th}>Note</th>
              {onGoBack && <th className={th} />}
            </tr>
          </thead>
          <tbody>
            {versions.map((version) => (
              <tr key={version.revision} className="border-t border-line">
                <td className={td}>{version.revision}</td>
                <td className={td}>
                  {version.problem ? <span className="text-badink">{version.problem}</span> : version.chart_version}
                  {version.app_version && <span className="block text-xs text-muted">Program {version.app_version}</span>}
                </td>
                <td className={td}>
                  <StateText version={version} />
                </td>
                <td className={td}>{formatTime(version.updated)}</td>
                <td className={`${td} max-w-md break-words`}>{version.description ?? "–"}</td>
                {onGoBack && (
                  <td className={`${td} text-right`}>
                    {canGoBackTo(version, versions[0]) && (
                      <Button
                        size="sm"
                        variant="secondary"
                        aria-label={`Go back to change ${version.revision}`}
                        onClick={() => onGoBack(version)}
                      >
                        Go back
                      </Button>
                    )}
                  </td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {older > 0 && <p className="mt-3 text-sm text-muted">{older} older changes are not shown.</p>}
    </section>
  );
}

function Settings({ details }: { details: HelmDetails }) {
  const one = details.hidden === 1;
  return (
    <section>
      <SectionTitle>Settings</SectionTitle>
      {details.settings_problem ? (
        <Notice kind="error">{details.settings_problem}</Notice>
      ) : !details.settings ? (
        <p className="text-sm text-muted">None of its own: it runs with the settings its maker chose.</p>
      ) : (
        <div className="flex flex-col gap-3">
          <pre className={`${codeBox} max-h-96`} style={codeColors} tabIndex={0} aria-label="Settings">
            {details.settings}
          </pre>
          {details.hidden > 0 && (
            <Notice kind="warning">
              {one ? "One value looks like a password and is" : `${details.hidden} values look like passwords and are`} hidden here. Helm
              saves settings readable, so everyone who may read the Secrets of this namespace can see {one ? "it" : "them"}.
            </Notice>
          )}
          <p className="text-xs text-muted">
            The app recognizes passwords by their name and form. One with an unusual name can be missed, so look before you share this.
          </p>
        </div>
      )}
    </section>
  );
}

function Source({ details }: { details: HelmDetails }) {
  return (
    <section>
      <SectionTitle>Where it came from</SectionTitle>
      {details.source_problem ? (
        <Notice kind="error">{details.source_problem}</Notice>
      ) : details.source ? (
        <p className="text-sm text-ink break-words">
          {details.source.source}, chart {details.source.chart}. Noted in the cluster, so your colleagues see it too.
        </p>
      ) : (
        <p className="text-sm text-muted">Not known. Helm does not keep it, and nobody noted it in the cluster.</p>
      )}
    </section>
  );
}

export function PackageDetail() {
  const packagesService = useService(PackagesService);
  const navigate = useNavigate();
  const { cluster } = useCluster();
  const { namespace = "", name = "" } = useParams<{ namespace: string; name: string }>();
  const [changes, setChanges] = useState(0);
  const [backTo, setBackTo] = useState<HelmRelease | null>(null);
  const [removing, setRemoving] = useState(false);
  const { data, error } = useLoad<HelmDetails>(
    () => packagesService.packageDetails(cluster.id, namespace, name),
    [cluster.id, namespace, name, changes],
  );
  const guarded = usePackageGuard(cluster.id, namespace, name);
  const list = `/clusters/${cluster.id}/packages`;
  const newest = data?.versions[0];
  const state = newest && packageState(newest);
  return (
    <div className="flex flex-col gap-10">
      <div>
        <SectionTitle
          right={
            <div className="flex flex-wrap gap-2">
              {data && !cluster.read_only && (
                <>
                  <Button size="sm" onClick={() => navigate(`${list}/${namespace}/${name}/update`)}>
                    Update or change settings
                  </Button>
                  <Button size="sm" variant="danger" onClick={() => setRemoving(true)}>
                    Remove
                  </Button>
                </>
              )}
              <Button size="sm" variant="secondary" onClick={() => navigate(list)}>
                All packages
              </Button>
            </div>
          }
        >
          {name}
        </SectionTitle>
        {newest && (
          <p className="text-sm text-muted">
            <StateText version={newest} /> · {newest.chart_version ? `Version ${newest.chart_version} in` : "In"} the namespace {namespace}
          </p>
        )}
        {newest?.about && <p className="mt-1 text-sm text-muted">{newest.about}</p>}
        {(guarded.guard || guarded.error) && (
          <div className="mt-4">
            <FateNotice guarded={guarded} change="update" />
          </div>
        )}
        {state?.help && state.command && (
          <div className="mt-4 flex flex-col gap-3">
            <Notice kind="warning">{state.help}</Notice>
            <CommandBlock>{state.command}</CommandBlock>
          </div>
        )}
      </div>
      {!data ? (
        <Loading error={error} />
      ) : (
        <>
          <History versions={data.versions} older={data.older} onGoBack={cluster.read_only ? undefined : setBackTo} />
          <Settings details={data} />
          <Source details={data} />
        </>
      )}
      {backTo && (
        <GoBackModal
          cluster={cluster}
          to={backTo}
          guarded={guarded}
          onClose={() => setBackTo(null)}
          onDone={() => {
            setBackTo(null);
            setChanges((count) => count + 1);
          }}
        />
      )}
      {removing && (
        <RemoveModal cluster={cluster} namespace={namespace} name={name} guarded={guarded} onClose={() => setRemoving(false)} onDone={() => navigate(list)} />
      )}
    </div>
  );
}
