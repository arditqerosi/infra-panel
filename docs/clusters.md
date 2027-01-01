# Clusters of several servers

The app can make a Kubernetes cluster (k3s) from servers you saved, look after it, and help when one of them dies. This page says what happens on your servers, and what stays your job.

The app never rents or buys a server.

## What works with which cluster

| | Created by the app | Any other cluster |
| --- | --- | --- |
| Workloads, logs, deploys, volumes, backups of databases and files | Yes | Yes |
| **If a server dies**: what stops, and what helps against it | Yes | Yes |
| Let the apps of a dead server start on the others | Yes | Yes |
| Go through another server when the first does not answer | By itself | After you chose the other servers in the settings |
| Add servers, take servers out, copies of the cluster's state | Yes | No |

## Create a cluster

**Clusters → Create cluster**. Nothing is changed before you confirm.

1. **Choose the servers** and what each one is. A control server runs Kubernetes itself, and apps too. A worker only runs apps.
2. **Check.** The app looks at every server and tests whether they reach each other. What stops the installation is shown with the lines that solve it.
3. **Confirm.** You see the files, ports and programs that each server gets.
4. **Install.** Each step runs on the server itself, so a lost connection does not cut it off. When the app closes, the installation stops between two steps, and **Go on** continues it. **Take it back** removes only what this installation made.

At the end a small test app proves that all servers reach each other, and is removed again.

### How many control servers

| Control servers | May die |
| --- | --- |
| 1 | None |
| 3 | 1 |
| 5 | 2 |

More than half of them must run, or nothing in the cluster can be changed. 2 are worse than 1, because losing either stops both. That is why the app offers 1, 3 or 5.

### What a server needs

- Debian or Ubuntu with systemd, on x86_64 or arm64
- Root, or `sudo` without a password
- A control server: 2 cores and 2 GB of memory, better 4 GB. A worker: 1 core and 512 MB
- 10 GB of free disk space
- No other Kubernetes

### Network

When all servers share a private network, the cluster uses it. Otherwise the traffic between them is encrypted with WireGuard.

| Port | From | To | For |
| --- | --- | --- | --- |
| TCP 6443 | All servers | Control servers | Kubernetes API |
| TCP 2379, 2380 | Control servers | Control servers | State of the cluster (etcd) |
| TCP 10250 | All servers | All servers | kubelet |
| UDP 8472, with WireGuard UDP 51820 | All servers | All servers | Traffic between apps |

A firewall of your provider must let these through between the servers. On each server the app adds its own firewall table (nftables), which closes them for everybody else. It contains nothing about SSH, so it cannot lock you out.

Port 6443 is not open to the internet. The app comes in through SSH.

### What is left on the servers

- k3s in the version this app brings, `K3S_VERSION` in `src-tauri/src/cluster/setup/config.rs`. The install script is part of the app. To a cluster with an older minor version the app adds no servers: update k3s there first
- Its settings in `/etc/rancher/k3s/config.yaml`, with the key for joining. Only root can read it
- The group `k3s-admin`, which may read the kubeconfig. The SSH user is in it, and so can control the cluster
- The firewall table and the service `deployment-cluster-firewall`

Secrets are encrypted in the state of the cluster.

## Several projects in one cluster

Several repositories can share one cluster. Save the cluster once, then add each project on its **Overview**, under **Projects**.

| Belongs to the cluster | Belongs to the project |
| --- | --- |
| How it is reached, the environment, **Watch** | Repository, profile file, namespaces |
| Servers, and copies of the cluster's state | Deploys, their lock and history, planned deploys |
| Alerts that name no namespace, such as a full disk | Alerts of its namespaces, backups, tunnels, data actions |

- **Menu:** a project has the same pages as a cluster, for its own namespaces. The menu of each starts with what it is opened for most, and the rest is under **More**: servers, security and packages for the cluster, **Deploy** and workloads for a project. A cluster without projects lists everything. Click the name of what is open to close its menu. A cluster with projects has no **Deploy** in its menu, unless it has a **Repository path** of its own. All its other pages stay, because they also cover what belongs to no project.
- A project shows only its own namespaces. Two projects of a cluster cannot have the same one.
- Projects can be deployed at the same time: each has a lock of its own.
- Only the cluster is watched in the background. That covers its projects, so nothing is told twice.
- A read-only cluster makes its projects read-only too.
- Removing a cluster from the app removes its projects from the app.
- To use one Alertmanager for all, name it in the profile of the cluster and in those of its projects.
- **Limits:** the project's Overview sets how much memory, pods and storage it may use, and creates its namespace. The cluster's Overview shows how full each project is, and whether all fit when the biggest server is off.
- The cluster's Overview warns when two projects want the same web address, or one names none.
- **Deploy key:** the app reaches every project with the rights of the cluster. For deploys from somewhere else, the project's Overview makes a key that works in its namespaces only.
- When a project is removed from the app, its limits and keys in the cluster stay. End the keys first.

