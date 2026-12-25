import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import { inventoryChanged } from "@/lib/inventory";
import type { Server } from "@/types";
import { ServerList, Button, Card, PageHeader, Spinner } from "@/components";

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
        <p className="mt-4 text-muted">Loading...</p>
      </Card>
    );
  }

  return (
    <div>
      <PageHeader title="Servers">
        <Button onClick={() => navigate("/servers/add")}>Add server</Button>
      </PageHeader>
      <ServerList
        servers={servers}
        onRefresh={() => {
          loadServers();
          inventoryChanged();
        }}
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
