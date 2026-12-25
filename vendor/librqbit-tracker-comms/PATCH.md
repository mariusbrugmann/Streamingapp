# What is different here

This is `librqbit-tracker-comms` 9.1.0 from crates.io (Apache-2.0, https://github.com/ikatson/rqbit), with one change.

`UdpTrackerClient::new` in `src/tracker_comms_udp.rs` bound its socket to `[::]` only. On a PC with IPv6 turned off that fails, and with it the whole torrent session. It now falls back to `0.0.0.0`.

Remove this folder and the `[patch.crates-io]` entry in the workspace's `Cargo.toml` once a release of `librqbit` starts without IPv6.
