# Packages (Helm)

A package is a ready program for a cluster, such as cert-manager or a database. Helm installs it from a *chart*. The page **Packages** of a cluster or project shows what is installed, installs more, updates, goes back and removes.

## What it needs

- The program `helm`, version 4, where the commands of the cluster run: on the server for a cluster behind SSH, otherwise on this computer. When it is missing on a server, **Install Helm** puts it there: a fixed version with a checked checksum, as `/usr/local/bin/helm`. That needs root or sudo without a password. The app never replaces a Helm that is there, and on this computer it only says how to install it. Looking at packages works without it.
- Rights. Reading needs the optional role `infra-panel-helm-reader` (`deploy/panel-rbac.yaml`). Changing most packages needs an administrator's kubeconfig, because they bring cluster-wide objects. There is deliberately no smaller role for it: one that may do what any chart wants is an administrator.
- A project shows and changes packages in its own namespaces only. A chart that reaches outside them, or brings something for the whole cluster, is refused there: install it from the page of the cluster.

## Where things are kept

| What | Where |
|------|-------|
| Installed packages, versions, settings, notes | Helm's own Secrets in the cluster |
| Where a package came from | ConfigMap `infra-panel-helm` in its namespace |
| Your list of sources, and what they offered last | The app's database. Losing it does no harm |
| Password of a source | Keychain of this computer |

So everyone who connects sees the same packages, also those that somebody installed in a terminal.

## How a change runs

1. The app downloads the chart itself and compares its checksum with the one of its source. The password of a source never goes to the server.
2. The preview asks Helm what it would send, and the cluster what each object would become. It changes nothing.
3. The change installs exactly the file of the preview. It is refused when somebody changed the package in the meantime.
4. Helm runs in its own session. A lost connection does not stop it, and the app finds the result again. Deploys from this app wait, and those of others when they use the deploy lock.
5. When a program does not get ready within 10 minutes, Helm goes back by itself.

The kubeconfig, the settings and the chart go through standard input into a private temporary folder. The settings are deleted before Helm starts, the rest when it ends.

## What to know

- **Passwords in settings.** Helm saves settings readable in the cluster. The app hides what looks like a password, and offers a separate Secret when the chart can read one. It goes by name and form, so an unusual one can be missed.
- **yes, no, on, off** without quotes are refused in the settings: Helm reads them as true and false, others as text. Write `true` or `false`, or use quotes.
- **Going back** restores objects and settings, not data. A database that the newer version changed stays changed.
- **Object types** (CRDs) that a chart keeps in its folder `crds/` are installed once and never updated by Helm. The preview names those that are out of date.
- **"Set by …"** in a preview: somebody changed that field outside the package, for example with **Scale**. Put the value into the settings, or let the package overwrite it.
- **Removing** can delete volumes. The page lists which go and which stay. Some packages bring objects that only their own program can clean up. Helm deletes both at once, and the removal then hangs. The app deletes such objects first.
- **Newer version** is asked once a day. A source that does not answer is shown as "not known", never as "newest".
- **Argo CD and Flux** put back what they install. The list and the page of a package say when one of them does ([gitops.md](gitops.md)).
- Traefik of k3s is a package too, but k3s changes it. Change it through k3s, not here.

## On another cluster

**Save to a file** writes all packages with version, source and settings: locked with a passphrase, or readable without passwords. **Install from a file** installs them in the order in which they were installed first, stops at the first error, and never touches a package that is there already. Volumes and databases come from their own backups ([clusters.md](clusters.md)).
