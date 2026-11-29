//! `glurmo` shows who holds which cores and GPUs on a batch-scheduler cluster.

mod clock;
mod config;
mod diff;
#[cfg(test)]
mod fixture;
mod hub;
mod library;
mod logging;
mod passwd;
mod past;
mod rollup;
mod sampler;
mod server;
mod shutdown;
mod slurm;
mod store;
mod tui;

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tokio::signal::unix::SignalKind;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;

use config::{Config, Keep, Storage};
use glurmo_model::{Cluster, JobState, Login, Owner};
use hub::Hub;
use library::Library;
use sampler::Sampler;
use slurm::Source;
use slurm::recording::{Recorder, Replay};
use slurm::{Sample, Slurm};
use store::{Settings, Store};

/// Live view of who holds which cores and GPUs on a cluster.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// The config file. Without it, `$XDG_CONFIG_HOME/glurmo/config.ron` is read if it exists.
    #[arg(long, global = true, value_name = "FILE")]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Sample the cluster, keep its history and serve both over HTTP.
    Serve {
        /// Answer from a recording at the pace it was recorded, with history in a throwaway store, and
        /// keep serving its last state once it runs out.
        #[arg(long, value_name = "FILE")]
        replay: Option<PathBuf>,
        /// Play the recording this many times faster than it was recorded.
        #[arg(long, default_value_t = 1, requires = "replay")]
        speed: u32,
    },
    /// Show the cluster in the terminal, following a server or sampling in-process.
    Tui {
        /// The server to follow, such as `http://head:8765`. It overrides the config's.
        #[arg(long, value_name = "URL", conflicts_with = "embedded")]
        server: Option<String>,
        /// Sample the cluster in-process, even when the config names a server.
        #[arg(long)]
        embedded: bool,
        /// Whose jobs `m` and the `Mine` panel show, in place of `$USER`. It overrides the config's.
        #[arg(long, value_name = "LOGIN")]
        me: Option<String>,
    },
    /// Print site facts, capabilities, each command's cost, and suggested intervals.
    Probe,
    /// Copy the history in a SQLite store into a TimescaleDB database that holds none yet.
    Copy {
        /// The SQLite store. A server may be writing to it.
        sqlite: PathBuf,
        /// The TimescaleDB server, as a connection string such as `host=db user=glurmo dbname=glurmo`.
        timescale: String,
    },
    /// Sample the cluster and print each tick's changes as a line of JSON.
    Sample {
        /// Read everything once, print it as JSON and exit.
        #[arg(long)]
        once: bool,
        /// Answer from a recording instead of the cluster.
        #[arg(long, value_name = "FILE")]
        replay: Option<PathBuf>,
        /// Keep history in the store the config names.
        #[arg(long)]
        store: bool,
    },
    /// Sample the cluster and save every call and its answer as JSON lines.
    Record {
        /// Rewrite logins, job names, free-text reasons and errors, so the recording can become a test fixture.
        #[arg(long)]
        pseudonymize: bool,
        /// How long to keep sampling after the first tick.
        #[arg(long, default_value_t = 0)]
        minutes: i64,
        /// Where to write the recording.
        out: PathBuf,
    },
    /// Rewrite a raw recording's logins, job names, free-text reasons and errors, so it can become a test fixture.
    Pseudonymize {
        /// The raw recording.
        raw: PathBuf,
        /// Where to write the rewritten recording.
        out: PathBuf,
    },
    /// Turn a recording of Slurm's command output, which glurmo made before it spoke the protocol, into
    /// one of calls and answers.
    Convert {
        /// The recording of command output.
        old: PathBuf,
        /// Where to write the converted recording.
        out: PathBuf,
    },
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    logging::start();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

