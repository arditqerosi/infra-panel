# API Commands

The Tauri commands for servers, projects, deployments and clusters of several servers. The full list is `generate_handler!` in `src-tauri/src/lib.rs`. Every command returns `Result<T, String>`.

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
| `get_limits`, `set_limits` | `owner: Owner, id: String` (`limits: Limits`) | `Limits`, `()` | From how much use of a server or cluster to notify |

## Cluster Server Commands

For clusters of several servers, see [clusters.md](clusters.md). `node` is the name in Kubernetes. `typed` is the name the person typed to confirm.

| Command | Parameters | Returns | Description |
|---------|-----------|---------|-------------|
| `check_cluster_servers` | `chosen: Vec<ChosenServer>` | `ClusterCheck` | Can these servers become a cluster? Only reads |
| `preview_cluster` | `servers: Vec<PlannedServer>, network: Option<Kind>` | `ClusterPreview` | What each server will get |
| `create_cluster` | `data: NewCluster` | `String` | Start the installation; returns its id |
| `cluster_setup`, `unfinished_clusters` | `id: String`, — | `Option<ClusterSetup>`, `Vec<ClusterSetup>` | Progress, step by step |
| `stop_cluster_setup`, `continue_cluster_setup` | `id: String` | `()` | Stop after the current step; go on |
| `take_back_cluster_setup` | `id: String, typed: String` | `()` | Remove what this installation made |
| `check_added_servers`, `add_cluster_servers` | `cluster_id: String, chosen: Vec<ChosenServer>` | `ClusterCheck`, `String` | Check more servers, add them |
| `plan_server_removal` | `cluster_id: String, node: String` | `RemovalPlan` | What moves and which data is lost |
| `remove_cluster_server` | `cluster_id, node, typed: String, start_empty: bool` | `String` | Empty the server and take it out |
| `plan_gone_server` | `cluster_id: String, node: String` | `GonePlan` | What a dead server left behind, or why it cannot be given up |
| `free_gone_server` | `cluster_id, node, typed: String, start_empty: bool` | `Vec<String>` | Let its apps start elsewhere; returns the claims that got an empty volume |
| `take_back_gone_server` | `cluster_id: String, node: String` | `()` | It came back: use it again |
| `remove_gone_server` | `cluster_id, node, typed: String` | `String` | Take it out of the cluster |
| `cluster_way_in` | `cluster_id: String` | `Option<WayIn>` | The server the app goes through now |
| `check_deploy_server`, `change_deploy_server` | `cluster_id: String, server_id: String` | `Vec<Finding>`, `()` | Can deploys run on this server? Use it |
| `cluster_outage` | `cluster_id: String` | `Report` | What stops when a server dies |
| `put_outage_aside` | `cluster_id: String, key: String, reason: Option<String>` | `()` | Put a point aside; without a reason it comes back |
| `keep_alive_guide` | `cluster_id: String, key: String` | `KeepAlive` | How the data of a workload survives a dead server |
| `list_state_copies`, `copy_state_now` | `cluster_id: String` | `StateCopies`, `()` | Copies of the cluster's state |
| `set_state_settings` | `cluster_id: String, settings: Settings` | `()` | When to copy, and where to |
| `delete_state_copy` | `cluster_id: String, file: String` | `()` | Delete a copy |
| `plan_state_restore`, `put_state_copy` | `cluster_id: String, file: String` | `RestorePlan`, `()` | The commands for a restore; bring the copy to the server. Neither restores |
| `prepare_state_server`, `use_state_server` | `cluster_id: String, file: String, server_id: String` | `Prepared`, `()` | Restore onto a new server when all control servers are lost |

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

Components do not do this themselves: they take a service from `src/services/` with `useService()`.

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
