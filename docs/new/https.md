# A domain with https

Part of [From an empty project to a cluster this app manages](../new-project.md).

**What you get:** `https://shop.example.com` with a free certificate that renews itself.

**Do you need it?** Yes, before real people use your site. Without it browsers warn, and passwords travel readable.

**It costs** nothing. The certificates come from [Let's Encrypt](https://letsencrypt.org), and [cert-manager](https://cert-manager.io) fetches them. You need a domain of your own.

## 1. Before you start

- The domain's DNS record (type `A`) points to your server. Check it: `dig +short shop.example.com` must print the server's address.
- Ports **80 and 443** are open on the server and in your provider's firewall. Let's Encrypt comes in on port 80, so it must stay open.
- `http://shop.example.com` shows your app. If not, solve that first: see [A domain](../new-project.md#a-domain).

This does not work on your own computer, because Let's Encrypt cannot reach it.

## 2. Install cert-manager

```bash
kubectl apply -f https://github.com/cert-manager/cert-manager/releases/download/v1.22.0/cert-manager.yaml
kubectl -n cert-manager rollout status deployment/cert-manager-webhook --timeout=300s
```

## 3. Say where certificates come from

Save this as `infra/k8s/issuers.yaml`, with your own mail address. `traefik` is what k3s uses for domains.

```yaml
# For trying: its certificates are not trusted by browsers, but mistakes cost nothing
apiVersion: cert-manager.io/v1
kind: ClusterIssuer
metadata:
  name: letsencrypt-staging
spec:
  acme:
    server: https://acme-staging-v02.api.letsencrypt.org/directory
    email: you@example.com
    privateKeySecretRef: { name: letsencrypt-staging }
    solvers:
      - http01: { ingress: { ingressClassName: traefik, serviceType: ClusterIP } }
---
apiVersion: cert-manager.io/v1
kind: ClusterIssuer
metadata:
  name: letsencrypt
spec:
  acme:
    server: https://acme-v02.api.letsencrypt.org/directory
    email: you@example.com
    privateKeySecretRef: { name: letsencrypt }
    solvers:
      - http01: { ingress: { ingressClassName: traefik, serviceType: ClusterIP } }
```

```bash
kubectl apply -f infra/k8s/issuers.yaml
kubectl get clusterissuers
```

Both should say `True` after a few seconds.

## 4. Use it for your domain

Replace the Ingress of your project with this one. The first part sends visitors from `http` to `https`.

```yaml
apiVersion: traefik.io/v1alpha1
kind: Middleware
metadata:
  name: https
  namespace: shop
spec:
  redirectScheme: { scheme: https, permanent: true }
---
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata:
  name: web
  namespace: shop
  annotations:
    cert-manager.io/cluster-issuer: letsencrypt-staging
    traefik.ingress.kubernetes.io/router.entrypoints: websecure
spec:
  ingressClassName: traefik
  tls:
    - hosts: [shop.example.com]
      secretName: web-tls # cert-manager makes it
  rules:
    - host: shop.example.com
      http:
        paths:
          - path: /
            pathType: Prefix
            backend: { service: { name: web, port: { number: 80 } } }
---
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata:
  name: web-to-https
  namespace: shop
  annotations:
    traefik.ingress.kubernetes.io/router.entrypoints: web
    traefik.ingress.kubernetes.io/router.middlewares: shop-https@kubernetescrd
spec:
  ingressClassName: traefik
  rules:
    - host: shop.example.com
      http:
        paths:
          - path: /
            pathType: Prefix
            backend: { service: { name: web, port: { number: 80 } } }
```

In another namespace, `shop-https@kubernetescrd` becomes `<namespace>-https@kubernetescrd`.

Apply it, and wait until the certificate says `True`, mostly within 2 minutes:

```bash
kubectl -n shop get certificate --watch
```

Your browser now warns about the certificate. That is right: it is the one for trying. Change `letsencrypt-staging` to `letsencrypt` in the Ingress and apply again. Soon the warning is gone.

## Check that it works

```bash
curl -sI http://shop.example.com | head -3
curl -sI https://shop.example.com | head -1
```

The first answers `301` or `308` with an address that starts with `https`. The second answers without a complaint.

The **Config** page of the app lists your certificates, and **Expiry** in the menu tells you 14 days before one ends. That should never happen, because cert-manager renews it long before.

The steps of this page were tested with a test authority on a throwaway cluster, not with a real domain and Let's Encrypt.

## When it does not work

Ask what it is waiting for. The last lines say it in plain words:

```bash
kubectl -n shop describe challenge
```

| You see | Mostly because |
| --- | --- |
| `Waiting for HTTP-01 challenge propagation` | The DNS record does not point to this server yet, or port 80 is closed |
| No certificate at all | The annotation with the issuer is missing, or its name is wrong |
| `rateLimited` | Too many tries. Let's Encrypt allows 5 failed ones per domain and hour, and 5 equal certificates in 7 days. Use `letsencrypt-staging` until it works |
| `TRAEFIK DEFAULT CERT` in the browser | The certificate is not there yet, or `secretName` is another one |
| An `AAAA` record exists | Let's Encrypt also tries IPv6. Remove the record when your server has no IPv6 |