/// Runs the command `cli` names.
async fn run(cli: Cli) -> Result<()> {
    let config = Config::load(cli.config.as_deref())?;
    match cli.command {
        Command::Serve { replay, speed } => serve(&config, replay.as_deref(), speed).await?,
        Command::Tui {
            server,
            embedded,
            me,
        } => {
            let server = if embedded {
                None
            } else {
                server.or_else(|| config.tui.server.clone())
            };
            let me = me.map(Login).or_else(|| config.tui.me.clone());
            tui::run(&config, server.as_deref(), me).await?;
        }
        Command::Probe => {
            let mut slurm = Slurm::connect(Source::live(&config.slurm)?, None).await?;
            print!("{}", slurm::probe::probe(&mut slurm).await?);
        }
        Command::Copy { sqlite, timescale } => {
            let copied = store::copy(&sqlite, &timescale)?;
            for rows in &copied {
                println!(
                    "{}: {} rows in SQLite, {} in TimescaleDB",
                    rows.table, rows.source, rows.target
                );
            }
            if copied.iter().any(|rows| rows.source != rows.target) {
                anyhow::bail!("the copy does not hold what the SQLite store held");
            }
        }
        Command::Sample {
            once,
            replay,
            store,
        } => {
            let source = match replay {
                Some(path) => Source::Replay(Replay::open(&path)?),
                None => Source::live(&config.slurm)?,
            };
            let mut slurm = Slurm::connect(source, None).await?;
            if once {
                let sample = slurm.sample().await?;
                println!("{}", serde_json::to_string(&sample)?);
                summarize(&sample);
            } else {
                let store = if store {
                    Some(open_store(&config.store, &slurm.site().cluster)?)
                } else {
                    None
                };
                stream(slurm, &config, store, None).await?;
            }
        }
        Command::Record {
            pseudonymize,
            minutes,
            out,
        } => {
            let recorder = Recorder::create(&out, pseudonymize)?;
            let slurm = Slurm::connect(Source::live(&config.slurm)?, Some(recorder)).await?;
            let until = glurmo_model::UnixTime(slurm.now().0 + minutes * 60);
            stream(slurm, &config, None, Some(until)).await?;
            tracing::info!("recorded to {}", out.display());
        }
        Command::Pseudonymize { raw, out } => {
            let mut recorder = Recorder::create(&out, true)?;
            for exchange in slurm::recording::read(&raw)? {
                recorder.write(&exchange)?;
            }
        }
        Command::Convert { old, out } => {
            let file =
                File::open(&old).with_context(|| format!("cannot open {}", old.display()))?;
            let exchanges = BufReader::new(file)
                .lines()
                .enumerate()
                .map(|(number, line)| {
                    serde_json::from_str(&line?)
                        .with_context(|| format!("{} line {}", old.display(), number + 1))
                })
                .collect::<Result<Vec<slurm::cli::Exchange>>>()?;
            let mut recorder = Recorder::create(&out, false)?;
            for exchange in slurm::cli::convert(&exchanges)? {
                recorder.write(&exchange)?;
            }
        }
    }
    Ok(())
}

/// Samples into the store and serves the stream, history, themes and layouts until SIGINT or SIGTERM,
/// which also cut a slow start short. SIGHUP is left alone, so `nohup` keeps working.
async fn serve(config: &Config, replay: Option<&Path>, speed: u32) -> Result<()> {
    let stop = shutdown::signals(&[SignalKind::interrupt(), SignalKind::terminate()])?;
    tokio::select! {
        served = sample_and_serve(config, replay, speed) => served,
        signal = stop => {
            tracing::info!("stopping on signal {}", signal.as_raw_value());
            Ok(())
        }
    }
}

