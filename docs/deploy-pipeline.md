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

### 5. Build

```bash
docker compose -f {compose_file} build
```

The old containers run until this has ended. When something fails up to here, they were not touched, and the code, the variables and the image names go back to what they were.

### 6. Replace the containers

```bash
docker compose -f {compose_file} up -d --force-recreate
```

All containers are made anew, also those whose image did not change: code that is mounted from the folder is only read again by a new process. The site is away for as long as the containers take to stop and start.

### 7. Wait until they are up

The app looks every 3 seconds (`deployment/rollout.rs`), for at most 5 minutes. A deploy is good after four calm looks in a row. It is bad when a container stopped with an error, restarted 3 times or is `unhealthy` by its own `HEALTHCHECK`. A service that was already in trouble before the deploy does not count.

A bad deploy is taken back: the last lines of the new containers go into the log, then the old commit, variables and images are put back and started. Data is not taken back. If the new version already changed the database, restore a backup.

### 8. Post-deploy command (optional)

```bash
{post_deploy}
```

Runs a custom command once the new version is up. When it fails the deploy is marked as failed, but the new version stays. Common uses:
- Clean up old images (`docker system prune -f`)
- Send notifications
- Restart reverse proxy

Skipped if not configured.

## Deployment Record

Each deploy creates a record in the database with:
- **Status**: `running` → `success` or `failed`
- **Log**: Full output from the SSH command
- **Timestamps**: `started_at` and `finished_at`

## Error Handling

If any step in the pipeline fails (non-zero exit code), the deploy is marked as **failed** and the command output is stored in the deployment log.

Auto-deploy does not try a commit again that failed once. Deploy it by hand, or push a new one.

## Preview and planned deploys

**Preview** only fetches: it shows the commits and files the next deploy brings, commits on the server that the branch does not have, and files that were edited on the server and would be overwritten.

A planned deploy runs once at the chosen time, while the app runs. Up to 15 minutes late still counts; later than that, a notification says that it did not run.
