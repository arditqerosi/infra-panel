import { useEffect, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { serviceRef } from "@/lib/format";
import { useService } from "@/di";
import { TunnelService } from "@/services/tunnel.service";
import { Button, Card, TextField } from "@/components";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import type { TunnelInfo } from "@/types";

export function TunnelsTab() {
  const tunnelService = useService(TunnelService);
  const { cluster, profile } = useCluster();
  const [tunnels, setTunnels] = useState<TunnelInfo[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [custom, setCustom] = useState({ service: "", port: "" });
  const presets = profile?.profile.tunnels ?? [];

  function load() {
    tunnelService.listTunnels(cluster.id).then(setTunnels).catch((e) => setError(String(e)));
  }
  useEffect(load, [cluster.id]);

  async function open(name: string, service: string, localPort?: number) {
    setBusy(service);
    setError(null);
    try {
      await tunnelService.openTunnel(cluster.id, name, service, localPort);
      load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function close(id: string) {
    await tunnelService.closeTunnel(id).catch((e) => setError(String(e)));
    load();
  }

  const openByTarget = new Map(tunnels.map((t) => [t.target, t]));

  return (
    <div className="flex flex-col gap-10">
      <Notice>
        A tunnel opens a port on this machine only (127.0.0.1) and carries it into the cluster through the Kubernetes
        API. Nothing is exposed on the server, and it closes when the app does.
      </Notice>
      {error && <Notice kind="error">{error}</Notice>}

      <Card flat className="-m-1 overflow-x-auto p-1">
        <SectionTitle right={<Button size="sm" variant="secondary" onClick={load}>Reload</Button>}>Tunnels</SectionTitle>
        <table className="w-full">
          <thead>
            <tr>
              <th className={th}>Name</th>
              <th className={th}>In the cluster</th>
              <th className={th}>On this machine</th>
              <th className={th}>Connections</th>
              <th className={th} />
            </tr>
          </thead>
          <tbody>
            {presets.map((preset) => {
              const target = serviceRef(preset.service);
              const tunnel = openByTarget.get(target);
              return (
                <tr key={target} className="border-t border-line">
                  <td className={`${td} font-medium`}>{preset.name}</td>
                  <td className={`${td} font-mono text-xs`}>{target}</td>
                  <td className={`${td} font-mono text-xs`}>{tunnel ? `127.0.0.1:${tunnel.local_port}` : "–"}</td>
                  <td className={td}>
                    {tunnel ? tunnel.connections : "–"}
                    {tunnel?.last_error && <span className="block text-xs text-badink">{tunnel.last_error}</span>}
                  </td>
                  <td className={`${td} text-right whitespace-nowrap`}>
                    {tunnel ? (
                      <>
                        {preset.open && (
                          <Button size="sm" variant="secondary" onClick={() => openUrl(preset.open!.replace("{port}", String(tunnel.local_port)))}>
                            Open in browser
                          </Button>
                        )}{" "}
                        <Button size="sm" variant="danger" onClick={() => close(tunnel.id)}>
                          Close
                        </Button>
                      </>
                    ) : (
                      <Button size="sm" loading={busy === target} onClick={() => open(preset.name, target, preset.local_port ?? undefined)}>
                        Open
                      </Button>
                    )}
                  </td>
                </tr>
              );
            })}
            {tunnels
              .filter((t) => !presets.some((p) => serviceRef(p.service) === t.target))
              .map((tunnel) => (
                <tr key={tunnel.id} className="border-t border-line">
                  <td className={`${td} font-medium`}>{tunnel.name}</td>
                  <td className={`${td} font-mono text-xs`}>{tunnel.target}</td>
                  <td className={`${td} font-mono text-xs`}>127.0.0.1:{tunnel.local_port}</td>
                  <td className={td}>{tunnel.connections}</td>
                  <td className={`${td} text-right`}>
                    <Button size="sm" variant="danger" onClick={() => close(tunnel.id)}>
                      Close
                    </Button>
                  </td>
                </tr>
              ))}
          </tbody>
        </table>

        <div className="mt-5 pt-4 border-t border-line flex flex-wrap items-end gap-2">
          <TextField
            className="min-w-64 flex-1"
            label="Another service"
            mono
            placeholder="namespace/service:port (or namespace/pod/name:port)"
            value={custom.service}
            onChange={(service) => setCustom({ ...custom, service })}
          />
          <TextField
            className="w-36"
            label="Local port"
            type="number"
            placeholder="any free"
            value={custom.port}
            onChange={(port) => setCustom({ ...custom, port })}
          />
          <Button
            disabled={!custom.service.trim()}
            loading={busy === custom.service.trim()}
            onClick={() => open(custom.service.trim(), custom.service.trim(), custom.port ? Number(custom.port) : undefined)}
          >
            Open
          </Button>
        </div>
      </Card>
    </div>
  );
}
