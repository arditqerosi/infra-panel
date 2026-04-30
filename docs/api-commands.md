# API Commands

All Tauri commands called from frontend via `invoke()`. Every command returns `Result<T, String>`.

## Server Commands

| Command | Parameters | Returns | Description |
|---------|-----------|---------|-------------|
| `list_servers` | — | `Vec<Server>` | List all servers ordered by name |
| `get_server` | `id: String` | `Option<Server>` | Get single server by ID |
| `create_server` | `data: CreateServer` | `Server` | Create new server with SSH credentials |
| `update_server` | `data: UpdateServer` | `Server` | Update server config and/or credentials |
| `delete_server` | `id: String` | `()` | Delete server |
| `test_server_connection` | `id: String` | `String` | Test SSH connection, returns uname output |
| `connect_server` | `server_id: String` | `String` | Open persistent shell session |
| `disconnect_server` | `server_id: String` | `String` | Close persistent shell session |
| `execute_command` | `server_id: String, command: String` | `String` | Run command on server (uses session if connected, otherwise one-shot) |

## Project Commands

| Command | Parameters | Returns | Description |
|---------|-----------|---------|-------------|
| `list_projects` | — | `Vec<Project>` | List all projects |
| `get_project` | `id: String` | `Option<Project>` | Get single project by ID |
| `create_project` | `data: CreateProject, discovered: Option<bool>` | `Project` | Create new project |
| `update_project` | `data: UpdateProject` | `Project` | Update project config |
| `delete_project` | `id: String` | `()` | Delete project |
| `list_server_projects` | `server_id: String` | `Vec<Project>` | List projects for a specific server |
| `discover_projects` | `server_id: String` | `Vec<DiscoveredProject>` | Scan server for existing Docker Compose projects |

## Deployment Commands

| Command | Parameters | Returns | Description |
|---------|-----------|---------|-------------|
| `list_deployments` | `project_id: String` | `Vec<Deployment>` | List last 50 deployments for a project |
| `trigger_deploy` | `project_id: String` | `Deployment` | Execute deploy pipeline and return result |

## PTY Commands

| Command | Parameters | Returns | Description |
|---------|-----------|---------|-------------|
| `start_pty` | `server_id: String, cols: u32, rows: u32` | `()` | Open interactive terminal session |
| `write_pty` | `server_id: String, data: Vec<u8>` | `()` | Send keystrokes to terminal |
| `resize_pty` | `server_id: String, cols: u32, rows: u32` | `()` | Resize terminal dimensions |
| `close_pty` | `server_id: String` | `()` | Close terminal session |

PTY output is streamed via Tauri events on channel `pty-output-{server_id}`.

## Frontend Usage

```typescript
// Invoke a command
const servers = await invoke<Server[]>("list_servers");

// Invoke with parameters
const server = await invoke<Server>("create_server", {
  data: { name: "Production", host: "10.0.0.1", ... }
});

// Listen for PTY output
const unlisten = await listen<number[]>(`pty-output-${serverId}`, (event) => {
  terminal.write(new Uint8Array(event.payload));
});
```
