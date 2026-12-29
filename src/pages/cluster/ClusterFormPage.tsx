import { useEffect, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { ServerService } from "@/services/server.service";
import { Form } from "@/components/Form";
import { Button, Card, ConfirmModal, PageHeader, Select, TextField } from "@/components";
import { FieldLabel } from "@/components/FieldLabel";
import { fieldHint } from "@/components/TextField";
import { Notice } from "@/components/infra/bits";
import type { Cluster, KubeContext, SaveCluster, Server } from "@/types";

const EMPTY: SaveCluster = {
  name: "",
  access_kind: "kubeconfig",
  environment: "local",
  read_only: false,
  profile_path: "infra/panel.yaml",
};


export function ClusterFormPage() {
  const clusterService = useService(ClusterService);
  const serverService = useService(ServerService);
  const { id, ownerId } = useParams<{ id: string; ownerId: string }>();
  const navigate = useNavigate();
  const [form, setForm] = useState<SaveCluster>({ ...EMPTY, part_of: ownerId });
  /** The cluster that this is a project of. */
  const [owner, setOwner] = useState<Cluster | null>(null);
  const [contexts, setContexts] = useState<KubeContext[]>([]);
  const [contextsError, setContextsError] = useState<string | null>(null);
  const [servers, setServers] = useState<Server[]>([]);
  const [keychain, setKeychain] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);

  useEffect(() => {
    serverService.listServers().then(setServers).catch(() => {});
    clusterService.secretStoreAvailable().then(setKeychain).catch(() => setKeychain(false));
    if (id) {
      clusterService
        .getCluster(id)
        .then((cluster) => setForm({ ...cluster, kubeconfig: null }))
        .catch((e) => setError(String(e)));
    }
  }, [id]);

  useEffect(() => {
    if (!form.part_of) return;
    clusterService.getCluster(form.part_of).then(setOwner).catch((e) => setError(String(e)));
  }, [form.part_of]);

  useEffect(() => {
    if (form.part_of || form.access_kind !== "kubeconfig") return;
    setContextsError(null);
    clusterService
      .listKubeContexts(form.kubeconfig_path || undefined)
      .then(setContexts)
      .catch((e) => {
        setContexts([]);
        setContextsError(String(e));
      });
  }, [form.part_of, form.access_kind, form.kubeconfig_path]);

  function set<K extends keyof SaveCluster>(key: K, value: SaveCluster[K]) {
    setForm((old) => ({ ...old, [key]: value }));
  }

  async function submit() {
    if (!isProject && form.access_kind === "ssh_tunnel" && !form.server_id) {
      setError("Choose the server the cluster is reached through.");
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const saved = await clusterService.saveCluster(form);
      navigate(`/clusters/${saved.id}`);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }

  async function remove() {
    if (!id) return;
    try {
      await clusterService.deleteCluster(id);
      navigate(form.part_of ? `/clusters/${form.part_of}` : "/clusters");
    } catch (e) {
      setError(String(e));
      setConfirmDelete(false);
    }
  }

  const more = (form.more_servers ?? "").split(",").filter(Boolean);
  // In the order they were chosen: that is the order in which they are tried.
  function toggleMore(serverId: string) {
    const list = more.includes(serverId) ? more.filter((one) => one !== serverId) : [...more, serverId];
    set("more_servers", list.join(",") || null);
  }

  const monitored = form.monitored ?? form.environment === "production";
  const isProject = !!form.part_of;
  const overSsh = (owner ?? form).access_kind === "ssh_tunnel";

  return (
    <div className="max-w-2xl">
      <Button variant="secondary" onClick={() => navigate(-1)} className="mb-6">
        Back
      </Button>
      <PageHeader
        title={`${id ? "Edit" : "Add"} ${isProject ? "project" : "cluster"}`}
        note={owner && `In ${owner.name}. It is reached in the same way as the cluster.`}
      />
      <Card flat>
        <Form onSubmit={submit} className="flex flex-col gap-4">
          <TextField label="Name" required value={form.name} onChange={(name) => set("name", name)} />

          {!isProject && (
            <div>
              <FieldLabel label="How this machine reaches the cluster" />
              <div className="flex flex-wrap gap-2">
                <Button variant="secondary" active={!overSsh} onClick={() => set("access_kind", "kubeconfig")}>
                  Kubeconfig on this machine
                </Button>
                <Button variant="secondary" active={overSsh} onClick={() => set("access_kind", "ssh_tunnel")}>
                  Through a server (SSH)
                </Button>
              </div>
              <p className={fieldHint}>
                {overSsh
                  ? "The Kubernetes API stays closed to the internet: the panel reaches it through an SSH tunnel to the server."
                  : "For a local cluster (k3d, kind, minikube) or any cluster your kubeconfig already reaches."}
              </p>
            </div>
          )}

          {!isProject && !overSsh && (
            <>
              <TextField
                label="Kubeconfig file"
                placeholder="~/.kube/config"
                value={form.kubeconfig_path ?? ""}
                onChange={(path) => set("kubeconfig_path", path || null)}
              />
              <Select
                label="Context"
                value={form.context ?? ""}
                onChange={(context) => set("context", context || null)}
                options={[
                  { value: "", label: "The file's current context" },
                  ...contexts.map((context) => ({
                    value: context.name,
                    label: `${context.name}${context.current ? " (current)" : ""}`,
                  })),
                ]}
                hint={contextsError && <span className="text-badink">{contextsError}</span>}
              />
            </>
          )}

          {!isProject && overSsh && (
            <>
              <Select
                label="Server"
                placeholder="Choose a server"
                value={form.server_id ?? ""}
                onChange={(serverId) => set("server_id", serverId)}
                options={servers.map((server) => ({
                  value: server.id,
                  label: `${server.name} (${server.username}@${server.host})`,
                }))}
              />
              {servers.length > 1 && (
                <div>
                  <FieldLabel label="When it does not answer, go through" />
                  <div className="flex flex-wrap gap-2">
                    {servers
                      .filter((server) => server.id !== form.server_id)
                      .map((server) => (
                        <Button key={server.id} variant="secondary" active={more.includes(server.id)} aria-pressed={more.includes(server.id)} onClick={() => toggleMore(server.id)}>
                          {server.name}
                        </Button>
                      ))}
                  </div>
                  <p className={fieldHint}>
                    Other servers that reach the cluster in the same way, best its other control servers. For a cluster that this app created they are used without choosing them here.
                  </p>
                </div>
              )}
              <TextField
                label="Kubeconfig file on the server"
                placeholder="/etc/rancher/k3s/k3s.yaml"
                value={form.remote_kubeconfig_path ?? ""}
                onChange={(path) => set("remote_kubeconfig_path", path || null)}
                hint="Read at each connect. Deploy steps use it too, so the SSH user must be able to read it. Leave empty to paste a kubeconfig below instead."
              />
              <TextField
                label="Or paste a kubeconfig (kept in the OS keychain)"
                rows={6}
                mono
                placeholder={id ? "Leave empty to keep the saved one" : "apiVersion: v1\nkind: Config\n…"}
                value={form.kubeconfig ?? ""}
                onChange={(text) => set("kubeconfig", text || null)}
                hint="Deploy steps, data actions and terminals put it in a private file on the server while they run, and need its rights. To only look around, use the panel's own service account, not cluster-admin: the manifest is in the app repository under deploy/panel-rbac.yaml."
              />
              {!keychain && <Notice kind="warning">No OS keychain is available on this machine, so a pasted kubeconfig cannot be saved. Use a file on the server.</Notice>}
            </>
          )}

          <div className="grid gap-4 sm:grid-cols-2">
            {!isProject && (
              <Select
                label="Environment"
                value={form.environment}
                onChange={(environment) => set("environment", environment as SaveCluster["environment"])}
                options={["local", "staging", "production"].map((name) => ({ value: name, label: name }))}
              />
            )}
            <TextField
              label="Namespaces"
              required={isProject}
              placeholder={isProject ? "shop" : "all (or: shop, monitoring)"}
              hint={isProject && "Only what is in them is shown here. No other project may have the same."}
              value={form.namespaces ?? ""}
              onChange={(namespaces) => set("namespaces", namespaces || null)}
            />
          </div>

          <TextField
            label={`Repository path ${overSsh ? "on the server" : "on this machine"}`}
            placeholder={overSsh ? "~/platform" : "~/code/platform"}
            value={form.repo_path ?? ""}
            onChange={(path) => set("repo_path", path || null)}
            hint="Where the stack's git repository is. Deploys, the version list and the profile need it."
          />
          <TextField
            label="Profile file in the repository"
            value={form.profile_path ?? ""}
            onChange={(path) => set("profile_path", path)}
          />

          <div>
            <Button variant="secondary" active={form.read_only} disabled={owner?.read_only} onClick={() => set("read_only", !form.read_only)}>
              {form.read_only || owner?.read_only ? "Read-only: on" : "Read-only: off"}
            </Button>
            <p className={fieldHint}>{owner?.read_only ? `${owner.name} is read-only, and so are its projects.` : `A read-only ${isProject ? "project" : "cluster"} can be looked at; nothing can be changed from here.`}</p>
          </div>

          {!isProject && (
            <div>
              <Button variant="secondary" active={monitored} onClick={() => set("monitored", !monitored)}>
                {monitored ? "Watch: on" : "Watch: off"}
              </Button>
              <p className={fieldHint}>
                Checks the cluster every minute from the start of the app, and notifies you when something breaks. On for production unless you choose otherwise.
              </p>
            </div>
          )}

          {error && <Notice kind="error">{error}</Notice>}

          <div className="flex gap-3">
            <Button type="submit" loading={saving}>
              Save
            </Button>
            {id && (
              <Button variant="danger" className="ml-auto" onClick={() => setConfirmDelete(true)}>
                Remove from the panel
              </Button>
            )}
          </div>
        </Form>
      </Card>
      <ConfirmModal
        open={confirmDelete}
        danger
        title={`Remove this ${isProject ? "project" : "cluster"} from the panel?`}
        message={isProject ? "Only the panel's entry, its backup settings and its run history are removed. What runs in the cluster goes on running, its limits stay, and its deploy keys go on working: end them first on its Overview." : "Only the panel's entry, its projects, its saved kubeconfig and its run history are removed. Nothing in the cluster is touched, and its servers go on running. If the app created it, the key for adding servers is removed here too; the control servers keep it. Copies of its state on this computer can then no longer be opened."}
        confirmText="Remove"
        onConfirm={remove}
        onCancel={() => setConfirmDelete(false)}
      />
    </div>
  );
}
