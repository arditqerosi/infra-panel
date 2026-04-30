# Deploy Pipeline

When the **Deploy** button is clicked, the app executes the following steps on the remote server via SSH.

## Steps

### 1. Change to deploy directory

```bash
cd {deploy_path}
```

Navigates to the project's configured deploy path on the server.

### 2. Pre-deploy command (optional)

```bash
{pre_deploy}
```

Runs a custom command before deployment. Common uses:
- Build assets (`npm run build`)
- Run database migrations
- Create backups
- Stop dependent services

Skipped if not configured.

### 3. Pull latest code (optional)

```bash
git fetch origin && git reset --hard origin/{branch}
```

Fetches and force-resets to the latest commit on the configured branch. Only runs if the project has a linked repository URL.

### 4. Pull Docker images

```bash
docker compose -f {compose_file} pull
```

Pulls the latest versions of all images defined in the compose file.

### 5. Stop running containers

```bash
docker compose -f {compose_file} down
```

Stops and removes all containers defined in the compose file.

### 6. Start containers

```bash
docker compose -f {compose_file} up -d --build
```

Builds any custom images and starts all containers in detached mode.

### 7. Post-deploy command (optional)

```bash
{post_deploy}
```

Runs a custom command after deployment. Common uses:
- Clean up old images (`docker system prune -f`)
- Run health checks
- Send notifications
- Restart reverse proxy

Skipped if not configured.

## Deployment Record

Each deploy creates a record in the database with:
- **Status**: `running` → `success` or `failed`
- **Log**: Full output from the SSH command
- **Timestamps**: `started_at` and `finished_at`

## Error Handling

If any step in the pipeline fails (non-zero exit code), the entire deploy is marked as **failed** and the command output is stored in the deployment log.
