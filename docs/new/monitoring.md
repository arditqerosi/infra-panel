# Charts and alerts

Part of [From an empty project to a cluster this app manages](../new-project.md).

**What you get:** charts of the last 14 days on the **Metrics** page, your own charts, and an alert on the **Alerts** page when something breaks.

**Do you need it?** Not at the start. Without it the app already shows CPU and memory of now and of the last 7 days, and tells you when a workload fails. Add it when you want more history, or numbers of your own such as "orders per minute".

**It costs** no money, about 150 MB of memory on a small cluster (at most 740 MB), and 5 GB of disk.

| Program | Does |
| --- | --- |
| Prometheus | Measures every 30 seconds and keeps the numbers |
| kube-state-metrics | Tells Prometheus what Kubernetes knows: restarts, limits, what is not ready |
| Alertmanager | Collects the alerts, and can send mails |

## 1. Install

Everything is in one file, [files/monitoring.yaml](files/monitoring.yaml). In the folder of this app's repository:

```bash
kubectl apply -f docs/new/files/monitoring.yaml
kubectl -n monitoring rollout status deployment/prometheus --timeout=300s
kubectl -n monitoring rollout status deployment/kube-state-metrics --timeout=300s
kubectl -n monitoring rollout status deployment/alertmanager --timeout=300s
```

Copy the file into your own project too, so that your changes are kept in git.

## 2. Tell the app

In your project's `infra/panel.yaml`:

```yaml
namespaces: [shop, monitoring]

monitoring:
  prometheus: monitoring/prometheus:9090
  alertmanager: monitoring/alertmanager:9093
  panels:
    - title: CPU by container (cores)
      query: sum by (container) (rate(container_cpu_usage_seconds_total{namespace="shop", container!=""}[2m]))
      legend: container
    - title: Memory by container
      query: sum by (container) (container_memory_working_set_bytes{namespace="shop", container!=""})
      unit: bytes
      legend: container
    - title: Restarts in 15 minutes
      query: sum by (pod) (increase(kube_pod_container_status_restarts_total{namespace="shop"}[15m]))
      legend: pod
    - title: Volumes used
      query: kubelet_volume_stats_used_bytes / kubelet_volume_stats_capacity_bytes * 100
      unit: percent
      legend: persistentvolumeclaim
```

If the file already has `namespaces`, change that line instead of adding a second one. When the app reads your project on a server over SSH, commit and pull there first.

## 3. Check that it works

Open **Metrics**. The first lines come after about 2 minutes. On **Alerts** there should be nothing.

To see a real alert, break something on purpose:

```bash
kubectl -n monitoring create deployment broken --image=does-not.exist/broken
```

After about 6 minutes **Alerts** shows `AppNotAvailable`. Then remove it:

```bash
kubectl -n monitoring delete deployment broken
```

With **Watch: on** at the top of the cluster, the app also notifies you on your computer, while it runs.

## The alerts in the file

| Alert | Means |
| --- | --- |
| `ContainerRestarted` | An app crashed and was started again. Read its logs |
| `MemoryAlmostAtLimit` | Above 80% of its limit for 10 minutes. At 100% it is killed |
| `AppNotAvailable` | Copies of an app do not run for 5 minutes |
| `DatabaseNotReady` | The same for a StatefulSet, mostly a database |
| `VolumeAlmostFull` | A disk is over 80% full. On k3s's own storage (`local-path`) this is the disk of the whole server |
| `CannotMeasure` | Prometheus cannot read something, so other alerts may be missing |

To add your own, put it in `rules.yml` in the file, apply it again, and restart Prometheus:

```bash
kubectl -n monitoring rollout restart deployment/prometheus
```

## Alerts by mail

Useful because the app only notifies you while it runs. You need a mailbox that may send mail over SMTP. Save this as `infra/k8s/alertmanager.yml` and add it to `.gitignore`: it holds a password.

```yaml
global:
  smtp_smarthost: smtp.example.com:587
  smtp_from: alerts@example.com
  smtp_auth_username: alerts@example.com
  smtp_auth_password: change-me
route:
  receiver: me
  group_by: [alertname, namespace]
  repeat_interval: 4h
receivers:
  - name: me
    email_configs:
      - to: you@example.com
        send_resolved: true
```

```bash
kubectl -n monitoring create secret generic alertmanager --from-file=infra/k8s/alertmanager.yml --dry-run=client -o yaml | kubectl apply -f -
kubectl -n monitoring rollout restart deployment/alertmanager
```

Then remove the Secret `alertmanager` from your copy of `monitoring.yaml`, or the next `apply` puts the empty settings back.

**No alert can tell you that the server itself is off**, because the monitoring runs on it. The app notices that while it runs. For every other time, use a check from outside.

## Numbers of your own app

Your app shows its numbers at an address such as `/metrics`, in the format of Prometheus. Most languages have a ready library, for example `prom-client` for Node.js. Then add this to the pod template of your Deployment, under `spec.template.metadata`:

```yaml
annotations:
  prometheus.io/scrape: 'true'
  prometheus.io/port: '3000'
  prometheus.io/path: /metrics
```

A counter named `shop_orders_total` becomes a chart like this:

```yaml
- title: Orders per minute
  query: sum(rate(shop_orders_total[5m])) * 60
```

If that address is reachable from the internet, everybody can read the numbers. Use a port of its own that the Service does not have.

## When it does not work

| You see | Mostly because |
| --- | --- |
| "The profile names no Prometheus" | `monitoring.prometheus` is missing, or not committed yet |
| Empty charts | It started less than 2 minutes ago, or the namespace in `query` is another one |
| The new chart is missing | The app reads the profile when you open the cluster: open it again |
| `CannotMeasure` for `apps` | The port or path in the annotations is wrong |
| Prometheus was killed (`OOMKilled`) | Many containers: raise its memory limit in the file |
| Your cluster has network rules (NetworkPolicy) | Allow the namespace `monitoring` to reach your app's metrics port |

## Remove it

This **deletes all measured numbers**, and everything else in the namespace `monitoring`, GlitchTip too:

```bash
kubectl delete -f docs/new/files/monitoring.yaml
```
