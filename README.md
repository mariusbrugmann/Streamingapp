# Streamingapp

A Windows media client for the open [Stremio addon protocol](https://github.com/Stremio/stremio-addon-sdk/blob/master/docs/protocol.md), built to start playing quickly. It is an independent project, not affiliated with Stremio.

**It ships empty.** There are no bundled addons, suggested addons, scrapers or content. You install the addons you choose and are responsible for what you use them for.

**Status:** early development. There is no usable app yet. What exists:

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

## Build and test

Tests for `player-mpv` need Linux with `libmpv-dev` and `ffmpeg`.

```bash
cargo test
```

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
