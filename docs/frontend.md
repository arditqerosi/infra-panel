# Frontend

React + TypeScript SPA served by Tauri's webview.

## Routes

`src/routes/routes.tsx` is the list.

| Path | Description |
|------|-------------|
| `/servers`, `/servers/add`, `/servers/:id`, `/servers/:id/edit` | Servers. The page of one server has its projects, terminal, files, cron jobs, images, security and history |
| `/servers/:id/projects/:projectId/edit` | Edit a project |
| `/clusters`, `/clusters/add`, `/clusters/:id/edit` | Clusters, and connecting one |
| `/clusters/create`, `/clusters/setup/:id` | Create a cluster, and its progress |
| `/clusters/:id/…` | One cluster. Its tabs: overview, `workloads`, `metrics`, `volumes`, `alerts`, `outage`, `security`, `deploy` (not for a cluster that has projects and no repository path), `tunnels`, `config`, `secrets` (only when the profile names their folder), `packages`, `gitops` (only with Argo CD or Flux), `previews`, `data`, `terminal`, `audit`. `clusterTabs()` in `src/pages/cluster/tabs.ts` makes the menu for the sidebar and the command palette |
| `/dns`, `/dns/:domain` | Domains and records |
| `/git`, `/websites`, `/expiry`, `/settings` | Git accounts, watched websites, expiry dates, settings |

## Folders

- `pages/` has one file per route. Parts of a page are in a folder next to it, such as `pages/cluster/outage/`.
- `components/` has what several pages use.
- `services/` has one class per topic for the backend calls. A component gets it with `useService()`. Only `di/backend.ts` calls Tauri, so a test can put something else in its place.
- The lists of servers and clusters exist once, as a `CachedList` in `ServerService` and `ClusterService`. Read them with `useCachedList(serverService.servers)`. A service method that changes one wraps its call in `reloadAfter`, and then every screen has the new list. `MainLayout` also reloads both on navigation, for what the backend changed on its own.
- `types/` mirrors the Rust models, by topic.

## One source for each piece

| Piece | Component |
|-------|-----------|
| Form, label, input, choice | `Form`, `FieldLabel`, `TextField`, `Select` |
| Button | `Button`, with its variants and sizes |
| Message, loading, dialog | `Notice`, `Loading`, `ConfirmModal` |
| Result of an action, shown over every page | `Notifications`: push with `success`, `warning` or `error` of `NotificationService` |
| Commands to copy | `CommandBlock` |
| How far a wizard is | `Steps` |
| Log of work that a server does by itself | `RunCard`, with `useServerRun` |
| Views of a page that a link can lead to | `Tabs` with `useUrlView` |
| Fields of a server or project | `ServerFields`, `ProjectFields`, for adding and editing |

ESLint refuses a raw `<form>`, `<label>`, `<button>` and `<input>`.

## Conventions

- Path alias `@/` maps to `src/`
- Components exported via barrel `index.ts`
- Pages exported via barrel `index.ts`
- Every screen works in light and dark
