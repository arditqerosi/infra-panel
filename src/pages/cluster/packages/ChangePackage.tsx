import { useState } from "react";
import { Link } from "react-router-dom";
import { useService } from "@/di";
import { GitopsService } from "@/services/gitops.service";
import { PackagesService } from "@/services/packages.service";
import { Button } from "@/components";
import { CodeArea, codeBox, codeColors } from "@/components/CodeArea";
import { FieldLabel } from "@/components/FieldLabel";
import { TextField } from "@/components/TextField";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { secretPlaces } from "@/lib/chartSettings";
import { useAction } from "@/lib/useAction";
import { useLoad } from "@/pages/cluster/config/useLoad";
import { ChangePreview } from "@/pages/cluster/packages/ChangePreview";
import { ChartPicker, VersionPicker } from "@/pages/cluster/packages/ChartPicker";
import { ConfirmChange } from "@/pages/cluster/packages/ConfirmChange";
import { PasswordSecret } from "@/pages/cluster/packages/PasswordSecret";
import type { ChartSource, Cluster, PackagePreview, WantedPackage } from "@/types";

interface Props {
  cluster: Cluster;
  sources: ChartSource[];
  start: WantedPackage;
  /** The version that is installed. Without it this is a first install. */
  installed?: string;
}

function Defaults({ text }: { text: string }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="flex flex-col gap-2 items-start">
      <Button size="sm" variant="secondary" aria-expanded={open} onClick={() => setOpen(!open)}>
        {open ? "Hide the default settings" : "Show all settings and their defaults"}
      </Button>
      {open && (
        <pre className={`${codeBox} max-h-96`} style={codeColors} tabIndex={0} aria-label="Default settings">
          {text || "This chart has no settings."}
        </pre>
      )}
    </div>
  );
}

/** Chooses, edits, previews and makes a change. The same for a new package and an installed one. */
export function ChangePackage({ cluster, sources, start, installed }: Props) {
  const packagesService = useService(PackagesService);
  const gitopsService = useService(GitopsService);
  const { busy, error, run } = useAction();
  const [wanted, setWanted] = useState(start);
  const [preview, setPreview] = useState<PackagePreview | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const chosen = Boolean(wanted.source.source && wanted.source.chart);
  const { data: defaults, error: defaultsError } = useLoad<string | null>(
    async () => (chosen && wanted.version ? packagesService.chartDefaults(wanted.source, wanted.version) : null),
    [wanted.source.source, wanted.source.chart, wanted.version],
  );
  const places = secretPlaces(defaults ?? "");

  /** A preview counts only for what it was made with. */
  function edit(change: Partial<WantedPackage>) {
    setWanted((before) => ({ ...before, ...change }));
    setPreview(null);
  }

  if (done !== null) {
    return (
      <div className="flex flex-col gap-4 items-start">
        <Notice>
          {wanted.name} {wanted.version} {installed ? "is updated" : "is installed"}, and its programs run.
        </Notice>
        <pre className={`${codeBox} max-h-80`} style={codeColors} tabIndex={0} aria-label="What Helm said">
          {done}
        </pre>
        <Link className="text-sm text-ink underline" to={`/clusters/${cluster.id}/packages/${wanted.namespace}/${wanted.name}`}>
          Open {wanted.name}
        </Link>
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-8">
      <section className="flex flex-col gap-4">
        <SectionTitle>Package</SectionTitle>
        <ChartPicker
          sources={sources}
          value={wanted.source}
          onChange={(source) =>
            edit({ source, version: "", name: wanted.name || source.chart, namespace: wanted.namespace || source.chart })
          }
        />
        {chosen && (
          <VersionPicker source={wanted.source} value={wanted.version} installed={installed} onChange={(version) => edit({ version })} />
        )}
        {!installed && (
          <div className="flex flex-wrap gap-4 max-w-xl">
            <TextField className="flex-1 min-w-48" label="Name" mono value={wanted.name} onChange={(name) => edit({ name })} />
            <TextField
              className="flex-1 min-w-48"
              label="Namespace"
              mono
              value={wanted.namespace}
              onChange={(namespace) => edit({ namespace })}
              hint={cluster.namespaces ? `One of ${cluster.namespaces}.` : "Best one of its own."}
            />
          </div>
        )}
      </section>

      {chosen && (
        <section className="flex flex-col gap-4">
          <SectionTitle>Settings</SectionTitle>
          <div>
            <FieldLabel label="Only what should differ from the defaults" />
            <CodeArea className="h-64" value={wanted.settings} onChange={(settings) => edit({ settings })} />
          </div>
          {installed && wanted.settings.includes("(hidden)") && (
            <p className="text-sm text-muted">Where it says (hidden), the installed password stays. Type over it to change it.</p>
          )}
          {defaultsError ? <Notice kind="error">{defaultsError}</Notice> : defaults !== null && <Defaults text={defaults} />}
          {places.length > 0 && <PasswordSecret clusterId={cluster.id} namespace={wanted.namespace} name={wanted.name} places={places} />}
        </section>
      )}

      {chosen && !preview && (
        <div className="flex flex-col gap-3 items-start">
          <Button
            loading={busy}
            disabled={!wanted.version || !wanted.name || !wanted.namespace}
            onClick={() => run(async () => setPreview(await packagesService.preview(cluster.id, wanted)))}
          >
            {busy ? "Asking the cluster…" : "Show what changes"}
          </Button>
          {error && <Notice kind="error">{error}</Notice>}
        </div>
      )}

      {preview && (
        <>
          <ChangePreview preview={preview} />
          <ConfirmChange
            name={wanted.name}
            asksName={cluster.environment === "production"}
            asksWhy
            preview={preview}
            submitText={installed ? `Update to ${wanted.version}` : `Install ${wanted.name}`}
            onConfirm={async ({ why, confirmed, overwrite }) => {
              setDone(await packagesService.change(cluster.id, { ...wanted, overwrite }, preview, why, confirmed));
              // The package can be Argo CD or Flux, which have a page of their own.
              gitopsService.lookForTools(cluster.id).catch(() => {});
            }}
          />
        </>
      )}
    </div>
  );
}
