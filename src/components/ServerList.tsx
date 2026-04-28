import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Server } from "../types";

interface Props {
  servers: Server[];
  onRefresh: () => void;
  onSelectServer: (server: Server) => void;
}

export function ServerList({ servers, onRefresh, onSelectServer }: Props) {
  const [testing, setTesting] = useState<string | null>(null);
  const [testResult, setTestResult] = useState<{
    id: string;
    success: boolean;
    message: string;
  } | null>(null);

  async function testConnection(server: Server) {
    setTesting(server.id);
    setTestResult(null);
    try {
      const result = await invoke<string>("test_server_connection", {
        id: server.id,
      });
      setTestResult({ id: server.id, success: true, message: result });
    } catch (e) {
      setTestResult({
        id: server.id,
        success: false,
        message: String(e),
      });
    } finally {
      setTesting(null);
    }
  }

  async function deleteServer(id: string) {
    if (!confirm("Delete this server?")) return;
    try {
      await invoke("delete_server", { id });
      onRefresh();
    } catch (e) {
      alert(`Failed to delete: ${e}`);
    }
  }

  if (servers.length === 0) {
    return (
      <div className="glass-card rounded-2xl p-12 text-center">
        <div className="w-16 h-16 mx-auto mb-4 rounded-2xl bg-gradient-to-br from-indigo-500/20 to-purple-500/20 flex items-center justify-center">
          <svg
            className="w-8 h-8 text-indigo-500 dark:text-indigo-400"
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
        <h3 className="text-lg font-medium text-gray-800 dark:text-white mb-2">
          No servers yet
        </h3>
        <p className="text-gray-500 dark:text-gray-400">
          Add your first server to get started
        </p>
      </div>
    );
  }

  return (
    <div className="space-y-4">
      {servers.map((server) => (
        <div key={server.id} className="glass-card rounded-2xl p-5">
          <div className="flex items-center justify-between">
            <div
              className="cursor-pointer flex-1 flex items-center gap-4"
              onClick={() => onSelectServer(server)}
            >
              <div className="w-12 h-12 rounded-xl bg-gradient-to-br from-emerald-400 to-cyan-500 flex items-center justify-center shadow-lg">
                <svg
                  className="w-6 h-6 text-white"
                  fill="none"
                  stroke="currentColor"
                  viewBox="0 0 24 24"
                >
                  <path
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    strokeWidth={2}
                    d="M5 12h14M5 12a2 2 0 01-2-2V6a2 2 0 012-2h14a2 2 0 012 2v4a2 2 0 01-2 2M5 12a2 2 0 00-2 2v4a2 2 0 002 2h14a2 2 0 002-2v-4a2 2 0 00-2-2"
                  />
                </svg>
              </div>
              <div>
                <h3 className="font-semibold text-gray-800 dark:text-white">
                  {server.name}
                </h3>
                <p className="text-sm text-gray-500 dark:text-gray-400 font-mono">
                  {server.username}@{server.host}:{server.port}
                </p>
              </div>
            </div>
            <div className="flex gap-2">
              <button
                onClick={() => testConnection(server)}
                disabled={testing === server.id}
                className="px-4 py-2 text-sm rounded-xl btn-secondary text-gray-700 dark:text-gray-200 disabled:opacity-50"
              >
                {testing === server.id ? (
                  <span className="flex items-center gap-2">
                    <span className="w-4 h-4 border-2 border-indigo-500 border-t-transparent rounded-full animate-spin" />
                    Testing
                  </span>
                ) : (
                  "Test"
                )}
              </button>
              <button
                onClick={() => deleteServer(server.id)}
                className="px-4 py-2 text-sm rounded-xl btn-danger"
              >
                Delete
              </button>
            </div>
          </div>
          {testResult?.id === server.id && (
            <div
              className={`mt-4 p-4 rounded-xl ${
                testResult.success ? "status-success" : "status-error"
              }`}
            >
              <div className="flex items-center gap-2 mb-2">
                {testResult.success ? (
                  <svg
                    className="w-5 h-5"
                    fill="currentColor"
                    viewBox="0 0 20 20"
                  >
                    <path
                      fillRule="evenodd"
                      d="M10 18a8 8 0 100-16 8 8 0 000 16zm3.707-9.293a1 1 0 00-1.414-1.414L9 10.586 7.707 9.293a1 1 0 00-1.414 1.414l2 2a1 1 0 001.414 0l4-4z"
                      clipRule="evenodd"
                    />
                  </svg>
                ) : (
                  <svg
                    className="w-5 h-5"
                    fill="currentColor"
                    viewBox="0 0 20 20"
                  >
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
        </div>
      ))}
    </div>
  );
}