/// Samples into the store and serves the stream, history, themes and layouts. Theme and layout files
/// are read from `$XDG_CONFIG_HOME/glurmo`. With `replay`, the samples come from a recording, played
/// `speed` times faster than it was recorded, and the store is a temporary one.
async fn sample_and_serve(config: &Config, replay: Option<&Path>, speed: u32) -> Result<()> {
    let (slurm, store, _scratch) = if let Some(recording) = replay {
        let scratch = tempfile::tempdir()?;
        let slurm =
            Slurm::connect(Source::Replay(Replay::open(recording)?.paced(speed)), None).await?;
        let settings = Settings {
            backfill_days: 0,
            keep_days: None,
            backup: scratch.path().join("backup.sqlite"),
        };
        let store = Store::open(&scratch.path().join("replay.sqlite"), settings)?;
        (slurm, store, Some(scratch))
    } else {
        let slurm = Slurm::connect(Source::live(&config.slurm)?, None).await?;
        let store = open_store(&config.store, &slurm.site().cluster)?;
        (slurm, store, None)
    };
    let hub = Hub::new(slurm.site().clone());
    let dir = glurmo_config::dir()?;
    let (library, _) = watch::channel(Library::load(&dir));
    let router = server::router(hub.clone(), store.history(), library.subscribe());
    tracing::info!(
        "glurmo {} samples {} (Slurm {}) with history in {}",
        env!("CARGO_PKG_VERSION"),
        slurm.site().cluster,
        slurm.site().version,
        store.location()
    );
    let mut sampler = Sampler::new(slurm, config, Some(store), hub);
    let sample = async {
        sampler.run(None).await;
        if replay.is_some() {
            tracing::info!("the replay ran out; serving its last state");
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        () = sample => Ok(()),
        () = library::keep_current(&dir, &library) => Ok(()),
        served = server::serve(config.server.listen, router) => served,
    }
}

/// Opens the store the config names: the TimescaleDB server, or else the SQLite file, by default
/// `$XDG_STATE_HOME/glurmo/<cluster>.sqlite`. A SQLite store's nightly backup goes to
/// `$XDG_DATA_HOME/glurmo` under the same file name.
fn open_store(storage: &Storage, cluster: &str) -> Result<Store> {
    let mut settings = Settings {
        backfill_days: storage.backfill.0,
        keep_days: match storage.keep {
            Keep::Forever => None,
            Keep::Days(days) => Some(days),
        },
        backup: PathBuf::new(),
    };
    if let Some(server) = &storage.timescale {
        return Store::connect(server, settings);
    }
    let path = match &storage.path {
        Some(path) => path.clone(),
        None => glurmo_config::xdg::state_home()?
            .join("glurmo")
            .join(format!("{cluster}.sqlite")),
    };
    let name = path.file_name().context("the store path names no file")?;
    settings.backup = glurmo_config::xdg::data_home()?.join("glurmo").join(name);
    Store::open(&path, settings)
}

/// Samples until `until`, printing each delta on stdout and a summary of the cluster after it on stderr.
async fn stream(
    slurm: Slurm,
    config: &Config,
    store: Option<Store>,
    until: Option<glurmo_model::UnixTime>,
) -> Result<()> {
    let mut cluster = Cluster {
        hides_jobs: slurm.site().hides_jobs(),
        ..Cluster::default()
    };
    let hub = Hub::new(slurm.site().clone());
    let mut deltas = hub.subscribe();
    // The sampler holds the only hub, so the stream closes when sampling stops.
    let mut sampler = Sampler::new(slurm, config, store, hub);
    let sampling = async move { sampler.run(until).await };
    let printing = async {
        loop {
            match deltas.recv().await {
                Ok(delta) => {
                    cluster.apply(&delta);
                    println!("{}", serde_json::to_string(&*delta)?);
                    tracing::info!(
                        "{} at {}: {} events, {} running, {} pending, {} nodes differ from their allocation",
                        delta.seq,
                        logging::local(delta.at),
                        delta.events.len(),
                        cluster.running.len(),
                        cluster.queue.len(),
                        differing_nodes(&cluster)
                    );
                }
                Err(RecvError::Lagged(skipped)) => {
                    tracing::warn!("printing fell {skipped} deltas behind");
                }
                Err(RecvError::Closed) => return Ok::<_, anyhow::Error>(()),
            }
        }
    };
    tokio::join!(sampling, printing).1
}

/// Counts nodes where the cores that visible jobs hold differ from the node's allocated cores.
/// Jobs that start or end between the two calls show up here too.
fn differing_nodes(cluster: &Cluster) -> usize {
    let occupancy = cluster.occupancy();
    cluster
        .nodes
        .iter()
        .filter(|node| {
            let held = occupancy.get(&node.name).map_or(0, |cells| {
                cells
                    .cores
                    .iter()
                    .filter(|owner| matches!(owner, Some(Owner::Attempt(_))))
                    .count()
            });
            u32::try_from(held).ok() != Some(node.cpus_alloc / node.cpus_per_core())
        })
        .count()
}

/// Prints job counts and checks placed cores against each node's allocation on stderr.
fn summarize(sample: &Sample) {
    let count = |state: JobState| sample.jobs.iter().filter(|job| job.state == state).count();
    let pending_tasks: u32 = sample
        .jobs
        .iter()
        .filter(|job| job.state == JobState::Pending)
        .map(|job| job.array.as_ref().map_or(1, |array| array.count))
        .sum();
    tracing::info!(
        "{} running, {} pending ({pending_tasks} tasks), {} completing, {} nodes",
        count(JobState::Running),
        count(JobState::Pending),
        count(JobState::Completing),
        sample.nodes.len()
    );
    let inexact = sample
        .placements
        .iter()
        .filter(|job| !job.placement.is_exact())
        .count();
    if inexact > 0 {
        tracing::warn!("{inexact} placements have cut-off CPU_IDs");
    }
    let mismatches = sample.mismatches();
    tracing::info!(
        "placed cores match the allocation on {} of {} nodes",
        sample.nodes.len() - mismatches.len(),
        sample.nodes.len()
    );
    for mismatch in mismatches {
        tracing::info!(
            "{}: {} placed, {} allocated",
            mismatch.node.0,
            mismatch.placed,
            mismatch.allocated
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tui_takes_a_viewer() {
        let cli = Cli::try_parse_from(["glurmo", "tui", "--me", "otter"]).unwrap();
        let Command::Tui { me, .. } = cli.command else {
            panic!("not tui");
        };
        assert_eq!(me.as_deref(), Some("otter"));
    }

    #[tokio::test]
    async fn a_stream_with_an_end_returns_once_sampling_stops() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/slurm-23.11/quiet.jsonl");
        let slurm = Slurm::connect(Source::Replay(Replay::open(&path).unwrap()), None)
            .await
            .unwrap();
        let until = glurmo_model::UnixTime(slurm.now().0 + 60);
        let streamed = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            stream(slurm, &fixture::zlurm_config(), None, Some(until)),
        )
        .await;
        assert!(
            streamed.is_ok(),
            "stream kept waiting after sampling stopped"
        );
    }
}
