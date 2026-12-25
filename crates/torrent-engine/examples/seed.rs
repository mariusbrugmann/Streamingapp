//! Shares one file with this PC only, for trying out torrents without the internet:
//!
//! ```text
//! cargo run -p torrent-engine --example seed -- <file> [bytes per second]
//! ```
//!
//! The first line it prints says how to find the file. After that, a line each second says how
//! much was uploaded and how often the tracker was asked.

#[path = "../tests/common/mod.rs"]
mod common;

use std::{path::PathBuf, time::Duration};

#[tokio::main]
async fn main() {
    let mut args = std::env::args_os().skip(1);
    let file = PathBuf::from(args.next().expect("Name the file to share."));
    let limit = args.next().map(|text| {
        let text = text.into_string().unwrap_or_default();
        text.parse().expect("The limit is a number of bytes.")
    });
    let seeder = common::Seeder::start(&file).await;
    seeder.limit(limit);
    println!(
        r#"{{"infoHash":"{}","tracker":"{}"}}"#,
        seeder.info_hash, seeder.tracker
    );
    loop {
        println!(
            r#"{{"uploaded":{},"asked":{}}}"#,
            seeder.uploaded(),
            seeder.asked()
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
