# For developers

- `apps/desktop`: the Windows app: the interface (`ui`) and its window (`src-tauri`)
- `packages/client`: everything the interface can ask for, in TypeScript, with a mock
- `crates/media-app`: joins the parts below behind that client
- `crates/media-core`: installs addons, asks them for sources in parallel, filters and ranks the results, starts the best one and falls back when it fails
- `crates/player-mpv`: playback through mpv
- `crates/addon-cli`: a command-line tool for trying addons
- `crates/torrent-engine`: plays torrents
- `crates/start-compare`: times this app and another one from outside
- `apps/proof`: a test app for web controls over mpv video on Windows ([checklist](proof/checklist.md))

The [design](superpowers/specs/2026-12-24-media-client-design.md), [interface breakdown](superpowers/specs/2026-12-24-ui-ux-breakdown.md) and [roadmap](superpowers/plans/2026-12-24-roadmap.md) describe where it is going.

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

A menu in the corner switches between situations such as an addon that is offline. To replace the design, change or replace `apps/desktop/ui`; it uses only `@app/client`, so nothing else has to change. The [interface breakdown](superpowers/specs/2026-12-24-ui-ux-breakdown.md) lists every screen, state and command.

## Work on the website

`website/` holds the page, its film and their tests. The film moves a camera through windows taken from the real interface, so building takes those anew each time.

```bash
npx playwright install chromium
```

```bash
npm run website -- --serve
```

It is then at `http://127.0.0.1:4180`; `/film.html?debug=1` shows the film alone, with a slider. `node website/film-to-gif.mjs` writes it as the GIF of the README, with `ffmpeg`. The logo is `assets/icon.svg`; after a change, run `node scripts/make-icon.mjs`, and change `Logo.tsx`, `logo.rs`, `favicon.svg` and the website's copies too.

A push to `main` puts the site on GitHub Pages, once **Settings**, **Pages**, **Source** is set to **GitHub Actions**.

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

```bash
npm run test:website
```

`scripts/smoke-app.mjs` works the finished app on Windows, and `scripts/smoke-installer.mjs` installs, updates and removes it. The [Windows app workflow](../.github/workflows/windows-app.yml) shows how the app is built. [Real torrent](../.github/workflows/real-torrent.yml) tries a torrent that you choose, on one of GitHub's computers.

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

[Contributing](../CONTRIBUTING.md) says how changes get in, and [Making a release](releasing.md) how versions come out.
