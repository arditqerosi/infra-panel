import { useState } from "react";
import { useService } from "@/di";
import { ServerService } from "@/services/server.service";
import type { Server } from "@/types";
import { Form } from "@/components/Form";
import { EMPTY_SERVER, ServerFields, type ServerForm } from "@/components/ServerFields";

interface Props {
  onServerAdded: (server: Server) => void;
  onCancel: () => void;
}

export function AddServerForm({ onServerAdded, onCancel }: Props) {
  const serverService = useService(ServerService);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState<ServerForm>(EMPTY_SERVER);

  async function handleSubmit() {
    setLoading(true);
    setError(null);

    try {
      const server = await serverService.createServer(form);
      onServerAdded(server);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }

  return (
    <Form
      error={error}
      busy={loading}
      submitText="Add Server"
      busyText="Adding Server..."
      onSubmit={handleSubmit}
      onCancel={onCancel}
    >
      <ServerFields form={form} onChange={setForm} />
    </Form>
  );
}
