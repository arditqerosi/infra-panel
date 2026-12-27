import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ServerService } from "@/services/server.service";
import { inventoryChanged } from "@/lib/inventory";
import type { Server } from "@/types";
import { RunOnServersModal } from "@/components/RunOnServersModal";
import { ServerList, Button, Card, PageHeader, Spinner } from "@/components";

export function ServersPage() {
  const serverService = useService(ServerService);
  const navigate = useNavigate();
  const [servers, setServers] = useState<Server[]>([]);
  const [loading, setLoading] = useState(true);
  const [running, setRunning] = useState(false);

  async function loadServers() {
    setLoading(true);
    try {
      const list = await serverService.listServers();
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
        {servers.length > 1 && (
          <Button variant="secondary" onClick={() => setRunning(true)}>
            Run command
          </Button>
        )}
        <Button onClick={() => navigate("/servers/add")}>Add server</Button>
      </PageHeader>
      {running && <RunOnServersModal servers={servers} onClose={() => setRunning(false)} />}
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
