import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ServerService } from "@/services/server.service";
import { useCachedList } from "@/lib/cachedList";
import { RunOnServersModal } from "@/components/RunOnServersModal";
import { Notice } from "@/components/infra/bits";
import { ServerList, Button, Card, PageHeader, Spinner } from "@/components";

export function ServersPage() {
  const serverService = useService(ServerService);
  const navigate = useNavigate();
  const { items: servers, loaded, error } = useCachedList(serverService.servers);
  const [running, setRunning] = useState(false);

  if (error && !loaded) return <Notice kind="error">{error}</Notice>;
  if (!loaded) {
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
