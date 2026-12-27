import { useState } from "react";
import { useService } from "@/di";
import { ServerUpkeepService } from "@/services/server-upkeep.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import type { ImageCleanUp, ImageSpace } from "@/types";

const ACTIONS: Record<ImageCleanUp, { button: string; title: string; message: string }> = {
  leftovers: {
    button: "Remove leftovers",
    title: "Remove images without a name?",
    message: "These are left over from earlier builds and pulls, and no container uses them. This cannot be undone.",
  },
  unused: {
    button: "Remove all unused",
    title: "Remove every image that no container uses?",
    message:
      "This includes the images of projects that are stopped with their containers removed. They are downloaded or built again at the next deploy or rollback, so an image that was only built on this server and has no source here is lost. This cannot be undone.",
  },
  cache: {
    button: "Clear build cache",
    title: "Clear the build cache?",
    message: "The next build of each project takes longer, because it starts from nothing. This cannot be undone.",
  },
};

const NAMES: Record<string, string> = { "Local Volumes": "Volumes (your data)" };

/** What Docker keeps on a server, and what of it can go. */
export function ImagesPanel({ serverId }: { serverId: string }) {
  const serverUpkeepService = useService(ServerUpkeepService);
  const [space, setSpace] = useState<ImageSpace | null>(null);
  const [asking, setAsking] = useState<ImageCleanUp | null>(null);
  const [busy, setBusy] = useState<ImageCleanUp | "load" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [freed, setFreed] = useState<string | null>(null);

  async function run(name: ImageCleanUp | "load", action: () => Promise<unknown>) {
    setBusy(name);
    setError(null);
    try {
      await action();
      setSpace(await serverUpkeepService.imageSpace(serverId));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  return (
    <div className="mt-10">
      <SectionTitle
        right={
          <Button size="sm" variant="secondary" loading={busy === "load"} disabled={!!busy} onClick={() => run("load", async () => setFreed(null))}>
            {space ? "Reload" : "Show disk use"}
          </Button>
        }
      >
        Docker disk use
      </SectionTitle>
      <div className="flex flex-col gap-3">
        {error && <Notice kind="error">{error}</Notice>}
        {freed && <Notice>{freed} freed.</Notice>}
        {space && (
          <Card className="p-4">
            <table className="w-full">
              <thead>
                <tr>
                  <th className={th}>Kind</th>
                  <th className={th}>Size</th>
                  <th className={th}>Not in use</th>
                </tr>
              </thead>
              <tbody>
                {space.space.map((row) => (
                  <tr key={row.kind} className="border-t border-line">
                    <td className={td}>{NAMES[row.kind] ?? row.kind}</td>
                    <td className={td}>{row.size}</td>
                    <td className={td}>{row.reclaimable}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            {space.unused.length > 0 && (
              <details className="mt-3 px-3 text-sm">
                <summary className="cursor-pointer text-ink">Images that no container uses ({space.unused.length})</summary>
                <ul className="mt-2 max-h-60 overflow-auto font-mono text-xs leading-6 text-ink">
                  {space.unused.map((image, index) => (
                    <li key={index} className="flex gap-4">
                      <span className={`flex-1 break-all ${image.name ? "" : "text-muted"}`}>{image.name ?? "without a name"}</span>
                      <span className="text-muted">{image.age}</span>
                      <span className="w-20 text-right">{image.size}</span>
                    </li>
                  ))}
                </ul>
              </details>
            )}
            <div className="mt-4 flex flex-wrap gap-2 px-3">
              {(Object.keys(ACTIONS) as ImageCleanUp[]).map((what) => (
                <Button key={what} size="sm" variant={what === "leftovers" ? "secondary" : "danger"} loading={busy === what} disabled={!!busy} onClick={() => setAsking(what)}>
                  {ACTIONS[what].button}
                </Button>
              ))}
            </div>
            <p className="mt-3 px-3 text-xs text-muted">Volumes are never touched. Images share parts, so less may be freed than their sizes add up to.</p>
          </Card>
        )}
      </div>
      <ConfirmModal
        open={!!asking}
        danger
        title={asking ? ACTIONS[asking].title : ""}
        message={asking ? ACTIONS[asking].message : ""}
        confirmText="Remove"
        onConfirm={() => {
          const what = asking;
          setAsking(null);
          if (what) run(what, async () => setFreed(await serverUpkeepService.cleanImages(serverId, what)));
        }}
        onCancel={() => setAsking(null)}
      />
    </div>
  );
}
