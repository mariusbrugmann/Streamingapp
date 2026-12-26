# Making a release

For the owner of the project. GitHub builds a **draft** from a tag. Nobody can see a draft, and only you publish it.

## Once: the update key

Installed apps accept an update only when it is signed with this key. Make it on your own PC, in a folder outside the project:

```bash
npx @tauri-apps/cli@2.13.1 signer generate -w streamingapp-update.key
```

It asks for a password. Choose a long one and keep it in your password manager.

1. Keep a second copy of `streamingapp-update.key` offline, for example on a USB stick. **Without it, installed apps can never be updated again.** Whoever has the key and the password can give everyone's app a harmful update, so share neither, also not with an AI assistant.
2. On GitHub, open **Settings**, **Environments**, and make an environment named `release`. Under **Required reviewers**, choose yourself. Under **Deployment branches and tags**, allow only tags named `v*`.
3. Add two secrets to that environment: `UPDATE_KEY` with the content of `streamingapp-update.key`, and `UPDATE_KEY_PASSWORD`.
4. The file `streamingapp-update.key.pub` is public. Put its content into `apps/desktop/src-tauri/tauri.conf.json`, in place of `REPLACE-WITH-THE-PUBLIC-KEY`.

Do this before the first release, and do not change the key afterwards.

## Once: private reports

On GitHub, open **Settings**, **Advanced Security**, and turn on **Private vulnerability reporting**. `SECURITY.md` sends people there.

## The name

The first release goes out as Streamingapp. The name people see can change later, but `identifier` in `tauri.conf.json` must stay as it is: it decides where the app keeps its data. A new `productName` also moves the installation, so test an update from the version before it.

## Each release

1. Set the new version in `Cargo.toml`, under `[workspace.package]`. It must be higher than every published one.
2. Write `docs/releases/<version>.md`. People read it in the app under **What's new**, as plain text of at most 5,000 characters.
3. Merge to `main`, and wait until the workflows are green.
4. Tag that commit:

   ```bash
   git tag v0.1.0
   ```

   ```bash
   git push origin v0.1.0
   ```

5. The workflow **Release** builds the installer and tries it on Windows. Then it waits for your approval before it uses the key.
6. Open the draft under **Releases**. It holds the installer, its signature, `latest.json`, `SHA256SUMS` and `mpv-source.tar.xz`. Install the app from the draft and go through `docs/app/checklist.md`.
7. Publish it as the **latest** release. From then on, installed apps offer it within a day.

`mpv-source.tar.xz` must stay with the release for as long as the installer is there: the licence of mpv requires it.

## A release turns out to be bad

Do not only delete it: those who installed it would keep it. Publish a repaired version with a higher number. Until it is ready, mark the release before it as **latest**, so nobody else gets the bad one.

## Trying the workflow

It also runs, without a tag, whenever a change touches the release files, and with **Run workflow**. Then it signs with a key that no app trusts, and makes no draft. The files are in the run, as `trial-release`.
