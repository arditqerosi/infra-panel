# VPN access

Make a domain such as `staging.example.com` open only for the devices you choose. Everybody else gets "403 Forbidden".

## Steps

1. **Gateway.** Open a server, then the VPN tab, and set up a gateway. The app checks the server first, installs OpenVPN and makes the certificates. Debian and Ubuntu only.
2. **Export your settings** (Settings, Export). Without the signing key in the keychain of this computer, no device can be added or renewed any more.
3. **Devices.** Each device gets its own `.ovpn` file. This computer can be set up directly. The app says when OpenVPN Connect is missing and where to get it.
4. **Domain.** Choose the domain, or "Only through the VPN" next to an Ingress of a cluster. The app looks at what leads to it, shows the lines for the project, and tests.
5. **DNS**, only after the rule is live. The app shows the change and keeps the old records.

## Where the rule lives

| Your setup | Who writes the rule |
|------------|--------------------|
| Proxy in a Compose project | You, in the repository. A rule only on the server would be gone with the next deploy |
| nginx installed on the server | The app can, after showing the change |
| Ingress made by hand | The app can, after showing the change |
| Ingress of Helm, Argo CD or Flux | You, in its source |

A deploy of an older version without the lines opens the domain again. The app tests every 10 minutes and after each deploy, but only while it runs.

## Clusters

- The gateway stands in the private network of the cluster, on a server that is **not** one of its nodes.
- The cluster must see who a visitor is: `externalTrafficPolicy: Local` on the service of the ingress controller. With `Cluster`, the rule refuses your devices too. Never allow the address of a node: that lets everybody in.
- A cluster that only has a public load balancer, and no private address that the gateway reaches, is not supported.
- For the app to write the rule, bind the role `infra-panel-private-domains` from `deploy/panel-rbac.yaml`. Read its comment first.

## Security

- **Changing DNS alone protects nothing.** The server still answers everybody who knows its address.
- **An `.ovpn` file is like a password.** Never put it into Git, chat or mail. One file for each device, and remove a lost device at once.
- **Keep SSH reachable without the VPN**, or have the console of your provider ready.
- **Published ports lead past the rule.** Bind them to `127.0.0.1` in the Compose file, and make services in a cluster `ClusterIP`.
- **Certificates that renew over HTTP stop renewing.** Change to DNS-01 first.
- **Webhooks, CI and uptime monitors** from outside are refused too.
- **Keep the sign-in of the website**, and use no real customer data on staging. Every device on the gateway can open it.
- **Manage devices on one computer only.** After an import, two computers do not learn of each other's changes.

## What it does not do

It does not send your normal browsing through the VPN, issue website certificates, or commit to your repository. AWS VPN Client does not work with it. OpenVPN Connect on macOS is tried; Tunnelblick, Windows and Linux are not.
