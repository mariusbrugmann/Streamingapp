//! Alone in its file: FFmpeg sends its log to the first player in a process only.

mod common;

use common::*;
use media_core::player::{FailReason, Player, PlayerEvent::Failed};

#[test]
fn says_why_it_failed() {
    let server = Server::start();
    let (player, rx) = player();
    for (address, want) in [
        (server.url("/forbidden"), FailReason::HttpStatus(403)),
        ("http://127.0.0.1:1/x".into(), FailReason::Refused),
        ("http://no-such.invalid/x".into(), FailReason::HostNotFound),
        (server.url("/page"), FailReason::NotVideo),
        (server.url("/forbidden"), FailReason::HttpStatus(403)),
    ] {
        let id = player.load(&request(&address)).unwrap();
        let events = rx.wait_for(|e| matches!(e, Failed { load_id, .. } if *load_id == id));
        assert_eq!(
            events.last(),
            Some(&Failed {
                load_id: id,
                reason: want
            }),
            "{address}"
        );
    }
}
