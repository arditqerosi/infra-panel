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
| `trigger_deploy` | `project_id: String` | `Deployment` | Start the deploy pipeline; its log arrives as `deploy-log` events |
| `preview_deploy` | `project_id: String` | `Preview` | Commits and files the next deploy brings |
| `list_planned_deploys` | — | `Vec<PlannedDeploy>` | Deploys that wait for their time |
| `plan_deploy` | `project_id: String, at: Option<String>` | `()` | Deploy once at that time; without a time the plan is dropped |

## Server Care Commands

| Command | Parameters | Returns | Description |
|---------|-----------|---------|-------------|
| `security_check` | `server_id: String` | `Vec<Finding>` | Updates, SSH settings, open ports, firewall. Only reads |
| `list_sign_ins` | `server_id: String` | `SignIns` | SSH sign-ins and failed tries of the last 7 days |
| `list_sign_in_keys` | `server_id: String` | `Vec<SignInKey>` | Keys in `authorized_keys` of the app's user |
| `add_sign_in_key` | `server_id: String, key: String` | `()` | Add a public key |
| `delete_sign_in_key` | `server_id: String, fingerprint: String` | `()` | Remove a key, never the one the app uses |
| `scan_images` | `server_id: String, session_id: String` | `Vec<ImageScan>` | Known vulnerabilities in the images of running containers |
| `image_space` | `server_id: String` | `ImageSpace` | What Docker keeps, and what is not in use |
| `clean_images` | `server_id: String, what: CleanUp` | `String` | Remove unused images or the build cache; never volumes |
| `search_logs` | `server_id: String, text: String, minutes: i64` | `LogHits` | Search the logs of all containers |
| `run_command` | `server_id: String, command: String, session_id: String` | `()` | Output arrives as `command-output-{session_id}` |
| `container_history` | `server_id: String, minutes: i64` | `ContainerHistory` | CPU and memory of each container |
| `disk_forecast` | `server_id: String` | `Option<f64>` | Days until the disk is full |
| `server_limits`, `set_server_limits` | `server_id: String` (`limits: Limits`) | `Limits` | From how much use to notify |

## App Commands

| Command | Parameters | Returns | Description |
|---------|-----------|---------|-------------|
| `list_sites` | `refresh: bool` | `Vec<SiteState>` | Watched websites: up, code, speed, uptime |
| `lock_state`, `unlock_app` | — | `LockState`, `()` | The only commands that work while the app is locked |
| `lock_app`, `lock_activity` | — | `()` | Lock now; somebody is here |
| `set_app_lock` | `minutes: Option<i64>` | `()` | Turn the lock on or off, after Touch ID or the password |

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
