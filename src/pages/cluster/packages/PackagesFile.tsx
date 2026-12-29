import { useEffect, useState } from "react";
import { useService } from "@/di";
import { PackagesService } from "@/services/packages.service";
import { Button } from "@/components";
import { Form } from "@/components/Form";
import { TextField } from "@/components/TextField";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { whyNotInstalled } from "@/lib/savedPackages";
import { useAction } from "@/lib/useAction";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { PackagePage } from "@/pages/cluster/packages/PackagePage";
import type { OpenedPackages, SavedPackage } from "@/types";

type Result = "waits" | "works" | "done";

function missingSources(packages: SavedPackage[]): string[] {
  return [...new Set(packages.filter((one) => one.source && !one.source_listed).map((one) => one.source!.source))];
}

/** Installs the packages of a file again, one after the other, and stops at the first error. */
export function PackagesFile() {
  const packagesService = useService(PackagesService);
  const { cluster } = useCluster();
  const { busy, error, run } = useAction();
  const [passphrase, setPassphrase] = useState("");
  const [confirmed, setConfirmed] = useState("");
  const [file, setFile] = useState<OpenedPackages | null>(null);
  const [results, setResults] = useState<Record<number, Result>>({});

  // The passwords of the file are kept by the app only while this page is open.
  useEffect(() => () => void packagesService.closeFile(), []);

  const open = () =>
    run(async () => {
      const opened = await packagesService.openFile(cluster.id, passphrase);
      if (!opened) return;
      setFile(opened);
      setResults({});
      setPassphrase("");
    });

  const addSources = (addresses: string[]) =>
    run(async () => {
      for (const address of addresses) {
        await packagesService.addSource(address);
        setFile(
          (now) =>
            now && {
              ...now,
              packages: now.packages.map((one) => (one.source?.source === address ? { ...one, source_listed: true } : one)),
            },
        );
      }
    });

  const packages = file?.packages ?? [];
  const ready = packages.map((_, index) => index).filter((index) => !whyNotInstalled(packages[index]) && results[index] !== "done");
  const missing = missingSources(packages);

  const install = () =>
    run(async () => {
      for (const index of ready) {
        setResults((now) => ({ ...now, [index]: "works" }));
        try {
          await packagesService.installSaved(cluster.id, file!.id, index, confirmed);
        } catch (e) {
          setResults((now) => ({ ...now, [index]: "waits" }));
          throw `${packages[index].name}: ${String(e)}`;
        }
        setResults((now) => ({ ...now, [index]: "done" }));
      }
    });

  const production = cluster.environment === "production";
  return (
    <PackagePage
      title="Install packages from a file"
      about="A file that this app saved from another cluster. Volumes and databases come from their own backups."
    >
      <Form className="max-w-xl space-y-4" submitText="Open a file" busy={busy && !file} onSubmit={open}>
        <TextField label="Passphrase" note="only for a locked file" type="password" value={passphrase} onChange={setPassphrase} />
      </Form>
      {error && <Notice kind="error">{error}</Notice>}
      {file && (
        <section className="flex flex-col gap-4">
          <SectionTitle>In this order</SectionTitle>
          {missing.length > 0 && (
            <div className="flex flex-col gap-3 items-start">
              <Notice kind="warning">{`These sources are not in your list. Add them only if you trust the file:\n${missing.join("\n")}`}</Notice>
              <Button size="sm" loading={busy} onClick={() => addSources(missing)}>
                {missing.length === 1 ? "Add this source" : "Add these sources"}
              </Button>
            </div>
          )}
          <div className="overflow-x-auto">
            <table className="w-full">
              <thead>
                <tr>
                  <th className={th}>Package</th>
                  <th className={th}>Version</th>
                  <th className={th}>What happens</th>
                </tr>
              </thead>
              <tbody>
                {packages.map((one, index) => {
                  const why = whyNotInstalled(one);
                  return (
                    <tr key={`${one.namespace}/${one.name}`} className="border-t border-line">
                      <td className={`${td} max-w-sm`}>
                        <span className="font-medium break-words">{one.name}</span>
                        <span className="block text-xs text-muted">In {one.namespace}</span>
                      </td>
                      <td className={td}>
                        {one.version}
                        <span className="block text-xs text-muted">Chart {one.chart}</span>
                      </td>
                      <td className={td}>
                        {results[index] === "done" ? (
                          <span className="text-fineink">Installed</span>
                        ) : results[index] === "works" ? (
                          <span className="text-busyink">Helm works on it…</span>
                        ) : (
                          (why ?? "Will be installed")
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          {ready.length > 0 && (
            <Form className="max-w-xl space-y-4" onSubmit={install}>
              {production && <TextField label={`Type ${cluster.name} to confirm`} value={confirmed} onChange={setConfirmed} />}
              <Button type="submit" loading={busy} disabled={production && confirmed !== cluster.name}>
                {ready.length === 1 ? "Install one package" : `Install ${ready.length} packages`}
              </Button>
              <p className="text-sm text-muted">Stay on this page: after leaving it, Helm finishes only the package it works on.</p>
            </Form>
          )}
        </section>
      )}
    </PackagePage>
  );
}
