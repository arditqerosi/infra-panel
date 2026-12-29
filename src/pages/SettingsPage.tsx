import { useEffect, useState } from "react";
import { useService } from "@/di";
import { AppService } from "@/services/app.service";
import { NotificationService } from "@/services/notification.service";
import { Form } from "@/components/Form";
import { Button, Card, PageHeader, TextField } from "@/components";
import { Modal } from "@/components/infra/Modal";
import { AppLockSettings } from "@/components/AppLockSettings";
import { inventoryChanged } from "@/lib/inventory";
import { useStore } from "@/lib/store";
import type { ImportResult } from "@/types";

const MIN_PASSPHRASE = 10;

export function SettingsPage() {
  const appService = useService(AppService);
  const notifications = useService(NotificationService);
  const [version, setVersion] = useState("");
  const { found: update, installing } = useStore(appService.updates);
  const [busy, setBusy] = useState<string | null>(null);
  const [asking, setAsking] = useState<"export" | "import" | null>(null);
  const [passphrase, setPassphrase] = useState("");
  const [repeated, setRepeated] = useState("");

  useEffect(() => {
    appService.appVersion().then(setVersion).catch(() => {});
  }, []);

  async function run(name: string, failed: string, action: () => Promise<void>) {
    setBusy(name);
    try {
      await action();
    } catch (e) {
      notifications.error(failed, String(e));
    } finally {
      setBusy(null);
    }
  }

  function closeDialog() {
    setAsking(null);
    setPassphrase("");
    setRepeated("");
  }

  function transfer(kind: "export" | "import") {
    const secret = passphrase;
    closeDialog();
    if (kind === "export") {
      run(kind, "Not exported", async () => {
        if (await appService.exportSettings(secret)) notifications.success("Exported", "Without the passphrase the file cannot be opened.");
      });
      return;
    }
    run(kind, "Not imported", async () => {
      const result = await appService.importSettings(secret);
      if (!result) return;
      inventoryChanged();
      showImport(result);
    });
  }

  function showImport(result: ImportResult) {
    notifications.success("Imported", `${result.added} added, ${result.skipped} already here and left as they are.`);
    if (result.auto_deploy_off.length > 0) {
      notifications.warning(
        "Auto-deploy is off",
        `For ${result.auto_deploy_off.join(", ")}, so that two computers do not deploy the same commit. Turn it on here once it is off on the other one.`,
      );
    }
    if (result.errors.length > 0) notifications.error("Some things were not imported", result.errors.join("\n"));
  }

  const ready = asking === "import" ? passphrase.length > 0 : passphrase.length >= MIN_PASSPHRASE && passphrase === repeated;

  return (
    <div className="max-w-2xl">
      <PageHeader title="Settings" />
      <div className="flex flex-col gap-4">
        <Card className="p-6">
          <h3 className="text-lg font-semibold text-ink">Version {version}</h3>
          <p className="mt-1 mb-4 text-sm text-muted">
            {update ? `Version ${update.version} is ready to install. The app starts again afterwards.` : "New versions come from the app's releases on GitHub."}
          </p>
          {update?.notes && <p className="mb-4 whitespace-pre-wrap text-sm text-ink">{update.notes}</p>}
          {update ? (
            <Button
              loading={installing}
              disabled={!!busy || installing}
              onClick={appService.installUpdate}
            >
              Install and restart
            </Button>
          ) : (
            <Button
              variant="secondary"
              loading={busy === "check"}
              disabled={!!busy || installing}
              onClick={() =>
                run("check", "Could not check for updates", async () => {
                  if (!(await appService.checkUpdate())) notifications.success("This is the newest version");
                })
              }
            >
              Check for updates
            </Button>
          )}
        </Card>

        <AppLockSettings />

        <Card className="p-6">
          <h3 className="text-lg font-semibold text-ink">Move to another computer</h3>
          <p className="mt-1 mb-4 text-sm text-muted">
            One encrypted file with your servers, projects, clusters, DNS and git accounts, saved commands and watched
            websites, VPN gateways, and all their keys and passwords. Deploy history, the audit log, copies of backups and
            kubeconfig files on this computer are not in it. An import only adds what is missing. Add and remove the
            devices of a VPN gateway on one computer only: the other one does not learn of them.
          </p>
          <div className="flex flex-wrap gap-3">
            <Button loading={busy === "export"} disabled={!!busy || installing} onClick={() => setAsking("export")}>
              Export
            </Button>
            <Button variant="secondary" loading={busy === "import"} disabled={!!busy || installing} onClick={() => setAsking("import")}>
              Import
            </Button>
          </div>
        </Card>
      </div>

      {asking && (
        <Modal title={asking === "export" ? "Export" : "Import"} onClose={closeDialog}>
          <Form
            className="flex flex-col gap-4"
            onSubmit={() => {
              if (ready) transfer(asking);
            }}
          >
            <TextField
              type="password"
              label="Passphrase"
              value={passphrase}
              onChange={setPassphrase}
              hint={
                asking === "export"
                  ? `At least ${MIN_PASSPHRASE} characters. Anyone with the file and the passphrase can sign in to your servers.`
                  : "The one the file was exported with."
              }
            />
            {asking === "export" && (
              <TextField
                type="password"
                label="Passphrase again"
                value={repeated}
                onChange={setRepeated}
                hint={repeated && repeated !== passphrase ? "The two are not the same." : undefined}
              />
            )}
            <Button type="submit" disabled={!ready} className="self-end">
              {asking === "export" ? "Choose where to save" : "Choose the file"}
            </Button>
          </Form>
        </Modal>
      )}
    </div>
  );
}
