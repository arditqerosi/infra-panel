# Passwords of a project

Part of [From an empty project to a cluster this app manages](../new-project.md).

**What it is:** the page **Secrets** of a cluster or project. It shows which passwords your env files need and which are missing, and it sets them, without a terminal.

**For whom:** projects that keep their passwords in files such as `infra/k8s/prod/secrets/app.env`, which git ignores and a deploy turns into Secrets. A project that uses Sealed Secrets, SOPS or an External Secrets operator does not need it. Compose projects have their own environment variables in this app.

## Set it up

1. Let git ignore the files. In `.gitignore`: `infra/k8s/prod/secrets/*.env`
2. Say in `infra/panel.yaml` where they are. All settings: [panel.yaml](panel-yaml.md#secrets-where-the-passwords-are)

   ```yaml
   secrets:
     folder: infra/k8s/prod/secrets
     templates: infra/k8s/dev/secrets
   ```

3. Commit both, get them onto the machine that deploys, and open the cluster in the app again.

The folder must be there on that machine. Git does not keep an empty one, so put a `README.md` in it. It needs `git` too.

**Every app that uses the project must be newer than 0.7.5.** An older one refuses a `panel.yaml` with `secrets:`.

A file has the form that `kubectl create secret --from-env-file` reads: one `NAME=value` per line, without quotes.

## What the page says

| State | Means |
| --- | --- |
| set | It has a value |
| same as the template | It has the value of the example. Right for a user name, wrong for a password |
| empty | It is there without a value. Grey when the template leaves it empty too |
| missing | The template has it, the file does not |
| only here | The file has it, the template does not |
| there twice | `kubectl` refuses such a file. Remove one of the lines |

## Setting a value

- **Set** gives a name its first value. **Generate and save** makes a random one that you do not see.
- **Replace** needs care. The old value is not kept. PostgreSQL, for example, reads its password only at its first start: with a new one only in the file, the app cannot sign in any more. And what was encrypted with an old key cannot be read with a new one. In production you type the name first.
- The same password is often in two names, such as `DB_PASSWORD` and `DATABASE_URL`. The app says in which other names of these files the old value is. It does not change them, and it does not look in other folders or in the database.
- The new value reaches the apps with the next deploy, not before.

The app writes nothing when git does not ignore the file or already has it, when a deploy is running, when somebody changed the file after you looked, or when the file is a link. It says which.

## Who can see a value

- The list is made on the server and holds names and states only. A value is sent to your computer when you click **Show**, and leaves the screen after 30 seconds.
- The app saves no value. The **Audit** page says when which name was set, replaced or looked at with this app.
- A cluster that is read-only in the app shows no value and changes none.
- The files are readable only by the user that deploys (mode 600). They exist only there: keep an encrypted copy somewhere else.
