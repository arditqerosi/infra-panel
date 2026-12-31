# Argo CD and Flux

Argo CD and Flux run in a cluster and keep it as a git repository says. The app has its own deploys and does not need them. When a cluster uses one of them, or both, the app works next to it: it says what they manage, warns before a change that they undo, shows their state, and can sync, pause and resume.

It uses only the Kubernetes API, so neither `argocd` nor `flux` has to be installed. It never writes to git.

## Before a change

A workload that comes from git has the name of the tool next to its own (**Workloads**), and so does a ConfigMap (**Config**). Before you scale, restart, go back, edit, or pause a schedule or an autoscaler, the app reads how the tool is set up and says what becomes of the change:

| The tool | What happens to the change |
|----------|----------------------------|
| Argo CD with self-heal | Undone, usually within seconds. After many repeats Argo CD waits longer, up to minutes |
| Argo CD without self-heal, paused, or synced by hand | Stays until the next sync |
| Flux Kustomization | Undone within its interval |
| Flux HelmRelease | Stays until its next update. With `driftDetection.mode: enabled`, undone within its interval |
| Flux, paused | Stays until it is resumed |

- A **restart** stays with both.
- A field that **git does not set** stays, such as the number of copies when an autoscaler sets it.
- **Rules to leave a field alone** count too: `ignoreDifferences` of Argo CD, `ignore` of Flux, and their annotations. A rule with a pattern that the app does not follow, or about only a part of what you change, gives "may undo", not a guess.
- Rules for the whole of Argo CD, in its ConfigMap `argocd-cm`, are not read. With one of those the app can say "undone" for a change that stays.
- When the Application, Kustomization or HelmRelease cannot be read, or is in another cluster, the app says that the answer is not known.

**Packages** says it too: a package that a HelmRelease or an Application installs gets back its version from git, and comes back after a removal. **Deploy** warns when a tool already deploys workloads that are shown there. Two ways to deploy the same workload undo each other.

## The page GitOps

It appears only in a cluster that has the object types of Argo CD or Flux. It lists Applications, Kustomizations and HelmReleases, those with a problem first: state, last error, source, and the version that is deployed.

- **Sync now** deletes what git no longer has only when the object itself is set to do so (`prune`). For Flux it also asks the source to look for new commits.
- **Pause** stops new commits and corrections; what runs goes on. For Argo CD this needs version 3.1 or newer (`automated.enabled: false`). An Application that an ApplicationSet writes has to be changed there.
- When git also holds the Application or Kustomization itself, a pause can be undone like any other change. The app says so first.
- **To go back**, undo the commit in git. There is no button for it, because the tool would bring the newer version back.

A project shows what writes into its namespaces. When that also writes outside of them, it can only be changed where the whole cluster is shown. A sync from a project does not ask a Flux source in another namespace, because others can use it too.

## Rights

Seeing all this is part of the role `infra-panel-read`: apply `deploy/panel-rbac.yaml` again after an update of the app. Sync, pause and resume need the optional role `infra-panel-gitops`. Read its comment first: whoever may change these objects can make the tool install anything.

## Install one of them

Both are ready choices under **Packages → Install a package**. Afterwards they still need to be told what to deploy, with an Application, or with a source and a Kustomization.

- **Argo CD** (chart `argo-cd`, from the makers of Argo CD): the choice leaves out sign-in through others and messages.
- **Flux** (chart `flux2`, from the community around Flux): the choice leaves out the two controllers that write new image versions into git. It keeps the object types when the package is removed. Without that, the removal could take along everything that Flux deployed.
