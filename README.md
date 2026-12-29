# Streamingapp

A media player for Windows that finds films and series through addons you choose, and starts them quickly. It speaks the open [Stremio addon protocol](https://github.com/Stremio/stremio-addon-sdk/blob/master/docs/protocol.md). It is an independent project, **not affiliated with Stremio**.

![The start page, with the film watched last on top. The films are invented](docs/images/home.png)

**It ships empty.** There are no bundled addons, suggested addons, scrapers or content. You install the addons you choose and are responsible for what you use them for.

- **Play** starts the best source that starts fast. You can switch the quality while it plays, and if a source fails, the next one takes over.
- Links and torrents are tested when you open a title, so **Play** knows what works.
- Search finds the titles in your addons' lists while you type, also without internet.
- It remembers where you stopped, keeps a library, and goes on to the next episode.
- It shows subtitles from the video, from addons and from your own files.
- Filters hide sources you do not want, such as those that are too large.
- It takes its colours from the accent colour of Windows, in light and in dark.
- Profiles keep different sets of addons, and can be moved to another PC.
- Torrents play too, but stay off until you accept what they do. They can go through a SOCKS5 proxy.

## Install

The newest version is under [Releases](https://github.com/mariusbrugmann/Streamingapp/releases/latest).

1. Download the file that ends in `-setup.exe`. It needs a 64-bit Windows 10 or 11.
2. Run it. It needs no administrator.
3. Under **Addons**, paste the link of an addon that you trust.

**Windows may warn about an unknown publisher.** The installer has no certificate from a company that Windows knows, because those cost money every year. Choose **More info**, then **Run anyway**. To be sure that the file is the one published here, compare its SHA-256 with `SHA256SUMS` in the release:

```powershell
Get-FileHash (Get-Item *-setup.exe)
```

The app looks for new versions once a day. It downloads and installs one only when you say so and its signature is right, and it never restarts by itself. You can turn that off in **Settings**.

## Privacy

The app sends nothing to its makers. [Privacy](docs/privacy.md) says what it stores, and what addons, GitHub, YouTube and other torrent users learn.

## Problems and ideas

[Open an issue](https://github.com/mariusbrugmann/Streamingapp/issues/new/choose). **Never post a configured addon link or a stream link**, also not in a screenshot: they can give others access to your accounts. Report security faults [privately](SECURITY.md).

# For developers

- `apps/desktop`: the Windows app: the interface (`ui`) and its window (`src-tauri`)
- `packages/client`: everything the interface can ask for, in TypeScript, with a mock
- `crates/media-app`: joins the parts below behind that client
- `crates/media-core`: installs addons, asks them for sources in parallel, filters and ranks the results, starts the best one and falls back when it fails
- `crates/player-mpv`: playback through mpv
- `crates/addon-cli`: a command-line tool for trying addons
- `crates/torrent-engine`: plays torrents
- `crates/start-compare`: times this app and another one from outside
- `apps/proof`: a test app for web controls over mpv video on Windows ([checklist](docs/proof/checklist.md))

The [design](docs/superpowers/specs/2026-12-24-media-client-design.md), [interface breakdown](docs/superpowers/specs/2026-12-24-ui-ux-breakdown.md) and [roadmap](docs/superpowers/plans/2026-12-24-roadmap.md) describe where it is going.

## Try an addon

Needs [Rust](https://rustup.rs) 1.97 or later. On Windows, also install the Visual Studio C++ build tools.

```bash
cargo run -p addon-cli -- inspect https://addon.example/manifest.json
```

```bash
cargo run -p addon-cli -- streams movie tt1254207 --primary https://addon.example/manifest.json
```

Configured addon links often contain private keys. To keep them out of your shell history, put them in the `ADDON_PRIMARY` and `ADDON_BACKUP` environment variables, separated by spaces.

## Work on the interface

Needs [Node.js](https://nodejs.org) 22. This runs the interface in a browser with invented data, on any system:

```bash
npm install
```

```bash
npm run dev -w apps/desktop/ui
```

A menu in the corner switches between situations such as an addon that is offline. To replace the design, change or replace `apps/desktop/ui`; it uses only `@app/client`, so nothing else has to change. The [interface breakdown](docs/superpowers/specs/2026-12-24-ui-ux-breakdown.md) lists every screen, state and command.

## Build and test

Tests for `player-mpv` need Linux with `libmpv-dev` and `ffmpeg`.

```bash
cargo test
```

```bash
npm test
```

```bash
npm run test:ui
```

`scripts/smoke-app.mjs` works the finished app on Windows, and `scripts/smoke-installer.mjs` installs, updates and removes it. The [Windows app workflow](.github/workflows/windows-app.yml) shows how the app is built. [Real torrent](.github/workflows/real-torrent.yml) tries a torrent that you choose, on one of GitHub's computers.

To measure how quickly a tested link starts:

```bash
cargo run --release -p player-mpv --example start_times
```

| Measured 25 December 2026, 30 starts of the app on Windows | Median | 95% within |
| --- | --- | --- |
| The addon's answer to its sources on the page | 3 ms | 15 ms |
| Play to handing the link to the player | 0 ms | 0 ms |
| Play to first picture | 439 ms | 460 ms |
| The same beside Stremio | not compared yet | |

These come from the app itself on one of GitHub's Windows computers, which has no graphics card, and a test server on the same computer, set to 100 ms latency and 50 Mbps. The films were 1080p, and the page was open for 1.5 seconds before Play. From the mouse to the screen, seen from outside, it took 598 ms there. The player alone, without a window, takes 374 ms on Linux under the same conditions. Real links have not been measured yet.

[Contributing](CONTRIBUTING.md) says how changes get in, and [Making a release](docs/releasing.md) how versions come out.

## Licence

[GPL-3.0-or-later](LICENSE). The licences of everything inside are in the app, under **Settings**.
