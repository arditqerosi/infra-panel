import { useEffect, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ServerService } from "@/services/server.service";
import { Loading } from "@/components/Loading";
import { Form } from "@/components/Form";
import { EMPTY_SERVER, ServerFields, type ServerForm } from "@/components/ServerFields";
import { PageHeader, Button, Card } from "@/components";

export function EditServerPage() {
  const serverService = useService(ServerService);
  const { id } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState<ServerForm>({ ...EMPTY_SERVER, username: "" });

  useEffect(() => {
    async function load() {
      if (!id) return;
      try {
        const server = await serverService.getServer(id);
        if (server) {
          setForm({
            name: server.name,
            host: server.host,
            port: server.port,
            username: server.username,
            auth_type: server.auth_type,
            ssh_private_key: "",
            key_passphrase: "",
            password: "",
            jump_server_id: server.jump_server_id ?? "",
          });
        }
      } catch (e) {
        console.error("Failed to load server:", e);
      } finally {
        setLoading(false);
      }
    }
    load();
  }, [id]);

  async function handleSubmit() {
    setSaving(true);
    setError(null);
    try {
      await serverService.updateServer({
        id: id!,
        name: form.name,
        host: form.host,
        port: form.port,
        username: form.username,
        auth_type: form.auth_type,
        ssh_private_key: form.ssh_private_key || null,
        key_passphrase: form.key_passphrase || null,
        password: form.password || null,
        jump_server_id: form.jump_server_id || null,
      });
      navigate(`/servers/${id}`);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }

  if (loading) {
    return <Loading />;
  }

  return (
    <div className="max-w-2xl">
      <Button variant="secondary" onClick={() => navigate("/servers")} className="mb-6">
        Back
      </Button>

      <PageHeader title="Edit server" />
      <Card flat>
        <Form
          error={error}
          busy={saving}
          submitText="Save Changes"
          busyText="Saving..."
          onSubmit={handleSubmit}
          onCancel={() => navigate("/servers")}
        >
          <ServerFields form={form} onChange={setForm} serverId={id} />
        </Form>
      </Card>
    </div>
  );
}
