# What is different here

This is `librqbit` 9.1.0 from crates.io (Apache-2.0, https://github.com/ikatson/rqbit), with one change. Its tests, examples and web interface are left out.

A peer that has nothing to fetch sleeps for up to 5 s. The original does not wake it when a stream starts or moves, so a jump in a film could take 5 s even with the fastest peers. In `src/torrent_state/streaming.rs`, `wake_idle_peers` now does so whenever a stream starts or reaches another piece. For that, `new_pieces_notify` in `src/torrent_state/live/mod.rs` became `pub(crate)`.

Remove this folder and its `[patch.crates-io]` entry in the workspace's `Cargo.toml` once a release of `librqbit` wakes its peers.
