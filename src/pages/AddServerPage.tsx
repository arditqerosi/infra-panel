import { useNavigate } from "react-router-dom";
import type { Server } from "@/types";
import { PageHeader, AddServerForm, Card } from "@/components";

export function AddServerPage() {
  const navigate = useNavigate();

  function handleServerAdded(_server: Server) {
    navigate("/servers");
  }

  return (
    <div className="max-w-2xl">
      <PageHeader title="Add server" />
      <Card flat>
      <AddServerForm
        onServerAdded={handleServerAdded}
        onCancel={() => navigate("/servers")}
      />
    </Card>
    </div>
  );
}
