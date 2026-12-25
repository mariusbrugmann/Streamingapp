# Contributing

Thank you for helping. For anything larger than a small repair, open an issue first, so that nobody works in vain.

## What does not get in

- Addons, or lists, links or suggestions of them. The app ships empty.
- Anything made for one particular addon, site or account service. Addons do that, and the app treats them all the same.
- Code that an addon could run in the app. Addons answer with data, and nothing else.
- Statistics, advertising, or anything that reports to someone.

## Before you send a change

The [README](README.md#for-developers) says what to install. Then these have to pass:

```bash
cargo fmt --check
```

```bash
cargo clippy --all-targets -- -D warnings
```

```bash
cargo test
```

```bash
npm run typecheck
```

```bash
npm test
```

```bash
npm run test:ui
```

- Add a test that fails without your change.
- Links of addons and videos can hold private keys. They never go to the interface, into a log or into a file that is not encrypted.
- Everything has to work by keyboard and with a screen reader.
- `packages/client/src/generated` is written by `cargo test -p media-app`. Do not edit it.
- A new dependency needs a licence that `deny.toml` allows.

GitHub also builds the app and works it on Windows. That takes about half an hour, and longer when mpv has to be built.

What you contribute is under the project's licence, [GPL-3.0-or-later](LICENSE).
