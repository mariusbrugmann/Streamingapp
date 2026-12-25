# What is different here

This is `librqbit` 9.1.0 from crates.io (Apache-2.0, https://github.com/ikatson/rqbit), with three changes. Its tests, examples and web interface are left out.

A peer that has nothing to fetch sleeps for up to 5 s. The original does not wake it when a stream starts or moves, so a jump in a film could take 5 s even with the fastest peers. In `src/torrent_state/streaming.rs`, `wake_idle_peers` now does so whenever a stream starts or reaches another piece. For that, `new_pieces_notify` in `src/torrent_state/live/mod.rs` became `pub(crate)`.

A peer that connects just before a stream starts has nothing to do and is let go. If the stream starts while that happens, the original counts it as the peer's fault and waits 10 to 20 s before it connects again, so opening a video sometimes took that long. `on_peer_died` in `src/torrent_state/live/mod.rs` now connects again at once, and `stream` in `src/torrent_state/streaming.rs` calls peers back after the stream is known instead of before.

The name and password of a SOCKS5 proxy were sent as they are written in its address, with `%` codes, and an IPv6 address with its brackets, so peers could not be reached where trackers could. `SocksProxyConfig::parse` in `src/stream_connect.rs` now decodes them, and `src/session.rs` no longer puts the address in an error.

Remove this folder and its `[patch.crates-io]` entry in the workspace's `Cargo.toml` once a release of `librqbit` does all of this.