What the projects share (web traffic, certificates, monitoring, quotas) is best kept in a repository of its own, which is then the **Repository path** of the cluster. Step by step: [Several projects in one cluster](new/shared-cluster.md).

## Add or remove a server

On the cluster's **Overview**. Before every change the app copies the state of the cluster. Without that copy it changes nothing.

Removing a server first moves its apps to the others. Data that is only on that server is **deleted**. The app names it, offers a backup of the databases it knows, and asks for the server's name. It refuses when too few control servers would be left.

## When a server dies

| | What happens |
| --- | --- |
| Apps without own data | Kubernetes starts them on another server after about 5 minutes |
| Apps with data on that server's disk | They wait, because the data is not on the other servers |
| A database with copies on several servers | Another copy takes over |
| Domains that point only to that server | They do not open until you change the DNS record |

**If a server dies** in the cluster's menu shows this for each server beforehand, with lines for your manifests.

When a server has not answered for 5 minutes, its card on the **Overview** gets **This server is gone**:

1. **Switch the server off at your provider first.** If it still runs, two copies of a database can write at once, and that destroys data. The app refuses while the server answers over SSH, but it cannot see a server that only lost its network.
2. The app frees what was tied to the server. The old files on it are kept.
3. If you choose so, apps whose data was only there start again with an **empty** disk. Put a backup back on the **Data** page.
4. Take the server out of the cluster, and add a new one.

When most control servers are lost, this does not work, because the cluster takes no changes. Restore its state instead.

## Copies of the cluster's state

On the **Data** page, only for clusters the app created. The app makes a copy every day at 3 while it runs, and before servers change.

- A copy contains all settings and secrets of the cluster, encrypted. **It does not contain databases or files.** They need their own backups.
- The key for it is in the keychain of this computer. Export your setup in the **Settings** and keep the file elsewhere: without the key, no copy can be read.
- A restore undoes every change since the copy, and stops the cluster for some minutes. The app gives you the commands in order, but does not run them. It also works when all control servers are lost.

## Backups of uploaded files

The **Data** page also backs up the files in [SeaweedFS](https://github.com/seaweedfs/seaweedfs), one backup for each bucket, with the same schedule, copies and restore as the databases. The store keeps running.

- A backup is a normal `.tar.gz`: any program can open it. Names, content types and cache settings are kept, but not the store's own labels on files (`x-amz-meta-…`, tags).
- Each backup holds all files of the bucket. The app keeps several, so plan the disk space on this computer.
- A bucket whose files delete themselves within a week is left out. A bucket that keeps old versions is not supported, and the screen names it.
- A restore first puts every file of the backup back, then deletes the files that came later. The bucket must exist.
- Databases and files are not saved at the same moment. A file added in between can be missing from one of them.

## Databases that survive

Replication is not a backup: a table deleted by mistake is deleted in every copy.

For data on one server only, **Keep it alive** on the page **If a server dies** shows what to do. For PostgreSQL it gives the steps to three copies on three servers with [CloudNativePG](https://cloudnative-pg.io): a backup, the operator, the lines for your repository, and the change-over of your apps. The app does not move a database by itself.

- Tables in the database `postgres` are not moved. The guide says so.
- The image has no `pg_cron`. An app that needs it needs its own image.
- Run the operator twice. In our tests, writes worked again after 96 seconds with two, and 364 seconds with one.

For other databases and for files the page explains the ways, without steps. The app shows volumes of [Longhorn](https://longhorn.io) with their copies, but does not install it.

## What the app does not do

- Install anything else than k3s, or on other systems than Debian and Ubuntu
- Update k3s
- Turn a cluster you made yourself into one it can add servers to
- Spread one cluster over several regions
- Replace a dead server, or change a DNS record because of one
- Watch while it is closed: the daily copies, backups and notifications only run while the app runs

## What was tested

On throwaway virtual machines (Debian 12 and Ubuntu 24.04, arm64): creating, adding, removing, power cuts in the middle, dead workers and control servers, both ways of restoring, and moving PostgreSQL 16 and 19.

Not yet tested: servers at a real provider, a working cluster on x86_64, a jump server in front of the cluster's servers, a real Longhorn, and large databases. Until you tried it yourself, do not keep the only copy of important data in such a cluster.

## Rights

Creating, adding and removing servers runs as root over SSH, not with the app's account in the cluster. For the rest, `deploy/panel-rbac.yaml` has the roles. Freeing the apps of a dead server needs the optional roles `infra-panel-nodes` and `infra-panel-gone-servers`.
