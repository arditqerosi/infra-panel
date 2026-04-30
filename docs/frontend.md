# Frontend

React + TypeScript SPA served by Tauri's webview.

## Routes

| Path | Page | Description |
|------|------|-------------|
| `/` | → `/servers` | Redirect to servers |
| `/servers` | ServersPage | List all servers |
| `/servers/add` | AddServerPage | Add new server form |
| `/servers/:id` | ServerDetailPage | Server detail, projects, terminal |
| `/servers/:id/edit` | EditServerPage | Edit server form |
| `/servers/:id/projects/:projectId/edit` | EditProjectPage | Edit project form |

## Pages

### ServersPage
Lists all servers as cards. Each card shows name, host, port. Click navigates to detail. "Add Server" button at top.

### AddServerPage
Form with: name, host, port, username, auth type toggle (SSH Key / Password), key textarea with optional passphrase, or password field.

### ServerDetailPage
- Server info header with edit/delete/test connection buttons
- Interactive terminal (xterm.js PTY)
- Projects section: list, add form, discover modal
- Each project card has Deploy, Edit, Delete buttons

### EditServerPage
Pre-filled form. Credentials fields show "leave empty to keep current" placeholder.

### EditProjectPage
Pre-filled form with: name, deploy path, repo URL (optional), branch (shown when repo linked), compose file, pre/post deploy commands.

## Components

### UI Primitives
- **Button** — Variants: primary, secondary, ghost, danger. Props: size, loading, active, icon.
- **Card** — Glass-morphism card with optional className.
- **Spinner** — Loading spinner with size prop (sm, md, lg).
- **StatusDot** — Color dot for status indication.
- **ConfirmModal** — Modal dialog with confirm/cancel. Supports danger variant.
- **ServerIcon** — Gradient avatar for server cards.

### Domain Components
- **ServerList** — Renders server cards with click navigation.
- **AddServerForm** — Server creation form with auth type switching.
- **AddProjectForm** — Project creation form. Accepts `initialData` for pre-filling from discovery.
- **ProjectList** — Project cards with Deploy, Edit, Delete actions.
- **DiscoverProjectsModal** — Scans server for compose projects. Shows found projects with Import button.
- **Terminal** — Read-only command output display.
- **InteractiveTerminal** — Full xterm.js terminal. Connects via PTY commands. Supports resize, Ctrl+C, Ctrl+L.

## Types

All TypeScript types in `src/types.ts` mirror Rust models:

```typescript
type AuthType = "key" | "password"
interface Server { id, name, host, port, username, auth_type, created_at }
interface CreateServer { name, host, port?, username, auth_type, ssh_private_key?, key_passphrase?, password? }
interface Project { id, server_id, name, repo_url?, branch, deploy_path, compose_file, pre_deploy?, post_deploy?, auto_deploy, discovered, created_at }
interface CreateProject { server_id, name, repo_url?, branch?, deploy_path, compose_file?, pre_deploy?, post_deploy? }
interface UpdateProject { id, name, repo_url?, branch?, deploy_path, compose_file?, pre_deploy?, post_deploy? }
interface DiscoveredProject { name, deploy_path, compose_file, services[] }
interface Deployment { id, project_id, status, commit_hash?, log?, started_at, finished_at? }
```

## Conventions

- Path alias `@/` maps to `src/`
- Components exported via barrel `index.ts`
- Pages exported via barrel `index.ts`
- Glass-morphism styling with `glass-input` CSS class
- Dark mode support throughout
