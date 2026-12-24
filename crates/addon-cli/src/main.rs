//! Tries addons from the command line. Stores nothing and never prints a full address.

use std::{process::ExitCode, sync::Arc, time::Duration};

use clap::{Parser, Subcommand, error::ErrorKind};
use media_core::{
    input::{AddonInput, parse_input},
    manifest::Manifest,
    model::parse_catalog,
    ranking::{Filters, Plays, Quality, RankContext, Ranked},
    registry::{InstalledAddon, Tier},
    router::{AddonProgress, AddonStatus, Phase, RouterAddon, StreamRouter},
    transport::{HttpTransport, Request, SnippetTransport, Transport, http_client},
};

#[derive(Parser)]
#[command(
    version,
    about = "Try Stremio-protocol addons. No addons are included."
)]
struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Show what an addon offers
    Inspect {
        /// Left out, the first address in ADDON_PRIMARY is used
        address: Option<String>,
    },
    /// List titles from one of an addon's catalogs
    Catalog {
        /// ADDRESS TYPE ID. Without ADDRESS, the first one in ADDON_PRIMARY is used.
        #[arg(num_args = 2..=3, required = true, value_names = ["ADDRESS", "TYPE", "ID"])]
        catalog: Vec<String>,
        #[arg(long)]
        search: Option<String>,
    },
    /// Ask several addons for sources at once and rank the results
    Streams {
        #[arg(value_name = "TYPE")]
        kind: String,
        video_id: String,
        /// Fast addons. Can also be set in ADDON_PRIMARY, separated by spaces.
        #[arg(long, num_args = 1.., env = "ADDON_PRIMARY", value_delimiter = ' ', hide_env_values = true)]
        primary: Vec<String>,
        /// Slow addons, dropped once the fast ones find enough. Also ADDON_BACKUP.
        #[arg(long, num_args = 1.., env = "ADDON_BACKUP", value_delimiter = ' ', hide_env_values = true)]
        backup: Vec<String>,
        #[arg(long, default_value = "auto", value_parser = ["auto", "2160", "1440", "1080", "720"])]
        quality: String,
    },
}

/// Exit code and message.
struct Failure(u8, String);

const CATALOG_LIMIT: Duration = Duration::from_secs(10);

/// The parser's own errors repeat the arguments, which can be private links.
fn read_arguments() -> Result<Cli, ExitCode> {
    Cli::try_parse().map_err(|error| match error.kind() {
        ErrorKind::DisplayHelp
        | ErrorKind::DisplayVersion
        | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            // Nothing useful can be done if the terminal is gone.
            let _ = error.print();
            ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(2))
        }
        _ => {
            eprintln!("The arguments were not understood. Add --help to see how to use them.");
            ExitCode::from(2)
        }
    })
}

fn address_or_first_primary(address: Option<String>) -> Result<String, Failure> {
    address
        .or_else(|| {
            let list = std::env::var("ADDON_PRIMARY").ok()?;
            list.split_whitespace().next().map(str::to_owned)
        })
        .ok_or_else(|| wrong_input("Give an addon address, or set ADDON_PRIMARY."))
}

fn wrong_input(message: impl ToString) -> Failure {
    Failure(2, message.to_string())
}

fn failed(message: impl ToString) -> Failure {
    Failure(1, message.to_string())
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = match read_arguments() {
        Ok(cli) => cli,
        Err(code) => return code,
    };
    let result = match cli.command {
        Action::Inspect { address } => match address_or_first_primary(address) {
            Ok(address) => inspect(&address).await,
            Err(failure) => Err(failure),
        },
        Action::Catalog {
            mut catalog,
            search,
        } => {
            let given = (catalog.len() == 3).then(|| catalog.remove(0));
            match address_or_first_primary(given) {
                Ok(address) => list_catalog(&address, &catalog[0], &catalog[1], search).await,
                Err(failure) => Err(failure),
            }
        }
        Action::Streams {
            kind,
            video_id,
            primary,
            backup,
            quality,
        } => streams(&kind, &video_id, &primary, &backup, &quality).await,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure(code, message)) => {
            eprintln!("{message}");
            ExitCode::from(code)
        }
    }
}

fn connect(address: &str) -> Result<(AddonInput, Arc<dyn Transport>), Failure> {
    let input = parse_input(address).map_err(wrong_input)?;
    let transport: Arc<dyn Transport> = match &input {
        AddonInput::Url(url) => Arc::new(HttpTransport::new(
            http_client().map_err(failed)?,
            url.clone(),
        )),
        AddonInput::Snippet(snippet) => Arc::new(SnippetTransport::new(snippet.clone())),
    };
    Ok((input, transport))
}

async fn inspect(address: &str) -> Result<(), Failure> {
    let (input, transport) = connect(address)?;
    let manifest = transport.manifest().await.map_err(failed)?;
    println!(
        "{} {}",
        one_line(&manifest.name),
        one_line(&manifest.version)
    );
    if !manifest.description.is_empty() {
        println!("{}", one_line(&manifest.description));
    }
    let resources: Vec<&str> = manifest.resources.iter().map(|r| r.name.as_str()).collect();
    println!("Offers: {}", one_line(&resources.join(", ")));
    println!("Types: {}", one_line(&manifest.types.join(", ")));
    for catalog in &manifest.catalogs {
        println!(
            "Catalog: {} ({} {})",
            one_line(&catalog.name),
            one_line(&catalog.kind),
            one_line(&catalog.id)
        );
    }
    let hints = &manifest.behavior_hints;
    let insecure = matches!(&input, AddonInput::Url(url) if url.is_insecure());
    for (applies, warning) in [
        (hints.adult, "includes adult content"),
        (hints.p2p, "uses torrents, which can reveal your IP address"),
        (insecure, "the connection is not encrypted"),
        (
            hints.configuration_required,
            "must be configured on its own page first",
        ),
    ] {
        if applies {
            println!("Warning: {warning}");
        }
    }
    Ok(())
}

