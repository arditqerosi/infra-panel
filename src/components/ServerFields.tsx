import { Button } from "@/components/Button";
import { FieldLabel } from "@/components/FieldLabel";
import { JumpServerSelect } from "@/components/JumpServerSelect";
import { TextField } from "@/components/TextField";
import type { AuthType } from "@/types";

export const EMPTY_SERVER = {
  name: "",
  host: "",
  port: 22,
  username: "root",
  auth_type: "key" as AuthType,
  ssh_private_key: "",
  key_passphrase: "",
  password: "",
  jump_server_id: "",
};

export type ServerForm = typeof EMPTY_SERVER;

interface Props {
  form: ServerForm;
  onChange: (form: ServerForm) => void;
  /** The server that is edited. Its secrets are never shown, and stay as they are when left empty. */
  serverId?: string;
}

/** The fields of a server, to add one or to change it. */
export function ServerFields({ form, onChange, serverId }: Props) {
  const editing = !!serverId;
  const keep = editing ? "leave empty to keep current" : undefined;
  const set = (change: Partial<ServerForm>) => onChange({ ...form, ...change });

  return (
    <>
      <TextField label="Server Name" value={form.name} onChange={(name) => set({ name })} placeholder="My Contabo Server" required />

      <div className="grid gap-4 sm:grid-cols-4">
        <TextField
          className="sm:col-span-3"
          label="Host / IP Address"
          mono
          value={form.host}
          onChange={(host) => set({ host })}
          placeholder="123.456.789.0"
          required
        />
        <TextField label="Port" type="number" value={form.port} onChange={(port) => set({ port: Number(port) })} />
      </div>

      <JumpServerSelect serverId={serverId} value={form.jump_server_id} onChange={(jump_server_id) => set({ jump_server_id })} />

      <TextField label="Username" mono value={form.username} onChange={(username) => set({ username })} placeholder="root" required />

      <div>
        <FieldLabel label="Authentication Method" />
        <div className="flex gap-2">
          <Button variant="ghost" active={form.auth_type === "key"} onClick={() => set({ auth_type: "key" })} className="flex-1">
            SSH Key
          </Button>
          <Button variant="ghost" active={form.auth_type === "password"} onClick={() => set({ auth_type: "password" })} className="flex-1">
            Password
          </Button>
        </div>
      </div>

      {form.auth_type === "key" && (
        <TextField
          label={editing ? "New SSH Private Key" : "SSH Private Key"}
          note={keep}
          mono
          rows={8}
          value={form.ssh_private_key}
          onChange={(ssh_private_key) => set({ ssh_private_key })}
          placeholder={"-----BEGIN OPENSSH PRIVATE KEY-----\n...\n-----END OPENSSH PRIVATE KEY-----"}
          hint={editing ? undefined : "Usually found at ~/.ssh/id_rsa or ~/.ssh/id_ed25519"}
          required={!editing}
        />
      )}
      {form.auth_type === "key" && (!editing || form.ssh_private_key) && (
        <TextField
          label="Key Passphrase"
          note="if encrypted"
          type="password"
          value={form.key_passphrase}
          onChange={(key_passphrase) => set({ key_passphrase })}
          placeholder="Leave empty if key has no passphrase"
        />
      )}
      {form.auth_type === "password" && (
        <TextField
          label={editing ? "New Password" : "Password"}
          note={keep}
          type="password"
          value={form.password}
          onChange={(password) => set({ password })}
          placeholder={editing ? "Enter new password" : "Enter server password"}
          required={!editing}
        />
      )}
    </>
  );
}
