import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { DiscoveredProject, Project } from "@/types";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Spinner } from "@/components/Spinner";

interface Props {
  open: boolean;
  serverId: string;
  onImport: (project: Project) => void;
  onClose: () => void;
}

export function DiscoverProjectsModal({ open, serverId, onImport, onClose }: Props) {
  const [scanning, setScanning] = useState(false);
  const [discovered, setDiscovered] = useState<DiscoveredProject[]>([]);
  const [importing, setImporting] = useState<string | null>(null);
  const [scanned, setScanned] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function handleScan() {
    setScanning(true);
    setError(null);
    try {
      const results = await invoke<DiscoveredProject[]>("discover_projects", { serverId });
      setDiscovered(results);
      setScanned(true);
    } catch (e) {
      setError(String(e));
    } finally {
      setScanning(false);
    }
  }

  async function handleImport(dp: DiscoveredProject) {
    setImporting(dp.deploy_path);
    try {
      const project = await invoke<Project>("create_project", {
        data: {
          server_id: serverId,
          name: dp.name,
          deploy_path: dp.deploy_path,
          compose_file: dp.compose_file,
        },
        discovered: true,
      });
      onImport(project);
      setDiscovered((prev) => prev.filter((d) => d.deploy_path !== dp.deploy_path));
    } catch (e) {
      setError(String(e));
    } finally {
      setImporting(null);
    }
  }

  function handleClose() {
    setDiscovered([]);
    setScanned(false);
    setError(null);
    onClose();
  }

  if (!open) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center">
      <div className="absolute inset-0 bg-black/50 backdrop-blur-sm" onClick={handleClose} />
      <Card className="relative p-6 max-w-lg w-full mx-4 shadow-2xl max-h-[80vh] flex flex-col">
        <h3 className="text-lg font-semibold text-gray-800 dark:text-white mb-1">
          Discover Projects
        </h3>
        <p className="text-sm text-gray-500 dark:text-gray-400 mb-4">
          Scan server for existing Docker Compose projects
        </p>

        {!scanned && !scanning && (
          <div className="text-center py-8">
            <div className="w-16 h-16 mx-auto mb-4 rounded-2xl bg-gradient-to-br from-amber-400 to-orange-500 flex items-center justify-center">
              <svg className="w-8 h-8 text-white" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M21 21l-6-6m2-5a7 7 0 11-14 0 7 7 0 0114 0z" />
              </svg>
            </div>
            <p className="text-gray-600 dark:text-gray-300 mb-4">
              Search for docker-compose files in /home, /opt, /srv, /var, /root
            </p>
            <Button onClick={handleScan}>Start Scan</Button>
          </div>
        )}

        {scanning && (
          <div className="text-center py-12">
            <Spinner size="lg" />
            <p className="mt-4 text-gray-600 dark:text-gray-300">Scanning server...</p>
          </div>
        )}

        {scanned && !scanning && (
          <div className="flex-1 overflow-y-auto space-y-2">
            {discovered.length === 0 ? (
              <div className="text-center py-8">
                <p className="text-gray-500 dark:text-gray-400">No compose projects found</p>
              </div>
            ) : (
              discovered.map((dp) => (
                <div
                  key={dp.deploy_path}
                  className="flex items-center justify-between p-3 rounded-xl bg-white/5 dark:bg-white/5 border border-gray-200/20 dark:border-white/10"
                >
                  <div>
                    <h4 className="font-medium text-gray-800 dark:text-white">{dp.name}</h4>
                    <p className="text-xs text-gray-500 dark:text-gray-400 font-mono">{dp.deploy_path}</p>
                    {dp.services.length > 0 && (
                      <div className="flex gap-1 mt-1 flex-wrap">
                        {dp.services.map((s) => (
                          <span
                            key={s}
                            className="text-xs px-1.5 py-0.5 rounded bg-blue-100 dark:bg-blue-900/30 text-blue-700 dark:text-blue-400"
                          >
                            {s}
                          </span>
                        ))}
                      </div>
                    )}
                  </div>
                  <Button
                    size="sm"
                    onClick={() => handleImport(dp)}
                    loading={importing === dp.deploy_path}
                  >
                    Import
                  </Button>
                </div>
              ))
            )}
          </div>
        )}

        {error && (
          <div className="mt-3 p-3 rounded-xl status-error">
            <span className="text-sm">{error}</span>
          </div>
        )}

        <div className="flex justify-end mt-4 pt-3 border-t border-gray-200/20 dark:border-white/10">
          <Button variant="secondary" onClick={handleClose}>
            Close
          </Button>
        </div>
      </Card>
    </div>
  );
}
