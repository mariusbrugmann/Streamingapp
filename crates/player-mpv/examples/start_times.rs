//! Measures how long a prepared link takes to start, against a local test server.
//! Exits with an error when the design's targets are missed.

#[path = "../tests/common/site.rs"]
mod site;

use std::{
    collections::HashMap,
    process::ExitCode,
    time::{Duration, Instant},
};

use media_core::{playback::PlaybackPhase as Phase, ranking::Quality};
use site::*;

const STARTS: usize = 30;
const LATENCY: Duration = Duration::from_millis(100);
const MEGABITS: usize = 50;

#[tokio::main]
async fn main() -> ExitCode {
    let routes = HashMap::from([("/film", Route::Clip(clip(20, 1080, 8000)))]);
    let link = Link {
        latency: LATENCY,
        bytes_per_second: Some(MEGABITS * 1_000_000 / 8),
    };
    let site = Site::start(routes, link);
    let setup = Setup::new();
    let (mut handed_over, mut shown) = (Vec::new(), Vec::new());
    for _ in 0..STARTS {
        let title = title(&[("1080p", site.url("/film"))], Quality::Auto, true).await;
        let stream_id = title.session.updates().borrow().streams[0]
            .candidate
            .stream_id
            .clone();
        // The link is tested while the title is open, as it would be in the app.
        tokio::time::sleep(Duration::from_millis(400)).await;
        title.preparer.test(&stream_id).await.unwrap();
        let pressed = Instant::now();
        setup.engine.play_best(title, 0.0);
        let now = setup
            .until("picture", 10, |s| s.phase == Phase::Playing)
            .await;
        shown.push(millis(pressed.elapsed()));
        handed_over.push(now.timing.unwrap().load_sent_ms);
        setup.engine.stop();
        setup.until("stop", 5, |s| s.phase == Phase::Idle).await;
    }
    println!(
        "{STARTS} starts, 1080p at 8 Mbps, {MEGABITS} Mbps link, {} ms added latency",
        LATENCY.as_millis()
    );
    let handed_over = report("Play to player", handed_over);
    let shown = report("Play to first frame", shown);
    if handed_over.1 < 100 && shown.0 < 1000 {
        ExitCode::SUCCESS
    } else {
        eprintln!("Target missed: 95% handed over under 100 ms, median first frame under 1 s.");
        ExitCode::FAILURE
    }
}

/// Prints and returns the median and 95th percentile.
fn report(what: &str, mut times: Vec<u32>) -> (u32, u32) {
    times.sort_unstable();
    let at = |percent: usize| times[(times.len() * percent).div_ceil(100) - 1];
    let result = (at(50), at(95));
    println!("{what}: median {} ms, 95% within {} ms", result.0, result.1);
    result
}

fn millis(time: Duration) -> u32 {
    u32::try_from(time.as_millis()).unwrap_or(u32::MAX)
}
