# Streamingapp

A Windows media client for the open [Stremio addon protocol](https://github.com/Stremio/stremio-addon-sdk/blob/master/docs/protocol.md), built to start playing quickly. It is an independent project, not affiliated with Stremio.

**It ships empty.** There are no bundled addons, suggested addons, scrapers or content. You install the addons you choose and are responsible for what you use them for.

**Status:** early development. The Windows app can install addons, browse, search and play direct links and torrents, with quality switching and automatic next episode. It remembers where you stopped, keeps a library, shows subtitles from addons and files, and filters sources. Addon setups can be kept in profiles and moved to another PC. Torrents stay off until you accept what they do. It has no installer yet. The [checklist](docs/app/checklist.md) describes how to try it.

- `apps/desktop`: the Windows app: the interface (`ui`) and its window (`src-tauri`)
- `packages/client`: everything the interface can ask for, in TypeScript, with a mock
- `crates/media-app`: joins the parts below behind that client
- `crates/media-core`: installs addons, asks them for sources in parallel, filters and ranks the results, starts the best one and falls back when it fails
- `crates/player-mpv`: playback through mpv
- `crates/addon-cli`: a command-line tool for trying addons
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

`scripts/smoke-app.mjs` works the finished app on Windows. The [Windows app workflow](.github/workflows/windows-app.yml) shows how the app is built.

To measure how quickly a tested link starts:

```bash
cargo run --release -p player-mpv --example start_times
```

| Measured 24 December 2026, 30 starts | Median | 95% within |
|---|---|---|
| Play to handing the link to the player | 0 ms | 0 ms |
| Play to first frame | 374 ms | 377 ms |

These come from a test server on the same Linux machine, set to 100 ms latency and 50 Mbps, playing 1080p at 8 Mbps without a window. Real links and Windows have not been measured yet.

## Reporting problems

**Never post a configured addon link or a stream link in an issue.** They can give others access to your accounts. The tool's own output leaves them out.

## Licence

[GPL-3.0-or-later](LICENSE)
