import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import type { Server } from "@/types";
import { ServerList, Button, Card, Spinner } from "@/components";

export function ServersPage() {
  const navigate = useNavigate();
  const [servers, setServers] = useState<Server[]>([]);
  const [loading, setLoading] = useState(true);

  async function loadServers() {
    setLoading(true);
    try {
      const list = await invoke<Server[]>("list_servers");
      setServers(list);
    } catch (e) {
      console.error("Failed to load servers:", e);
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    loadServers();
  }, []);

  if (loading) {
    return (
      <Card className="p-12 text-center">
        <Spinner size="lg" />
        <p className="mt-4 text-gray-600 dark:text-gray-300">Loading...</p>
      </Card>
    );
  }

  return (
    <div>
      <div className="flex justify-end mb-6">
        <Button onClick={() => navigate("/servers/add")} className="px-5 py-2.5">
          + Add Server
        </Button>
      </div>
      <ServerList
        servers={servers}
        onRefresh={loadServers}
        onSelectServer={(server) => {
          navigate(`/servers/${server.id}`);
        }}
        onEditServer={(server) => {
          navigate(`/servers/${server.id}/edit`);
        }}
      />
    </div>
  );
}
