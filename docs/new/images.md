# Build your images automatically

Part of [From an empty project to a cluster this app manages](../new-project.md).

**What you get:** each push to `main` builds an image. A minute later its version can be deployed from the **Deploy** page.

**Do you need it?** Not at the start: `docker build` and `docker push` do the same by hand. It is worth it when you deploy often, or build on a Mac for a normal server.

**It costs** nothing for public repositories. For private ones GitHub Free includes compute worth $12 a month, which is 2,000 minutes on its normal Linux machine. Without a payment method on file, builds stop when that is used up, and nothing is charged. GitHub does not charge for storing container images at the moment ([Actions](https://docs.github.com/en/billing/concepts/product-billing/github-actions), [Packages](https://docs.github.com/en/billing/concepts/product-billing/github-packages), read in December 2026).

## 1. The workflow

You need a `Dockerfile` in your project. Save this as `.github/workflows/image.yml` and push it to `main`:

```yaml
name: Image

on:
  push:
    branches: [main]

jobs:
  build:
    runs-on: ubuntu-latest
    permissions:
      contents: read
      packages: write
    steps:
      - uses: actions/checkout@v7
      - uses: docker/setup-buildx-action@v4
      - uses: docker/login-action@v4
        with:
          registry: ghcr.io
          username: ${{ github.actor }}
          password: ${{ secrets.GITHUB_TOKEN }}
      - uses: docker/build-push-action@v7
        with:
          context: .
          push: true
          # The full commit id: this is what the Deploy page looks for
          tags: ghcr.io/acme/shop:${{ github.sha }}
          cache-from: type=gha
          cache-to: type=gha,mode=max
```

Change `acme/shop` to your own name, in **small letters** only. `GITHUB_TOKEN` exists by itself: you create nothing.

Look at the tab **Actions** on GitHub. When it is green, the image is there.

**A server with an ARM processor** (`uname -m` prints `aarch64`) needs `runs-on: ubuntu-24.04-arm` instead.

**Several apps in one repository:** one `build-push-action` step for each, with its own `file:` and `tags:`. List every image in `versions.images` of your `panel.yaml`.

## 2. Let the cluster download it

A new image on GitHub is **private**. You have two ways.

**Make it public.** On GitHub: your profile → **Packages** → the image → **Package settings** → **Change visibility**. Everybody can then download the image, and the code in it.

**Keep it private, and give the cluster a login.** On GitHub: **Settings → Developer settings → Personal access tokens → Tokens (classic)**. Create one with only `read:packages`. The newer "fine-grained" tokens do not work for images. Then:

```bash
printf 'Token: '; read -rs TOKEN; echo
kubectl -n shop create secret docker-registry ghcr --docker-server=ghcr.io --docker-username=YOUR-GITHUB-NAME --docker-password="$TOKEN"
unset TOKEN
```

`read` keeps the token out of your shell's history. Use the Secret in `infra/k8s/app.yaml`, next to `containers`:

```yaml
spec:
  template:
    spec:
      imagePullSecrets: [{ name: ghcr }]
```

When the token ends, new versions no longer start. What runs already goes on. Make a new token, delete the Secret, and create it again.

## 3. Tell the app

In `infra/panel.yaml`:

```yaml
versions:
  source: commits
  branch: main
  images:
    - ghcr.io/acme/shop
```

The **Deploy** page then asks the registry whether the image of a version exists. For a private image, choose a version there, then **Set a registry token (private images)**, with your GitHub name and the same token. It is kept in the keychain of your computer.

## Check that it works

Push a small change, wait for the green check on GitHub, and open **Deploy**. The new commit is on top, and choosing it says that all images are in the registry.

The private login was tested with a registry of our own, and the workflow follows one that builds other projects. This exact workflow has not run on GitHub yet.

## When it does not work

| You see | Mostly because |
| --- | --- |
| `denied` or `permission_denied` when pushing | `packages: write` is missing, or the image was first pushed by hand. Then connect it to the repository in its **Package settings** |
| `repository name must be lowercase` | Capital letters in the image name |
| "Private or not there" on the Deploy page | The build is not finished, or the registry token is missing in the app |
| `ImagePullBackOff` | The cluster has no login, or it is in another namespace than the app |
| `exec format error` | Built for another processor: see ARM above |
