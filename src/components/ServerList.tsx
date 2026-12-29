import { useState } from "react";
import { useService } from "@/di";
import { ServerService } from "@/services/server.service";
import type { Server } from "@/types";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Card } from "@/components/Card";
import { Button } from "@/components/Button";
import { ServerHealthInfo } from "@/components/ServerHealthInfo";
import { ServerIcon } from "@/components/ServerIcon";
import { Notice } from "@/components/infra/bits";
import { useServerHealth } from "@/lib/useServerHealth";

type ConnectionStatus = "success" | "failed" | "pending" | "unknown";

interface Props {
  servers: Server[];
  onRefresh: () => void;
  onSelectServer: (server: Server) => void;
  onEditServer?: (server: Server) => void;
}

const TestIcon = (
  <svg className="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
    <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M13 10V3L4 14h7v7l9-11h-7z" />
  </svg>
);

const EditIcon = (
  <svg className="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
    <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M15.232 5.232l3.536 3.536m-2.036-5.036a2.5 2.5 0 113.536 3.536L6.5 21.036H3v-3.572L16.732 3.732z" />
  </svg>
);

const TrashIcon = (
  <svg className="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
    <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M19 7l-.867 12.142A2 2 0 0116.138 21H7.862a2 2 0 01-1.995-1.858L5 7m5 4v6m4-6v6m1-10V4a1 1 0 00-1-1h-4a1 1 0 00-1 1v3M4 7h16" />
  </svg>
);

export function ServerList({ servers, onRefresh, onSelectServer, onEditServer }: Props) {
  const serverService = useService(ServerService);
  const health = useServerHealth();
  const [testing, setTesting] = useState<string | null>(null);
  const [testResult, setTestResult] = useState<{
    id: string;
    success: boolean;
    message: string;
  } | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<Server | null>(null);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [statusMap, setStatusMap] = useState<Record<string, ConnectionStatus>>({});

  function getStatus(serverId: string): ConnectionStatus {
    if (testing === serverId) return "pending";
    const seen = health[serverId];
    if (seen) return seen.problems.length > 0 ? "failed" : "success";
    return statusMap[serverId] || "unknown";
  }

  async function testConnection(server: Server) {
    setTesting(server.id);
    setTestResult(null);
    try {
      const result = await serverService.testServerConnection(server.id);
      setTestResult({ id: server.id, success: true, message: result });
      setStatusMap((prev) => ({ ...prev, [server.id]: "success" }));
    } catch (e) {
      setTestResult({
        id: server.id,
        success: false,
        message: String(e),
      });
      setStatusMap((prev) => ({ ...prev, [server.id]: "failed" }));
    } finally {
      setTesting(null);
    }
  }

  async function confirmDelete() {
    if (!deleteTarget) return;
    setDeleteError(null);
    try {
      await serverService.deleteServer(deleteTarget.id);
      onRefresh();
    } catch (e) {
      setDeleteError(`${deleteTarget.name} was not deleted: ${e}`);
    } finally {
      setDeleteTarget(null);
    }
  }

  if (servers.length === 0) {
    return (
      <Card className="p-12 text-center">
        <div className="w-16 h-16 mx-auto mb-4 rounded-full bg-soft flex items-center justify-center">
          <svg
            className="w-8 h-8 text-accent"
            fill="none"
            stroke="currentColor"
            viewBox="0 0 24 24"
          >
            <path
              strokeLinecap="round"
              strokeLinejoin="round"
              strokeWidth={1.5}
              d="M5 12h14M5 12a2 2 0 01-2-2V6a2 2 0 012-2h14a2 2 0 012 2v4a2 2 0 01-2 2M5 12a2 2 0 00-2 2v4a2 2 0 002 2h14a2 2 0 002-2v-4a2 2 0 00-2-2"
            />
          </svg>
        </div>
        <h3 className="text-lg font-medium text-ink mb-2">
          No servers yet
        </h3>
        <p className="text-muted">
          Add your first server to get started
        </p>
      </Card>
    );
  }

  return (
    <div className="space-y-4">
      {deleteError && <Notice kind="error">{deleteError}</Notice>}
      {servers.map((server) => (
        <Card key={server.id} className="p-5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div
              className="cursor-pointer min-w-0 flex-1 flex items-center gap-4"
              onClick={() => onSelectServer(server)}
            >
              <ServerIcon status={getStatus(server.id)} />
              <div>
                <h3 className="font-semibold text-ink">
                  {server.name}
                </h3>
                <p className="text-sm text-muted font-mono">
                  {server.username}@{server.host}:{server.port}
                </p>
              </div>
            </div>
            <div className="flex items-center gap-2">
              <Button
                variant="secondary"
                size="icon"
                icon={TestIcon}
                loading={testing === server.id}
                onClick={(e) => {
                  e.stopPropagation();
                  testConnection(server);
                }}
                title="Test connection"
              />

              {onEditServer && (
                <Button
                  variant="secondary"
                  size="icon"
                  icon={EditIcon}
                  onClick={(e) => {
                    e.stopPropagation();
                    onEditServer(server);
                  }}
                  title="Edit server"
                />
              )}

              <Button
                variant="danger"
                size="icon"
                icon={TrashIcon}
                onClick={(e) => {
                  e.stopPropagation();
                  setDeleteTarget(server);
                }}
                title="Delete server"
              />
            </div>
          </div>
          {health[server.id] && (
            <div className="mt-4">
              <ServerHealthInfo health={health[server.id]} />
            </div>
          )}
          {testResult?.id === server.id && (
            <div
              className={`mt-4 p-4 rounded-xl ${
                testResult.success ? "status-success" : "status-error"
              }`}
            >
              <div className="flex items-center gap-2 mb-2">
                {testResult.success ? (
                  <svg className="w-5 h-5" fill="currentColor" viewBox="0 0 20 20">
                    <path
                      fillRule="evenodd"
                      d="M10 18a8 8 0 100-16 8 8 0 000 16zm3.707-9.293a1 1 0 00-1.414-1.414L9 10.586 7.707 9.293a1 1 0 00-1.414 1.414l2 2a1 1 0 001.414 0l4-4z"
                      clipRule="evenodd"
                    />
                  </svg>
                ) : (
                  <svg className="w-5 h-5" fill="currentColor" viewBox="0 0 20 20">
                    <path
                      fillRule="evenodd"
                      d="M10 18a8 8 0 100-16 8 8 0 000 16zM8.707 7.293a1 1 0 00-1.414 1.414L8.586 10l-1.293 1.293a1 1 0 101.414 1.414L10 11.414l1.293 1.293a1 1 0 001.414-1.414L11.414 10l1.293-1.293a1 1 0 00-1.414-1.414L10 8.586 8.707 7.293z"
                      clipRule="evenodd"
                    />
                  </svg>
                )}
                <span className="font-medium">
                  {testResult.success ? "Connection successful" : "Connection failed"}
                </span>
              </div>
              <pre className="whitespace-pre-wrap font-mono text-xs opacity-80">
                {testResult.message}
              </pre>
            </div>
          )}
        </Card>
      ))}

      <ConfirmModal
        open={deleteTarget !== null}
        title="Delete Server"
        message={`Are you sure you want to delete "${deleteTarget?.name}"? This will also delete all associated projects and deployments.`}
        confirmText="Delete"
        onConfirm={confirmDelete}
        onCancel={() => setDeleteTarget(null)}
        danger
      />
    </div>
  );
}
