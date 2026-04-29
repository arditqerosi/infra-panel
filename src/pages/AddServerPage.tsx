import { useNavigate } from "react-router-dom";
import type { Server } from "@/types";
import { AddServerForm, Card } from "@/components";

export function AddServerPage() {
  const navigate = useNavigate();

  function handleServerAdded(_server: Server) {
    navigate("/servers");
  }

  return (
    <Card className="p-8">
      <h2 className="text-xl font-semibold text-gray-800 dark:text-white mb-6">
        Add Server
      </h2>
      <AddServerForm
        onServerAdded={handleServerAdded}
        onCancel={() => navigate("/servers")}
      />
    </Card>
  );
}
