import type { HelmSource } from "@/types";

export interface PackageChoice {
  title: string;
  about: string;
  needs: string;
  /** What it does not solve. */
  limits: string;
  source: HelmSource;
  namespace: string;
  settings: string;
}

/** Usual parts of a cluster with settings that fit a small one. All are free. */
export const PACKAGE_CHOICES: PackageChoice[] = [
  {
    title: "Certificates by themselves",
    about: "cert-manager gets certificates for your addresses and renews them before they run out.",
    needs: "Your addresses must point to the cluster, and port 80 must be open from outside.",
    limits: "After the install it still needs an issuer: an object that says who signs, such as Let's Encrypt.",
    source: { source: "https://charts.jetstack.io", chart: "cert-manager" },
    namespace: "cert-manager",
    settings: "crds:\n  enabled: true\n",
  },
  {
    title: "Databases that survive a server",
    about: "CloudNativePG runs PostgreSQL with copies on several servers, and changes over when one dies.",
    needs: "3 servers, and Kubernetes 1.29 or newer. About 100 MB of memory, without the databases.",
    limits: "It does not replace backups: something deleted by mistake is deleted in every copy.",
    source: { source: "https://cloudnative-pg.github.io/charts", chart: "cloudnative-pg" },
    namespace: "cnpg-system",
    settings: "",
  },
  {
    title: "Volumes on several servers",
    about: "Longhorn keeps each volume on three servers, so a program can start again on another one with its files.",
    needs: "3 servers with open-iscsi installed, Kubernetes 1.34 or newer, about 1 GB of memory on each, and three times the disk space.",
    limits: "Slower than the disk of one server, and no backup. New volumes use it only when they name the class longhorn.",
    source: { source: "https://charts.longhorn.io", chart: "longhorn" },
    namespace: "longhorn-system",
    settings: "persistence:\n  defaultClass: false\n",
  },
  {
    title: "One address for all servers",
    about: "MetalLB gives the cluster an address that moves to another server when one dies.",
    needs: "Own servers in one network, a free address there, and k3s installed without its own load balancer (servicelb).",
    limits:
      "Most rented servers cannot use it: the provider must allow an address to move. After the install it needs the list of addresses.",
    source: { source: "https://metallb.github.io/metallb", chart: "metallb" },
    namespace: "metallb-system",
    settings: "",
  },
  {
    title: "Long-term measurements",
    about: "Prometheus and Grafana collect measurements of everything in the cluster and show them as charts.",
    needs: "About 2 GB of memory and 20 GB of disk. This app shows the basic measurements without it.",
    limits: "Alerts go nowhere until you say where. These settings leave out parts that k3s does not have.",
    source: { source: "https://prometheus-community.github.io/helm-charts", chart: "kube-prometheus-stack" },
    namespace: "monitoring",
    settings: `kubeControllerManager:
  enabled: false
kubeScheduler:
  enabled: false
kubeProxy:
  enabled: false
kubeEtcd:
  enabled: false
prometheus:
  prometheusSpec:
    retention: 10d
    storageSpec:
      volumeClaimTemplate:
        spec:
          accessModes: [ReadWriteOnce]
          resources:
            requests:
              storage: 20Gi
`,
  },
  {
    title: "Deploys from git, with a web page",
    about: "Argo CD keeps the cluster as a git repository says, and has a web page of its own to follow it.",
    needs: "About 200 MB of memory at first, more with many programs, and a git repository with the files of your programs.",
    limits:
      "This app deploys without it. These settings leave out sign-in through others and messages. After the install it needs an Application: an object that says what to deploy.",
    source: { source: "https://argoproj.github.io/argo-helm", chart: "argo-cd" },
    namespace: "argocd",
    settings: "dex:\n  enabled: false\nnotifications:\n  enabled: false\n",
  },
  {
    title: "Deploys from git, without a web page",
    about: "Flux keeps the cluster as a git repository says. This app shows its state on the page GitOps.",
    needs: "About 200 MB of memory at first, more with many programs, and a git repository with the files of your programs.",
    limits:
      "This app deploys without it. The chart comes from the community around Flux, not from its makers. After the install it needs a source and a Kustomization: objects that say what to deploy.",
    source: { source: "https://fluxcd-community.github.io/helm-charts", chart: "flux2" },
    namespace: "flux-system",
    // Without the note, removing the package deletes the object types, and with them what Flux deployed.
    settings: `crds:
  annotations:
    helm.sh/resource-policy: keep
imageAutomationController:
  create: false
imageReflectionController:
  create: false
`,
  },
];
