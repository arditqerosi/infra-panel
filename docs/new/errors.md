# Errors of your app

Part of [From an empty project to a cluster this app manages](../new-project.md).

**What you get:** every error your code throws, with the line and how often it happened, in a list on the **Alerts** page.

**Do you need it?** It is worth it as soon as real people use your app: they rarely tell you about errors. Until then the logs are enough.

**It costs** no money when you run it yourself, about 300 MB of memory (at most 1.2 GB), and 5 GB of disk. This page uses [GlitchTip](https://glitchtip.com), which is free. It understands the same libraries as Sentry.

## 1. Passwords

They are made at random and go straight into the cluster:

```bash
kubectl create namespace monitoring --dry-run=client -o yaml | kubectl apply -f -
(
  password=$(openssl rand -hex 24)
  kubectl -n monitoring create secret generic glitchtip --from-env-file=/dev/stdin <<EOF
SECRET_KEY=$(openssl rand -hex 32)
POSTGRES_PASSWORD=$password
DATABASE_URL=postgres://glitchtip:$password@glitchtip-postgres.monitoring:5432/glitchtip
EMAIL_URL=consolemail://
DEFAULT_FROM_EMAIL=glitchtip@example.com
EOF
)
```

Run it once. A second time it says `already exists` and changes nothing.

## 2. Install

In the folder of this app's repository, with [files/glitchtip.yaml](files/glitchtip.yaml):

```bash
kubectl apply -f docs/new/files/glitchtip.yaml
kubectl -n monitoring rollout status statefulset/glitchtip-postgres --timeout=300s
kubectl -n monitoring rollout status deployment/glitchtip --timeout=600s
```

The first start takes a minute or two. Now make your login. It asks for a mail address and a password:

```bash
kubectl -n monitoring exec -it deploy/glitchtip -- ./manage.py createsuperuser
```

## 3. Open it and make a project

Add to your project's `infra/panel.yaml`:

```yaml
namespaces: [shop, monitoring]

tunnels:
  - { name: GlitchTip, service: 'monitoring/glitchtip:8000', local_port: 8010, open: 'http://localhost:{port}/' }

monitoring:
  errors: { service: 'monitoring/glitchtip:8000', organization: shop }
```

If the file already has `tunnels` or `monitoring`, add the lines there. Keep the port 8010: GlitchTip only accepts sign-ins at that address.

Open **Tunnels → GlitchTip** in the app and sign in. Then:

1. Create an organization named `shop`. Its short name in the address bar must be the same as `organization` above.
2. Create a team, then a project, and choose the language of your app.
3. It shows a **DSN**, for example `http://4f0c…@localhost:8010/1`. This is where your app sends its errors.

## 4. Connect your app

`localhost` in the DSN is your computer. In the cluster the address is another one, so replace `localhost:8010` with `glitchtip.monitoring:8000`, and put it in `infra/k8s/secrets.env`:

```bash
SENTRY_DSN=http://4f0c…@glitchtip.monitoring:8000/1
```

Update the Secret and restart the app:

```bash
kubectl -n shop create secret generic shop-secrets --from-env-file=infra/k8s/secrets.env --dry-run=client -o yaml | kubectl apply -f -
kubectl -n shop rollout restart deployment/web
```

In the code, use the Sentry library of your language. For Node.js, at the very start of the program:

```js
import * as Sentry from '@sentry/node';

Sentry.init({ dsn: process.env.SENTRY_DSN, sendDefaultPii: false });
```

An error report can contain data of your users. `sendDefaultPii: false` leaves out things like IP addresses and cookies.

This is for the code on your server. A visitor's browser cannot reach GlitchTip, because it is not open to the internet.

## 5. Show the errors in this app

1. In GlitchTip: **Profile → Auth Tokens**, create one with only the scope `event:read`.
2. In this app: **Alerts**, paste the token, **Save**. It is kept in the keychain of your computer.

## Check that it works

Throw an error on purpose, for example `Sentry.captureException(new Error('test'))`. It appears under **Alerts** within a minute.

## When it does not work

| You see | Mostly because |
| --- | --- |
| "The profile names no error tracker" | `monitoring.errors` is missing, or not committed yet |
| `answered 401` or `403` | The token is wrong, or has no `event:read` |
| `answered 404` | `organization` is not the short name in GlitchTip's address |
| No errors arrive | The DSN still says `localhost`, or the app was not restarted |
| Sign-in fails with a CSRF error | It is not open at `http://localhost:8010` |

Errors older than 90 days are deleted. Change `GLITCHTIP_RETENTION_DAYS` in the file for another time.