async fn list_catalog(
    address: &str,
    kind: &str,
    id: &str,
    search: Option<String>,
) -> Result<(), Failure> {
    let (_, transport) = connect(address)?;
    let mut request = Request::new("catalog", kind, id);
    request.extra = search
        .map(|text| ("search".to_owned(), text))
        .into_iter()
        .collect();
    let reply = tokio::time::timeout(CATALOG_LIMIT, transport.get(&request))
        .await
        .map_err(|_| failed("The addon did not answer within 10 seconds."))?
        .map_err(failed)?;
    let titles = parse_catalog(&reply.body).map_err(failed)?;
    if titles.is_empty() {
        println!("No titles found.");
    }
    for title in titles {
        let year = title.release_info.unwrap_or_default();
        println!(
            "{}  {}  {}",
            one_line(&title.id),
            one_line(&title.name),
            one_line(&year)
        );
    }
    Ok(())
}

async fn streams(
    kind: &str,
    video_id: &str,
    primary: &[String],
    backup: &[String],
    quality: &str,
) -> Result<(), Failure> {
    let wanted: Vec<(&str, Tier)> = primary
        .iter()
        .map(|address| (address.as_str(), Tier::Primary))
        .chain(
            backup
                .iter()
                .map(|address| (address.as_str(), Tier::Backup)),
        )
        .filter(|(address, _)| !address.is_empty())
        .collect();
    if wanted.is_empty() {
        return Err(wrong_input("Give at least one addon with --primary."));
    }
    // Manifests are fetched together so one slow addon does not hold up the rest.
    let mut loading = Vec::new();
    for (address, tier) in wanted {
        let (input, transport) = connect(address)?;
        let task = tokio::spawn({
            let transport = transport.clone();
            async move { transport.manifest().await }
        });
        loading.push((input, transport, tier, task));
    }
    let mut addons = Vec::new();
    for (number, (input, transport, tier, task)) in (1..).zip(loading) {
        match task.await.map_err(failed)? {
            Ok(manifest) => addons.push(RouterAddon {
                addon: installed(number, input, manifest, tier),
                transport,
            }),
            Err(error) => println!("Addon {number}: {error}"),
        }
    }

    let context = RankContext {
        plays: Plays {
            torrents: true,
            youtube: true,
        },
        quality: quality.parse().map_or(Quality::Auto, Quality::Fixed),
        display_height: 2160,
        runtime: None,
        throughput_mbps: None,
        follow: None,
        filters: Filters {
            allow_torrents: true,
            ..Filters::default()
        },
    };
    let session = StreamRouter::new().open(kind, video_id, addons, context);
    let mut updates = session.updates();
    let result = updates
        .wait_for(|s| {
            let waiting = s.addons.iter().any(|a| a.status == AddonStatus::Waiting);
            s.phase == Phase::Complete || !waiting
        })
        .await
        .map_err(failed)?
        .clone();

    for addon in &result.addons {
        println!("{}", progress_line(addon));
    }
    println!();
    if result.streams.is_empty() {
        println!("No sources found.");
    }
    for (number, stream) in (1..).zip(&result.streams) {
        println!("{number}. {}", stream_line(stream));
    }
    Ok(())
}

fn installed(number: i64, input: AddonInput, manifest: Manifest, tier: Tier) -> InstalledAddon {
    InstalledAddon {
        install_id: number.to_string(),
        input,
        manifest,
        enabled: true,
        tier,
        order: number,
        timeout: tier.default_timeout(),
        allow_probe: false,
        share_playback: false,
        share_library: false,
    }
}

fn progress_line(addon: &AddonProgress) -> String {
    let status = match addon.status {
        AddonStatus::Done => format!("{} sources", addon.count),
        AddonStatus::Empty => "nothing found".to_owned(),
        AddonStatus::Skipped => "skipped, enough found".to_owned(),
        AddonStatus::Unsupported => "does not cover this title".to_owned(),
        AddonStatus::Waiting => "still waiting".to_owned(),
        AddonStatus::Timeout | AddonStatus::Error => addon.message.clone().unwrap_or_default(),
    };
    let time = addon
        .elapsed_ms
        .map_or(String::new(), |ms| format!(" ({ms} ms)"));
    format!("{}: {status}{time}", one_line(&addon.name))
}

fn stream_line(r: &Ranked) -> String {
    let c = &r.candidate;
    let size = c
        .facts
        .size_bytes
        .map(|bytes| format!("{:.1} GB", bytes as f64 / 1e9));
    let text = c.stream.name.as_deref().map(one_line);
    let state = match (&r.hidden_by, r.playable) {
        (Some(filter), _) => Some(format!("hidden: {filter}")),
        (None, false) => Some("cannot be played in the app".to_owned()),
        (None, true) => None,
    };
    [
        Some(r.reasons.join(", ")),
        size,
        Some(
            c.addon_names
                .iter()
                .map(|n| one_line(n))
                .collect::<Vec<_>>()
                .join(" + "),
        ),
        text,
        state,
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" | ")
}

/// Addon text is untrusted: control characters could rewrite the terminal, and some
/// addons repeat private addresses in their descriptions.
fn one_line(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .map(|word| if word.contains("://") { "[link]" } else { word })
        .collect::<Vec<_>>()
        .join(" ")
}
