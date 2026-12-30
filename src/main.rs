//! `recon` CLI: `probe`, `scan` and `serve`.

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use kite_x402_recon::chain::ChainClient;
use kite_x402_recon::config::Config;
use kite_x402_recon::model::{format_unix, now_unix};
use kite_x402_recon::server::{router, AppState};
use kite_x402_recon::{
    alerts, capture, chain_from_config, fingerprint, ledger_from_config, lookup, metrics,
    mode_label, model, reconciler_from_config, report,
};
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(
    name = "recon",
    version,
    about = "Read-only x402 settlement reconciliation for Kite"
)]
struct Cli {
    /// Path to recon.toml. When omitted, ./recon.toml is used if it exists.
    #[arg(long, global = true, env = "RECON_CONFIG")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Check chain connectivity and token metadata, then exit.
    Probe {
        #[arg(long)]
        json: bool,
    },
    /// Reconcile one ledger batch against the chain window.
    Scan {
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Which finding classes make the run exit non-zero. Comma-separate to
        /// gate on several at once: `differences,orphans`. `none` reports
        /// everything but stays green.
        #[arg(long, value_enum, value_delimiter = ',', default_value = "differences")]
        fail_on: Vec<FailOn>,
        /// Exit 2 when anything is still pending, not only on differences.
        /// The same as `--fail-on differences,pending`.
        #[arg(long)]
        strict: bool,
        /// Also write the rendered report to this path.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Derive the searched block range from `reconcile.window_minutes` using
        /// the chain's measured block time, instead of a fixed lookback in blocks.
        #[arg(long)]
        align_window: bool,
        /// Audit as of this block instead of the current tip, so a past window
        /// can be replayed with the same range and verdicts.
        #[arg(long)]
        at_block: Option<u64>,
        /// Audit exactly these blocks instead of the trailing window. Both ends
        /// are inclusive and absolute, so a ledger rebuilt with
        /// `capture --from-block … --to-block …` lines up exactly. Give both,
        /// and no more than the tip.
        #[arg(long, conflicts_with_all = ["align_window", "at_block"])]
        from_block: Option<u64>,
        /// Upper end of `--from-block`, inclusive. Given together with it.
        #[arg(long, conflicts_with_all = ["align_window", "at_block"])]
        to_block: Option<u64>,
    },
    /// Write a ledger file from the token transfers a block range contains.
    Capture {
        /// First block, inclusive. Defaults to `to_block - search_lookback_blocks`.
        #[arg(long)]
        from_block: Option<u64>,
        /// Last block, inclusive. Defaults to the current tip.
        #[arg(long)]
        to_block: Option<u64>,
        /// Derive `from_block` from an audit window, using the chain's own block
        /// time instead of a fixed lookback. Conflicts with `--from-block`.
        #[arg(long, conflicts_with = "from_block")]
        window_minutes: Option<u64>,
        /// Only keep transfers paid to this address. Defaults to the configured receiver.
        #[arg(long)]
        receiver: Option<String>,
        /// Most transfers to ask for in one query. A query that comes back full
        /// makes the block range split, so a busy window is read in pieces
        /// instead of being silently truncated. Defaults to `reconcile.max_records`.
        #[arg(long)]
        chunk_limit: Option<usize>,
        /// Continue an interrupted capture from the checkpoint beside `--out`
        /// instead of starting over. Refused when the checkpoint names other
        /// inputs, because one ledger may not mix two questions.
        #[arg(long)]
        resume: bool,
        /// Destination JSONL file (required, so log output stays unattended).
        #[arg(long)]
        out: PathBuf,
    },
    /// Capture the transfers a block range holds, then audit exactly those blocks.
    ///
    /// One command for the shape recovery actually has: read the chain window,
    /// write the ledger that proves it, and judge that same window against that
    /// ledger. The two halves cannot drift apart, because the audited range is
    /// the captured range — not a lookback somebody retyped afterwards.
    Audit {
        /// Backfill the blocks a report says no pass touched: read
        /// `coverage.uncovered_from` / `uncovered_to` from the report and audit
        /// exactly that range, the way a human would retype the two numbers but
        /// without the chance to mistype them. A report that names no gap asks
        /// for nothing (exit 0, nothing read); one that carries a fingerprint no
        /// longer matching its body is refused, because a range edited after the
        /// digest was taken may name blocks that were audited perfectly well.
        #[arg(long, value_name = "FILE", conflicts_with_all = ["from_block", "to_block", "window_minutes"])]
        from_gap: Option<PathBuf>,
        /// First block, inclusive. Defaults to `to_block - search_lookback_blocks`.
        #[arg(long)]
        from_block: Option<u64>,
        /// Last block, inclusive. Defaults to the current tip.
        #[arg(long)]
        to_block: Option<u64>,
        /// Derive `from_block` from an audit window, using the chain's own block
        /// time instead of a fixed lookback. Conflicts with `--from-block`.
        #[arg(long, conflicts_with = "from_block")]
        window_minutes: Option<u64>,
        /// Only keep transfers paid to this address. Defaults to the configured receiver.
        #[arg(long)]
        receiver: Option<String>,
        /// Most transfers to ask for in one query. Defaults to `reconcile.max_records`.
        #[arg(long)]
        chunk_limit: Option<usize>,
        /// Continue an interrupted capture from the checkpoint beside `--ledger`.
        #[arg(long)]
        resume: bool,
        /// Where the captured ledger is written (required).
        #[arg(long)]
        ledger: PathBuf,
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Which finding classes make the run exit non-zero.
        #[arg(long, value_enum, value_delimiter = ',', default_value = "differences")]
        fail_on: Vec<FailOn>,
        /// Exit 2 when anything is still pending, not only on differences.
        #[arg(long)]
        strict: bool,
        /// Also write the rendered report to this path.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Judge one or more settlements by transaction hash, without a window pass.
    ///
    /// Several hashes share one ledger read, one tip resolution and one
    /// reconciler, which is the shape a support queue has: a list of hashes to
    /// answer, not one window to rescan per ticket.
    Inspect {
        /// 0x-prefixed 32-byte transaction hashes, either case. Pass one or more
        /// positionally; a repeated hash is judged once.
        #[arg(required = true)]
        transaction: Vec<String>,
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Judge as of this block instead of the current tip.
        #[arg(long)]
        at_block: Option<u64>,
    },
    /// Name what moved between two saved reports.
    ///
    /// Reads the two documents and nothing else. A record is matched on its
    /// transaction hash (or its ledger id when it has none), and drift means a
    /// settlement fact changed or a record exists on one side only — not that
    /// `confirmations` grew, which happens on every re-run. Exit 0 = no drift,
    /// 1 = drift, 66 = the pair cannot be compared (different chains, one hash
    /// claimed twice, a document without records).
    Diff {
        /// The earlier report, e.g. yesterday's `scan --format json`.
        #[arg(long)]
        before: PathBuf,
        /// The later report.
        #[arg(long)]
        after: PathBuf,
        /// Emit one JSON object instead of lines of text.
        #[arg(long)]
        json: bool,
    },
    /// Serve the read-only HTTP API.
    Serve {
        /// Override server.bind from the config file.
        #[arg(long)]
        bind: Option<String>,
        /// Reconcile on server.refresh_seconds instead of only on request.
        /// Same effect as `server.watch = true` or RECON_WATCH=true.
        #[arg(long)]
        watch: bool,
    },
    /// Check that this install can audit, and name the fix for what cannot.
    ///
    /// Reads the chain, the token metadata, the ledger and the listen address
    /// once; never writes. Exit 0 = healthy, 1 = warnings only, 2 = a check
    /// failed, so a report produced from this config cannot be trusted yet.
    Doctor {
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },
    /// Recompute a report's fingerprint and compare it with the one it carries.
    ///
    /// The recipe is the one the report itself documents: drop the
    /// `fingerprint` member, serialise as sorted compact JSON, SHA-256. Exit 0
    /// when the document is the one that was produced, 1 when its body changed
    /// after the digest was taken, and 66 when the file cannot answer (no
    /// fingerprint member, or not a JSON object). Reads the file only: no
    /// config, no chain, no network.
    Verify {
        /// JSON report written by `scan --format json` — or the copy of one
        /// that arrived from somebody else, which is the point.
        #[arg(long)]
        report: PathBuf,
        /// Emit one JSON object instead of lines of text.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
    Markdown,
    /// RFC 4180 CSV for spreadsheet reconciliation.
    Csv,
}

/// Finding classes `scan --fail-on` accepts. Each maps to a group the report
/// already counts, so the flag only decides what turns red in CI.
#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
enum FailOn {
    /// `mismatched` or `failed`: the ledger and the chain disagree about money.
    Differences,
    /// Chain transfers with no ledger record behind them.
    Orphans,
    /// Records whose transaction the chain could not resolve.
    Unknown,
    /// The same transaction claimed by more than one ledger record.
    Duplicates,
    /// Nothing final yet; exits `2`, like `--strict`.
    Pending,
    /// Every class above.
    Any,
    /// No class: findings are reported, the exit code stays `0`.
    None,
}

impl From<FailOn> for report::FindingClass {
    fn from(value: FailOn) -> Self {
        match value {
            FailOn::Differences => report::FindingClass::Differences,
            FailOn::Orphans => report::FindingClass::Orphans,
            FailOn::Unknown => report::FindingClass::Unknown,
            FailOn::Duplicates => report::FindingClass::Duplicates,
            FailOn::Pending => report::FindingClass::Pending,
            FailOn::Any => report::FindingClass::Any,
            FailOn::None => report::FindingClass::None,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    // Logs go to stderr so `--format json` on stdout stays machine-readable, and
    // they are plain text whenever stderr is not a terminal: a redirected log is
    // read by a person or a CI job, and escape codes only get in the way.
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            tracing::error!("cannot start async runtime: {e}");
            return ExitCode::from(78);
        }
    };
    runtime.block_on(run(cli))
}

async fn run(cli: Cli) -> ExitCode {
    // `verify` reads a file and nothing else. Loading a config or opening a
    // chain here would make a report that came from another machine
    // unverifiable on this one for reasons that have nothing to do with it.
    if let Command::Verify { report, json } = &cli.command {
        return verify_report(report, *json);
    }
    // `diff` is the same shape of work: two documents in, one answer out. A
    // saved report from another machine must compare here without its config.
    if let Command::Diff {
        before,
        after,
        json,
    } = &cli.command
    {
        return diff_files(before, after, *json);
    }
    let path = cli.config.or_else(default_config_path);
    let config = match Config::load(path.as_deref()) {
        Ok(config) => config,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::from(78);
        }
    };
    tracing::info!(
        mode = mode_label(&config),
        chain_id = config.chain.chain_id,
        ledger = %config.ledger.kind.as_str(),
        "configuration loaded"
    );

    let chain = match chain_from_config(&config) {
        Ok(chain) => chain,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::from(78);
        }
    };

    match cli.command {
        Command::Probe { json } => probe(&config, chain.as_ref(), json).await,
        Command::Scan {
            format,
            fail_on,
            strict,
            out,
            align_window,
            at_block,
            from_block,
            to_block,
        } => {
            scan(
                &config,
                chain,
                format,
                gate_from(&fail_on, strict),
                out.as_deref(),
                align_window,
                window_from(at_block, from_block, to_block),
            )
            .await
        }
        Command::Capture {
            from_block,
            to_block,
            window_minutes,
            receiver,
            chunk_limit,
            resume,
            out,
        } => match capture_ledger(
            &config,
            chain.as_ref(),
            from_block,
            to_block,
            window_minutes,
            receiver,
            chunk_limit,
            resume,
            &out,
        )
        .await
        {
            Ok(_) => ExitCode::SUCCESS,
            Err(code) => code,
        },
        Command::Audit {
            from_gap,
            from_block,
            to_block,
            window_minutes,
            receiver,
            chunk_limit,
            resume,
            ledger,
            format,
            fail_on,
            strict,
            out,
        } => {
            audit_settlements(
                &config,
                chain,
                AuditArgs {
                    from_gap,
                    from_block,
                    to_block,
                    window_minutes,
                    receiver,
                    chunk_limit,
                    resume,
                    ledger,
                    format,
                    gate: gate_from(&fail_on, strict),
                    out,
                },
            )
            .await
        }
        Command::Serve { bind, watch } => serve(&config, chain, bind, watch).await,
        Command::Doctor { format } => doctor(&config, chain, format).await,
        Command::Inspect {
            transaction,
            format,
            at_block,
        } => inspect(&config, chain, &transaction, format, at_block).await,
        // Unreachable: `verify` returns above, before a config or a chain exists.
        // Kept as a real call so the arm still means what it says if that
        // early return ever moves.
        Command::Verify { report, json } => verify_report(&report, json),
        Command::Diff {
            before,
            after,
            json,
        } => diff_files(&before, &after, json),
    }
}

async fn probe(config: &Config, chain: &(dyn ChainClient + Send + Sync), json: bool) -> ExitCode {
    let tip = match chain.tip().await {
        Ok(tip) => tip,
        Err(e) => {
            tracing::error!("chain probe failed: {e}");
            return ExitCode::from(69);
        }
    };
    let symbol = chain.token_symbol().await.unwrap_or_else(|e| {
        tracing::warn!("token symbol unavailable: {e}");
        String::from("unknown")
    });
    let decimals = chain
        .token_decimals()
        .await
        .unwrap_or(config.chain.token_decimals);
    // Block time decides how a wall-clock window maps to blocks, so it belongs in
    // the probe: an operator choosing `window_minutes` needs it before the first
    // scan, not after a run reports hundreds of orphans.
    let block_seconds = match capture::average_block_seconds(chain, tip).await {
        Ok(seconds) => Some(seconds),
        Err(e) => {
            tracing::warn!("block time unavailable: {e}");
            None
        }
    };
    let body = if json {
        serde_json::json!({
            "mode": mode_label(config),
            "chain_id": config.chain.chain_id,
            "rpc_url": config.chain.rpc_url,
            "tip": tip,
            "tip_time": format_unix(now_unix()),
            "block_seconds": block_seconds,
            "token_address": config.chain.token_address,
            "token_symbol": symbol,
            "token_decimals": decimals,
            "receiver": config.reconcile.receiver,
            "ledger": config.ledger.kind.as_str(),
        })
        .to_string()
    } else {
        format!(
            "mode={} chain_id={} tip={} block_s={} token={} decimals={} receiver={}\n",
            mode_label(config),
            config.chain.chain_id,
            tip,
            block_seconds
                .map(|seconds| seconds.to_string())
                .unwrap_or_else(|| "-".to_string()),
            if symbol.is_empty() {
                "-"
            } else {
                symbol.as_str()
            },
            decimals,
            config.reconcile.receiver
        )
    };
    match write_stdout(&body) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("cannot write to stdout: {e}");
            ExitCode::from(74)
        }
    }
}

/// How `scan` is told which blocks to judge. The CLI keeps three separate
/// flags because that is what people type, but one value travels: a pass either
/// takes the configured trailing window, anchors at a past tip, or names both
/// ends of the range it wants audited.
#[derive(Clone, Copy, Debug)]
enum WindowArg {
    Trailing,
    AtBlock(u64),
    BlockRange(u64, u64),
    /// Only one end of a range was typed; rejected before any RPC.
    HalfRange,
}

fn window_from(at_block: Option<u64>, from_block: Option<u64>, to_block: Option<u64>) -> WindowArg {
    match (at_block, from_block, to_block) {
        (Some(at), _, _) => WindowArg::AtBlock(at),
        (None, Some(from), Some(to)) => WindowArg::BlockRange(from, to),
        (None, Some(_), None) | (None, None, Some(_)) => WindowArg::HalfRange,
        (None, None, None) => WindowArg::Trailing,
    }
}

/// The evidence a file ledger carries beside it, read before anything is judged.
///
/// `scan` and `serve` read the same file for the same reason: a report saying
/// "no transfer in these blocks" is only true of blocks somebody actually read.
/// So both refuse the same four states, and neither may decide to look later:
/// a capture that stopped before the end of its range (a checkpoint beside the
/// file), a window written for another chain/token/receiver, a file shorter than
/// the window it declares, and a file whose bytes changed after its capture.
///
/// `Ok(None)` is a ledger that makes no claim at all — a gateway ledger, or a
/// file written before the window feature. Nothing to prove is not the same as a
/// false proof, and both commands keep the permissive path for it.
fn capture_preflight(
    config: &Config,
) -> std::result::Result<Option<capture::LedgerWindow>, ExitCode> {
    if config.ledger.kind != kite_x402_recon::config::LedgerKind::File {
        return Ok(None);
    }
    let path = std::path::Path::new(&config.ledger.path);
    // A checkpoint beside the ledger is the capture's own statement that it
    // stopped before the end of its range. The records there are a prefix, not a
    // window: judging them would answer a question about blocks the capture never
    // reached, and `--resume` (not a judgement) is what makes the prefix whole,
    // so it is named in the error rather than guessed at.
    let checkpoint = capture::checkpoint_path(path);
    if checkpoint.exists() {
        tracing::error!(
            path = %path.display(),
            checkpoint = %checkpoint.display(),
            "the capture that wrote this ledger never finished; resume it with `capture \
             --resume --out …`, or capture the window again, before judging it"
        );
        return Err(ExitCode::from(66));
    }
    let window = match capture::read_window(path) {
        Ok(Some(window)) => window,
        Ok(None) => return Ok(None),
        Err(e) => {
            tracing::error!("cannot use the ledger's window: {e}");
            return Err(ExitCode::from(66));
        }
    };
    if !window.describes(
        config.chain.chain_id,
        &config.chain.token_address,
        &config.reconcile.receiver,
    ) {
        tracing::error!(
            path = %capture::window_path(path).display(),
            chain_id = window.chain_id,
            from_block = window.from_block,
            to_block = window.to_block,
            "the ledger's window proves a different chain, token or receiver than this \
             configuration asks about"
        );
        return Err(ExitCode::from(66));
    }
    tracing::info!(
        path = %capture::window_path(path).display(),
        from_block = window.from_block,
        to_block = window.to_block,
        records = window.records,
        "the ledger states the window it proved complete"
    );
    // The sidecar says how many records it wrote. A ledger shorter than that was
    // cut or rewritten after the capture, so the window it still declares is
    // wider than the evidence it carries.
    match capture::count_records(path) {
        Ok(records) if records == window.records => {}
        Ok(records) => {
            tracing::error!(
                path = %path.display(),
                declared = window.records,
                actual = records,
                "the ledger holds fewer records than its window declares, so the capture did not \
                 finish into this file"
            );
            return Err(ExitCode::from(66));
        }
        Err(e) => {
            tracing::error!("cannot use the ledger's window: {e}");
            return Err(ExitCode::from(66));
        }
    }
    // The count says how many records there were; the digest says which file they
    // were. A ledger edited after its capture keeps the count while the window it
    // still declares covers blocks the file no longer holds.
    match capture::ledger_matches(path, &window) {
        Ok(true) => {}
        Ok(false) => {
            tracing::error!(
                path = %path.display(),
                window = %capture::window_path(path).display(),
                "the ledger is not the file its window was written for: the bytes changed after \
                 the capture, so the declared window {from_block}..={to_block} no longer speaks \
                 for what this file holds",
                from_block = window.from_block,
                to_block = window.to_block
            );
            return Err(ExitCode::from(66));
        }
        Err(e) => {
            tracing::error!("cannot use the ledger's window: {e}");
            return Err(ExitCode::from(66));
        }
    }
    Ok(Some(window))
}

async fn scan(
    config: &Config,
    chain: std::sync::Arc<dyn ChainClient + Send + Sync>,
    format: OutputFormat,
    gate: report::Gate,
    out: Option<&std::path::Path>,
    align_window: bool,
    window: WindowArg,
) -> ExitCode {
    let ledger = match ledger_from_config(config) {
        Ok(ledger) => ledger,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::from(78);
        }
    };
    let mut reconciler = reconciler_from_config(config, chain.clone());
    if align_window && !config.reconcile.align_window {
        // Alignment is on by default via config; the flag still forces it for a
        // single run, because an operator passing it means what it says.
        reconciler = reconciler.with_alignment(true);
    }
    // A captured ledger carries the window it proved complete. Read it before
    // any range resolution, so a wider search window is refused with the sidecar
    // as evidence instead of being printed as if those blocks had been watched.
    // The same preflight runs in `serve`, because a guard only one reader applies
    // is a guard the other readers launder.
    match capture_preflight(config) {
        Ok(Some(window)) => {
            reconciler = reconciler.with_proven_window(kite_x402_recon::model::ProvenWindow {
                from_block: window.from_block,
                to_block: window.to_block,
                records: window.records as u64,
            });
        }
        Ok(None) => {}
        Err(code) => return code,
    }
    match window {
        WindowArg::BlockRange(from, to) => {
            if from < 1 || from > to {
                tracing::error!(
                    from_block = from,
                    to_block = to,
                    "--from-block must be 1..=--to-block"
                );
                return ExitCode::from(78);
            }
            let tip = match chain.tip().await {
                Ok(tip) => tip,
                Err(e) => {
                    tracing::error!("cannot verify --to-block against the chain: {e}");
                    return ExitCode::from(69);
                }
            };
            if to > tip {
                tracing::error!(to_block = to, tip, "--to-block is ahead of the chain tip");
                return ExitCode::from(78);
            }
            reconciler = reconciler.with_block_range(from, to);
        }
        WindowArg::HalfRange => {
            // Half a range would silently fall back to a trailing window the
            // caller did not ask for, and then the report would name blocks
            // nobody chose.
            tracing::error!(
                "--from-block and --to-block must be given together: an explicit range names both ends"
            );
            return ExitCode::from(78);
        }
        WindowArg::Trailing | WindowArg::AtBlock(_) => {}
    }
    if let WindowArg::AtBlock(block) = window {
        if block == 0 {
            tracing::error!("--at-block must be at least 1");
            return ExitCode::from(78);
        }
        let tip = match chain.tip().await {
            Ok(tip) => tip,
            Err(e) => {
                tracing::error!("cannot verify --at-block against the chain: {e}");
                return ExitCode::from(69);
            }
        };
        if block > tip {
            tracing::error!(
                at_block = block,
                tip,
                "--at-block is ahead of the chain tip"
            );
            return ExitCode::from(78);
        }
        reconciler = reconciler.with_anchor_tip(block);
    }
    judge(reconciler, ledger, format, gate, out).await
}

/// Render, write and gate one report — the part of a run that is the same
/// whether the ledger came from a file `scan` read or one `audit` just captured.
async fn judge(
    reconciler: kite_x402_recon::reconcile::Reconciler,
    ledger: std::sync::Arc<dyn kite_x402_recon::ledger::LedgerSource + Send + Sync>,
    format: OutputFormat,
    gate: report::Gate,
    out: Option<&std::path::Path>,
) -> ExitCode {
    let result = reconciler.report(&*ledger, now_unix()).await;
    let report = match result {
        Ok(report) => report,
        Err(e) => {
            // A ledger that cannot speak for the window is not an RPC failure:
            // the run was never provable from this evidence, so the exit code
            // says "cannot prove" (66) rather than "chain hiccup" (69).
            let code = if matches!(
                e,
                kite_x402_recon::error::ReconError::WindowNotProven { .. }
            ) {
                66
            } else {
                69
            };
            tracing::error!(exit_code = code, "reconciliation failed: {e}");
            return ExitCode::from(code);
        }
    };
    let rendered = match format {
        OutputFormat::Text => report::to_text(&report),
        OutputFormat::Markdown => report::to_markdown(&report),
        OutputFormat::Csv => report::to_csv(&report),
        OutputFormat::Json => match report::to_json(&report) {
            Ok(text) => text,
            Err(e) => {
                tracing::error!("cannot serialise report: {e}");
                return ExitCode::from(70);
            }
        },
    };
    if let Some(path) = out {
        if let Err(e) = std::fs::write(path, &rendered) {
            tracing::error!("cannot write {}: {e}", path.display());
            return ExitCode::from(73);
        }
        tracing::info!(path = %path.display(), "report written");
    }
    if let Err(e) = write_stdout(&format!("{}\n", rendered.trim_end_matches('\n'))) {
        tracing::error!("cannot write to stdout: {e}");
        return ExitCode::from(74);
    }
    let code = report::exit_code(&report, gate);
    tracing::info!(
        total = report.summary.total,
        matched = report.summary.matched,
        pending = report.summary.pending,
        mismatched = report.summary.mismatched,
        failed = report.summary.failed,
        orphans = report.summary.orphans,
        exit_code = code,
        "scan finished"
    );
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// `recon audit`: the flags mirror `capture` plus the report's own, so one
/// command reads like the two it replaces.
struct AuditArgs {
    from_gap: Option<PathBuf>,
    from_block: Option<u64>,
    to_block: Option<u64>,
    window_minutes: Option<u64>,
    receiver: Option<String>,
    chunk_limit: Option<usize>,
    resume: bool,
    ledger: PathBuf,
    format: OutputFormat,
    gate: report::Gate,
    out: Option<PathBuf>,
}

/// Capture a block range and judge that ledger against the very blocks it was
/// read from.
///
/// `capture` followed by `scan --from-block … --to-block …` already lines up,
/// but only while the operator retypes the same two numbers and remembers to
/// point the scan at the file. This is the one-command form of that pair: the
/// range is resolved once, the ledger written from it is the ledger judged, and
/// a capture that could not be proven complete stops the run before any report
/// exists.
async fn audit_settlements(
    config: &Config,
    chain: std::sync::Arc<dyn ChainClient + Send + Sync>,
    args: AuditArgs,
) -> ExitCode {
    let (from_block, to_block) = match args.from_gap.as_deref() {
        None => (args.from_block, args.to_block),
        Some(path) => match gap_window(path) {
            Ok(Some((from, to))) => {
                tracing::info!(
                    report = %path.display(),
                    uncovered_from = from,
                    uncovered_to = to,
                    uncovered_blocks = to - from + 1,
                    "auditing the blocks that report says no pass touched"
                );
                (Some(from), Some(to))
            }
            Ok(None) => {
                let line = format!("gap=none report={}\n", path.display());
                return match write_stdout(&line) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        tracing::error!("cannot write to stdout: {e}");
                        ExitCode::from(74)
                    }
                };
            }
            Err(code) => return ExitCode::from(code),
        },
    };
    let window = match capture_window(
        config,
        chain.as_ref(),
        from_block,
        to_block,
        args.window_minutes,
    )
    .await
    {
        Ok(window) => window,
        Err(code) => return code,
    };
    let captured = match capture_ledger_records(
        config,
        chain.as_ref(),
        &window,
        args.receiver,
        args.chunk_limit,
        args.resume,
        &args.ledger,
    )
    .await
    {
        Ok(captured) => captured,
        Err(code) => return code,
    };
    let records = captured.records;
    // A report in a machine format is the whole of stdout: `audit --format csv >
    // ledger.csv` has to start with the header, and `audit --format json | jq`
    // has to parse. The text format is read by a person, who benefits from the
    // line saying what was captured — and the same facts are on stderr either
    // way, so nothing is lost by leaving stdout to the report.
    if args.format == OutputFormat::Text {
        let line = capture_summary_line(config, &window, &captured, &args.ledger);
        if let Err(e) = write_stdout(&line) {
            tracing::error!("cannot write to stdout: {e}");
            return ExitCode::from(74);
        }
    }
    let path = args.ledger.to_string_lossy().to_string();
    let ledger = match kite_x402_recon::ledger::build(
        kite_x402_recon::config::LedgerKind::File,
        &path,
        "",
        None,
        config.reconcile.max_records,
    ) {
        Ok(ledger) => std::sync::Arc::from(ledger),
        Err(e) => {
            tracing::error!("cannot read the captured ledger: {e}");
            return ExitCode::from(78);
        }
    };
    // `with_block_range` clamps the lower end to block 1, the same rule `scan
    // --from-block` enforces, while capture may legitimately start at block 0
    // when the lookback is wider than the tip. Block 0 holds no transfers, so
    // the judged range still covers every block the capture could have read.
    let reconciler = reconciler_from_config(config, chain)
        .with_block_range(window.from_block.max(1), window.to_block);
    tracing::info!(
        from_block = window.from_block,
        to_block = window.to_block,
        records,
        "auditing the window just captured"
    );
    judge(
        reconciler,
        ledger,
        args.format,
        args.gate,
        args.out.as_deref(),
    )
    .await
}

/// Read the block range a report says no pass touched.
///
/// `serve --watch` writes `coverage` when two passes did not touch, naming the
/// blocks between them. Those are exactly the two numbers
/// `audit --from-block … --to-block …` wants, and this reads them out of the
/// report instead of asking a human to retype them — the mistake `audit` was
/// built to end, one step earlier in the chain.
///
/// A report that carries a fingerprint is checked against its own body first:
/// a range edited after the digest was taken may name blocks that were audited
/// perfectly well, and spending an `eth_getLogs` read on that claim is worse than
/// stopping here. A report without a digest is still read — reports written
/// before the fingerprint existed are common, and the operator already chose the
/// file.
fn gap_window(path: &std::path::Path) -> std::result::Result<Option<(u64, u64)>, u8> {
    let body = match std::fs::read_to_string(path) {
        Ok(body) => body,
        Err(e) => {
            tracing::error!("cannot read {}: {e}", path.display());
            return Err(74);
        }
    };
    let value: serde_json::Value = match serde_json::from_str(&body) {
        Ok(value) => value,
        Err(e) => {
            tracing::error!("{} is not a JSON report: {e}", path.display());
            return Err(66);
        }
    };
    if !value.is_object() {
        tracing::error!("{} is not one JSON object", path.display());
        return Err(66);
    }
    let verification = match kite_x402_recon::fingerprint::verify_document(&value) {
        Ok(verification) => verification,
        Err(e) => {
            tracing::error!("cannot verify {}: {e}", path.display());
            return Err(66);
        }
    };
    if verification.claims_a_digest() && !verification.matches() {
        tracing::error!(
            claimed = %verification.claimed.unwrap_or_default(),
            recomputed = %verification.recomputed,
            "{} no longer matches its fingerprint; refusing to backfill a range that may have been edited",
            path.display()
        );
        return Err(1);
    }
    let Some(coverage) = value.get("coverage") else {
        return Ok(None);
    };
    let uncovered_from = coverage
        .get("uncovered_from")
        .and_then(serde_json::Value::as_u64);
    let uncovered_to = coverage
        .get("uncovered_to")
        .and_then(serde_json::Value::as_u64);
    let (Some(from), Some(to)) = (uncovered_from, uncovered_to) else {
        tracing::error!(
            "{} has a coverage member without block numbers in uncovered_from/uncovered_to",
            path.display()
        );
        return Err(66);
    };
    if from > to {
        tracing::error!(
            "{} names an empty or inverted gap ({from}..{to}); nothing can be audited",
            path.display()
        );
        return Err(66);
    }
    Ok(Some((from, to)))
}

/// The exit gate a run asked for: `--fail-on` classes, plus `pending` when
/// `--strict` is passed. Both accepting styles keeps old scripts working while
/// the class list is the documented way.
fn gate_from(classes: &[FailOn], strict: bool) -> report::Gate {
    let selected: Vec<report::FindingClass> = classes.iter().copied().map(Into::into).collect();
    let gate = report::Gate::from_classes(&selected);
    if strict {
        gate.with_pending()
    } else {
        gate
    }
}

/// `recon capture`: write a ledger file from token transfers in a block range.
///
/// This is the recovery path: when the gateway's ledger is missing and the
/// chain is the only witness, capture what the chain already settled, then scan
/// it like any other batch.
///
/// A range too large for one `eth_getLogs` answer is read in pieces, and each
/// finished piece is appended before the next is requested. A capture that dies
/// half way therefore leaves a ledger with a checkpoint beside it, and
/// `--resume` continues from the first block not yet read instead of starting
/// over — or worse, writing a file that looks complete and is not.
/// The block range a capture reads, resolved once so `audit` can judge exactly
/// the blocks `capture` wrote instead of re-deriving them on its own.
struct CaptureWindow {
    from_block: u64,
    to_block: u64,
    note: String,
}

/// Resolve which blocks a capture covers: an explicit range, a wall-clock
/// window measured on this chain, or the configured trailing lookback. Every
/// caller that needs the range and the run that reads it share this one answer,
/// so the two cannot disagree about which blocks were audited.
async fn capture_window(
    config: &Config,
    chain: &(dyn ChainClient + Send + Sync),
    from_block: Option<u64>,
    to_block: Option<u64>,
    window_minutes: Option<u64>,
) -> std::result::Result<CaptureWindow, ExitCode> {
    let tip = match chain.tip().await {
        Ok(tip) => tip,
        Err(e) => {
            tracing::error!("chain probe failed: {e}");
            return Err(ExitCode::from(69));
        }
    };
    let to_block = to_block.unwrap_or(tip);
    // A range that ends above the head reads empty: `eth_getLogs` answers no
    // logs for blocks that do not exist yet, so a capture over it would produce
    // a ledger that looks complete and proves nothing. Wait for the tip to reach
    // the range instead — `scan --to-block` has refused this case since P3-2.
    if to_block > tip {
        tracing::error!(
            to_block,
            tip,
            "to_block is above the chain tip: a range above the head reads empty, so it cannot be proven complete"
        );
        return Err(ExitCode::from(78));
    }
    let lookback = config.reconcile.search_lookback_blocks.max(1);
    let mut note = String::new();
    let from_block = match (from_block, window_minutes) {
        (Some(_), Some(_)) => {
            tracing::error!("--from-block and --window-minutes are mutually exclusive");
            return Err(ExitCode::from(78));
        }
        (Some(from), None) => from,
        (None, None) => to_block.saturating_sub(lookback),
        (None, Some(minutes)) => {
            // Measure the chain's own block time instead of assuming one, so a
            // 60-minute audit window maps to the right number of blocks on any
            // chain. The helper floors a sub-second average and the block count
            // is rounded up, so the range can only be wider — over-capturing is
            // the safe direction for an audit.
            let avg_seconds = match capture::average_block_seconds(chain, to_block).await {
                Ok(seconds) => seconds,
                Err(e) => {
                    tracing::error!("cannot estimate block time: {e}");
                    return Err(ExitCode::from(69));
                }
            };
            let blocks = capture::blocks_for_window(minutes, avg_seconds);
            note = format!("window={minutes}m avg_block_s={avg_seconds} ");
            if blocks < config.reconcile.search_lookback_blocks {
                tracing::warn!(
                    captured_blocks = %blocks,
                    search_lookback_blocks = config.reconcile.search_lookback_blocks,
                    "capture covers fewer blocks than the configured fixed lookback; scan searches that range and will report transfers outside the captured range as orphans — alignment (the default) removes this mismatch, or set RECON_LOOKBACK_BLOCKS to the captured block count"
                );
            }
            to_block.saturating_sub(blocks)
        }
    };
    if from_block > to_block {
        tracing::error!("from_block {from_block} is above to_block {to_block}");
        return Err(ExitCode::from(78));
    }
    Ok(CaptureWindow {
        from_block,
        to_block,
        note,
    })
}

/// What `capture` prints when it is done: one line naming the mode, the blocks,
/// the receiver and the file, so a shell can `grep` it without reading a report.
fn capture_summary_line(
    config: &Config,
    window: &CaptureWindow,
    captured: &CapturedLedger,
    out: &std::path::Path,
) -> String {
    format!(
        "mode={} chain_id={} blocks={}..{} {}receiver={} records={} out={}\n",
        mode_label(config),
        config.chain.chain_id,
        window.from_block,
        window.to_block,
        window.note,
        captured.receiver,
        captured.records,
        out.display()
    )
}

#[allow(clippy::too_many_arguments)]
async fn capture_ledger(
    config: &Config,
    chain: &(dyn ChainClient + Send + Sync),
    from_block: Option<u64>,
    to_block: Option<u64>,
    window_minutes: Option<u64>,
    receiver: Option<String>,
    chunk_limit: Option<usize>,
    resume: bool,
    out: &std::path::Path,
) -> std::result::Result<u64, ExitCode> {
    let window = match capture_window(config, chain, from_block, to_block, window_minutes).await {
        Ok(window) => window,
        Err(code) => return Err(code),
    };
    let captured =
        capture_ledger_records(config, chain, &window, receiver, chunk_limit, resume, out).await?;
    // `capture` reports on stdout because the ledger is its only product. The
    // line lives here, not in `capture_ledger_records`, because the same capture
    // work also feeds `audit`, which decides for itself what its stdout carries.
    let line = capture_summary_line(config, &window, &captured, out);
    match write_stdout(&line) {
        Ok(()) => Ok(captured.records),
        Err(e) => {
            tracing::error!("cannot write to stdout: {e}");
            Err(ExitCode::from(74))
        }
    }
}

/// What a finished capture leaves behind, for a caller that wants to say so on
/// stdout. `audit` runs the same capture and says nothing: its stdout is the
/// report it was asked to produce.
struct CapturedLedger {
    records: u64,
    /// The receiver the records were read for, already resolved against the
    /// configuration, so the caller's summary cannot disagree with the file.
    receiver: String,
}

/// Read one already-resolved window into a ledger. Taking the window instead of
/// three loose options is what lets `audit` capture and judge the same blocks
/// without resolving them twice — and therefore without a second chance to
/// disagree with itself.
async fn capture_ledger_records(
    config: &Config,
    chain: &(dyn ChainClient + Send + Sync),
    window: &CaptureWindow,
    receiver: Option<String>,
    chunk_limit: Option<usize>,
    resume: bool,
    out: &std::path::Path,
) -> std::result::Result<CapturedLedger, ExitCode> {
    let from_block = window.from_block;
    let to_block = window.to_block;
    let receiver = receiver.unwrap_or_else(|| config.reconcile.receiver.clone());
    if let Err(e) = kite_x402_recon::config::validate_address("receiver", &receiver) {
        tracing::error!("{e}");
        return Err(ExitCode::from(78));
    }
    if config.chain.token_address.trim().is_empty() {
        tracing::error!("chain.token_address is empty; capture only reads token transfers");
        return Err(ExitCode::from(78));
    }

    let limit = chunk_limit.unwrap_or(config.reconcile.max_records).max(1);
    if limit < 2 {
        // A one-record page is full for every block that holds a transfer, so no
        // range can ever be proven complete. Refuse the configuration instead of
        // spending the run to reach the same conclusion on the chain.
        tracing::error!("--chunk-limit {limit} cannot judge completeness; use at least 2");
        return Err(ExitCode::from(78));
    }
    // One writer per ledger. Nothing below this line is safe to run twice against
    // one path: the fresh branch replaces the file and its sidecars, the resume
    // branch appends to it, and both advance a checkpoint whose digest describes
    // their own bytes as if they were the only writer.
    let _lock = match LedgerLock::acquire(out) {
        Ok(lock) => lock,
        Err(e) => {
            tracing::error!("cannot capture: {e}");
            return Err(ExitCode::from(73));
        }
    };
    let checkpoint_path = capture::checkpoint_path(out);
    let plan = capture::CapturePlan {
        token: config.chain.token_address.clone(),
        receiver: receiver.clone(),
        from_block,
        to_block,
        limit,
        start_block: from_block,
    };
    let mut checkpoint = if resume {
        let checkpoint = match read_checkpoint(&checkpoint_path) {
            Ok(checkpoint) => checkpoint,
            Err(e) => {
                tracing::error!("cannot resume: {e}");
                return Err(ExitCode::from(78));
            }
        };
        if let Some(reason) = checkpoint.conflict_with(&plan, config.chain.chain_id) {
            tracing::error!("cannot resume: {reason}");
            return Err(ExitCode::from(78));
        }
        checkpoint
    } else {
        // A fresh capture owns the output file, so a leftover checkpoint from an
        // abandoned run describes a file this run is about to replace.
        match std::fs::remove_file(&checkpoint_path) {
            Ok(()) => tracing::warn!(
                path = %checkpoint_path.display(),
                "discarded a checkpoint left by an earlier capture; not resuming it"
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                tracing::error!("cannot clear {}: {e}", checkpoint_path.display());
                return Err(ExitCode::from(73));
            }
        }
        // The window describes the file this run is about to replace. Leaving it
        // would let a narrower new ledger inherit an older, wider claim.
        let stale_window = capture::window_path(out);
        match std::fs::remove_file(&stale_window) {
            Ok(()) => tracing::warn!(
                path = %stale_window.display(),
                "discarded the window of an earlier capture; the new ledger states its own"
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                tracing::error!("cannot clear {}: {e}", stale_window.display());
                return Err(ExitCode::from(73));
            }
        }
        capture::CaptureCheckpoint::new(&plan, config.chain.chain_id)
    };
    let existing_ids = if resume {
        // Prove the file before touching it. A resume that shortens first and
        // checks second rewrites the very file it goes on to refuse, so the
        // operator is left with a different file than the one that was rejected.
        let bytes = match std::fs::read(out) {
            Ok(bytes) => bytes,
            Err(e) => {
                tracing::error!(
                    "cannot resume: no partial ledger at {} ({e})",
                    out.display()
                );
                return Err(ExitCode::from(78));
            }
        };
        // The count says how many records the prefix holds, not which bytes they
        // were. Continuing over a rewritten prefix would let this run finish and
        // then write a window certifying bytes it never read.
        if !capture::is_usable_digest(&checkpoint.ledger_digest) {
            tracing::error!(
                "cannot resume: {} does not name the bytes it wrote, so the prefix cannot be proven; \
                 start a new output file",
                checkpoint_path.display()
            );
            return Err(ExitCode::from(78));
        }
        // A capture killed mid-write leaves a line without its newline. Those
        // bytes are not part of what the checkpoint describes, so the file up to
        // the last newline is the prefix to prove; if that does not match either,
        // the prefix itself was rewritten.
        let proven = if fingerprint::sha256_hex(&bytes) == checkpoint.ledger_digest {
            bytes.len()
        } else {
            let cut = bytes
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map_or(0, |index| index + 1);
            if cut > 0 && fingerprint::sha256_hex(&bytes[..cut]) == checkpoint.ledger_digest {
                cut
            } else {
                tracing::error!(
                    "cannot resume: {} is not the file this capture wrote (checkpoint {}, file {}); \
                     the prefix changed after the checkpoint, so re-capture the window or start a new output file",
                    out.display(),
                    checkpoint.ledger_digest,
                    fingerprint::sha256_hex(&bytes)
                );
                return Err(ExitCode::from(78));
            }
        };
        let ids = match parse_records(out, &bytes[..proven]) {
            Ok(ids) => ids,
            Err(e) => {
                tracing::error!("cannot resume: {e}");
                return Err(ExitCode::from(78));
            }
        };
        if ids.len() != checkpoint.records {
            tracing::error!(
                "cannot resume: {} holds {} records but the checkpoint names {}",
                out.display(),
                ids.len(),
                checkpoint.records
            );
            return Err(ExitCode::from(78));
        }
        if proven < bytes.len() {
            // Only now, with the prefix proven and counted, may the file be cut
            // back to it: the half-written tail cannot be continued, and a resume
            // that refuses must leave the file exactly as it found it.
            let shorten = std::fs::OpenOptions::new()
                .write(true)
                .open(out)
                .and_then(|file| file.set_len(proven as u64));
            if let Err(e) = shorten {
                tracing::error!("cannot shorten {}: {e}", out.display());
                return Err(ExitCode::from(70));
            }
            tracing::warn!(
                path = %out.display(),
                dropped_bytes = bytes.len() - proven,
                "dropped the half-written last line of the partial ledger"
            );
        }
        ids
    } else {
        match std::fs::write(out, b"") {
            Ok(()) => Vec::new(),
            Err(e) => {
                tracing::error!("cannot write {}: {e}", out.display());
                return Err(ExitCode::from(73));
            }
        }
    };
    if checkpoint.is_complete() {
        tracing::warn!(
            blocks = format!("{from_block}..{to_block}"),
            "the checkpoint says every block was read; nothing to resume"
        );
    }

    let plan = capture::CapturePlan {
        start_block: checkpoint.next_block,
        ..plan
    };
    let mut pool = capture::IdPool::with_existing(existing_ids);
    let mut file = match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out)
    {
        Ok(file) => file,
        Err(e) => {
            tracing::error!("cannot write {}: {e}", out.display());
            return Err(ExitCode::from(73));
        }
    };
    let observed_at = format_unix(now_unix());
    let chain_id = config.chain.chain_id;
    let token = config.chain.token_address.clone();
    let decimals = config.chain.token_decimals;
    let mut store = |from: u64, to: u64, transfers: &[kite_x402_recon::chain::Transfer]| {
        let records = pool.records(transfers, &observed_at, chain_id, &token, decimals);
        let jsonl = capture::to_jsonl(&records)?;
        file.write_all(jsonl.as_bytes())?;
        file.flush()?;
        // A checkpoint that runs ahead of the bytes it claims would let a resume
        // skip a chunk that never reached the file.
        file.sync_data()?;
        checkpoint.next_block = to.saturating_add(1);
        checkpoint.records += records.len();
        // The checkpoint has to name the bytes it describes, not only count them:
        // a resume compares this digest against the file before it appends, so a
        // prefix rewritten in place cannot be continued and then certified by the
        // window this run writes at the end.
        checkpoint.ledger_digest = capture::ledger_digest(out)?;
        write_checkpoint(&checkpoint_path, &checkpoint)?;
        tracing::debug!(
            from_block = from,
            to_block = to,
            records = records.len(),
            "stored a captured chunk"
        );
        Ok(())
    };
    let stats = match capture::capture_range(chain, &plan, &mut store).await {
        Ok(stats) => stats,
        Err(capture::CaptureError::Chain(e)) => {
            tracing::error!("cannot read transfers: {e}");
            tracing::warn!(
                next_block = checkpoint.next_block,
                "capture stopped early; its checkpoint is kept, so `--resume` continues from here"
            );
            return Err(ExitCode::from(69));
        }
        Err(capture::CaptureError::Store(e)) => {
            tracing::error!("cannot store captured ledger: {e}");
            tracing::warn!(
                next_block = checkpoint.next_block,
                "capture stopped early; its checkpoint is kept, so `--resume` continues from here"
            );
            return Err(ExitCode::from(
                if matches!(e, kite_x402_recon::error::ReconError::Json(_)) {
                    70
                } else {
                    73
                },
            ));
        }
        Err(e @ capture::CaptureError::Saturated { .. }) => {
            tracing::error!("capture cannot be complete: {e}");
            return Err(ExitCode::from(66));
        }
    };

    // State what this file can speak for, beside it. The ledger alone cannot:
    // its records name where they landed, not which blocks were read, so a
    // judge with a wider window would call the rest clean. The window is written
    // *before* the checkpoint is removed, because the checkpoint is the only
    // thing that says the range was read to the end: deleting it first leaves a
    // kill between the two steps with a complete ledger that `--resume` cannot
    // continue (no checkpoint) and no reader can prove (no window), so the whole
    // range would have to be re-captured. In this order a kill leaves either a
    // checkpoint a resume can finish from, or a window and a checkpoint that a
    // resume simply clears.
    let proven = capture::LedgerWindow::new(&plan, config.chain.chain_id, checkpoint.records);
    if let Err(e) = capture::write_window(out, &proven) {
        tracing::error!("cannot write {}: {e}", capture::window_path(out).display());
        tracing::warn!(
            path = %checkpoint_path.display(),
            "the checkpoint is kept; `capture --resume` writes the window once that path is writable"
        );
        return Err(ExitCode::from(73));
    }
    // The range is read end to end and the window says so; only now has the
    // checkpoint nothing left to prove.
    match std::fs::remove_file(&checkpoint_path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!("cannot remove {}: {e}", checkpoint_path.display()),
    }
    tracing::info!(
        records = checkpoint.records,
        queries = stats.queries,
        splits = stats.splits,
        path = %out.display(),
        from_block,
        to_block,
        // A resumed run only read from here on; without it the query count looks
        // like it covered the whole window.
        start_block = plan.start_block,
        receiver = %receiver,
        "ledger captured"
    );
    Ok(CapturedLedger {
        records: checkpoint.records as u64,
        receiver,
    })
}

/// Reads the checkpoint beside a capture's output file.
fn read_checkpoint(
    path: &std::path::Path,
) -> std::result::Result<capture::CaptureCheckpoint, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("no checkpoint at {} ({e})", path.display()))?;
    let checkpoint: capture::CaptureCheckpoint = serde_json::from_str(&text)
        .map_err(|e| format!("{} is not a capture checkpoint ({e})", path.display()))?;
    if checkpoint.version != capture::CHECKPOINT_VERSION {
        return Err(format!(
            "{} was written by checkpoint version {}; this build reads version {}",
            path.display(),
            checkpoint.version,
            capture::CHECKPOINT_VERSION
        ));
    }
    Ok(checkpoint)
}

/// Writes the checkpoint so a crash leaves either the old one or the new one.
fn write_checkpoint(
    path: &std::path::Path,
    checkpoint: &capture::CaptureCheckpoint,
) -> std::io::Result<()> {
    let text = serde_json::to_string(checkpoint)?;
    let mut temporary = path.as_os_str().to_os_string();
    temporary.push(".tmp");
    let temporary = std::path::PathBuf::from(temporary);
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
}

/// Prepares a partial ledger for appending: drops a half-written last line and
/// returns the ids already present, so resumed chunks cannot collide with them.
/// Holds `<ledger>.lock` for as long as the capture that created it runs.
///
/// Two captures pointed at one path interleave records from two questions and
/// counters that describe neither, and the window written at the end certifies
/// the mixture. Creating the lock file with `create_new` is atomic, and the guard
/// removes it on every return path — a `66`, a refused resume, a write failure —
/// so a capture that stops early never locks the next one out.
struct LedgerLock {
    path: PathBuf,
}

impl LedgerLock {
    fn acquire(out: &std::path::Path) -> std::result::Result<Self, String> {
        let path = capture::lock_path(out);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                // A hint for the operator reading the message, not a liveness
                // check: a pid can be reused, and the lock file is what decides.
                let _ = writeln!(file, "pid {}", std::process::id());
                Ok(Self { path })
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let held = std::fs::read_to_string(&path).unwrap_or_default();
                let held = held.trim();
                let held = if held.is_empty() {
                    String::new()
                } else {
                    format!(", {held}")
                };
                Err(format!(
                    "{} is locked by another capture ({}{held}); remove that file only if no `recon capture` is running",
                    out.display(),
                    path.display()
                ))
            }
            Err(e) => Err(format!("cannot create {} ({e})", path.display())),
        }
    }
}

impl Drop for LedgerLock {
    fn drop(&mut self) {
        // Best effort: a lock left behind blocks the next run, but failing here
        // would report the capture's real outcome as this cleanup's error.
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The ids a partial ledger holds, in file order.
///
/// Pure: it reads `bytes` and nothing else, so the caller can prove those are the
/// bytes the checkpoint describes before the file is written to. A half-written
/// last line is the caller's to trim; here every byte belongs to a record.
fn parse_records(out: &std::path::Path, bytes: &[u8]) -> std::result::Result<Vec<String>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8", out.display()))?;
    let mut ids = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let record: serde_json::Value = serde_json::from_str(line)
            .map_err(|e| format!("{} line {} is not a record ({e})", out.display(), index + 1))?;
        let id = record
            .get("id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| format!("{} line {} has no id", out.display(), index + 1))?;
        ids.push(id.to_string());
    }
    Ok(ids)
}

/// `recon inspect`: the narrow question an operator asks holding a support
/// ticket — "what happened to this transaction?" — instead of a window pass that
/// also scans for orphans and re-evaluates every other record.
///
/// Several hashes are answered in one pass: the ledger is read once, the tip is
/// resolved once and one reconciler judges all of them, so a support queue does
/// not pay per-ticket setup. One hash keeps the single-answer output byte for
/// byte; more than one is labelled per record so blocks cannot be confused.
///
/// Exit codes differ from `scan` on purpose: one record has no gate to select,
/// so the verdict itself decides. A verdict that is still undecided (`pending`
/// or `unknown`) exits `2` and never `1`, because "not yet" must not read as
/// "the money is wrong". With several hashes the worst answer wins: a money
/// difference outranks an undecided one, and a hash the ledger never heard of
/// outranks both, since it cannot be judged at all.
async fn inspect(
    config: &Config,
    chain: std::sync::Arc<dyn ChainClient + Send + Sync>,
    transactions: &[String],
    format: OutputFormat,
    at_block: Option<u64>,
) -> ExitCode {
    let mut hashes: Vec<String> = Vec::with_capacity(transactions.len());
    for transaction in transactions {
        let Some(tx) = lookup::normalize_transaction(transaction) else {
            tracing::error!(
                "inspect needs a 0x-prefixed 32-byte transaction hash, got {transaction:?}"
            );
            return ExitCode::from(78);
        };
        // A ticket queue repeats a hash; judging it twice only doubles the RPC.
        if !hashes.contains(&tx) {
            hashes.push(tx);
        }
    }
    let ledger = match ledger_from_config(config) {
        Ok(ledger) => ledger,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::from(78);
        }
    };
    let records = match ledger.fetch().await {
        Ok(records) => records,
        Err(e) => {
            tracing::error!("cannot read ledger: {e}");
            return ExitCode::from(69);
        }
    };

    let mut reconciler = reconciler_from_config(config, chain.clone());
    if let Some(block) = at_block {
        if block == 0 {
            tracing::error!("--at-block must be at least 1");
            return ExitCode::from(78);
        }
        let tip = match chain.tip().await {
            Ok(tip) => tip,
            Err(e) => {
                tracing::error!("cannot verify --at-block against the chain: {e}");
                return ExitCode::from(69);
            }
        };
        if block > tip {
            tracing::error!(
                at_block = block,
                tip,
                "--at-block is ahead of the chain tip"
            );
            return ExitCode::from(78);
        }
        reconciler = reconciler.with_anchor_tip(block);
    }

    let now = now_unix();
    // Each judged answer keeps the hash it was asked for: the record's own
    // `tx_hash` is optional in the ledger format, the question never is.
    let mut judged: Vec<(String, model::RecordAnswer)> = Vec::with_capacity(hashes.len());
    let mut missing: Vec<&str> = Vec::new();
    let mut worst: (u8, u8) = (0, 0);
    for tx in &hashes {
        let Some(record) = lookup::find_record(&records, tx).cloned() else {
            tracing::error!("no ledger record carries transaction {tx}");
            missing.push(tx);
            worst = worst.max((inspect_severity(66), 66));
            continue;
        };
        let (tip, mut finding) = match reconciler.record(&record, now).await {
            Ok(answer) => answer,
            Err(e) => {
                tracing::error!("reconciliation failed: {e}");
                return ExitCode::from(69);
            }
        };
        // A hash two invoices claim is not "matched to the first one": the
        // question this command answers is which invoice the transfer paid,
        // and the ledger does not say. Same wording as the scan duplicate rule.
        if let Some(reason) = lookup::duplicate_claim_reason(&records, tx) {
            finding.outcome = model::Outcome::Unknown;
            finding.reason = reason;
        }
        let code = inspect_code(finding.outcome);
        worst = worst.max((inspect_severity(code), code));
        judged.push((
            tx.clone(),
            model::RecordAnswer {
                mode: mode_label(config),
                chain_id: config.chain.chain_id,
                receiver: reconciler.receiver().to_owned(),
                ledger: ledger.describe(),
                generated_at: format_unix(now),
                chain_tip: tip,
                record: finding,
            },
        ));
    }

    if judged.is_empty() {
        return ExitCode::from(66);
    }

    let rendered = match format {
        // The shape follows the number of hashes asked, not the number judged:
        // a queue that lost one hash still answers with a queue, so a script
        // that asked for several never has to switch parsers mid-run.
        OutputFormat::Text => inspect_text(&judged, hashes.len() == 1),
        OutputFormat::Markdown => inspect_markdown(&judged, hashes.len() == 1),
        OutputFormat::Json => {
            let answers: Vec<&model::RecordAnswer> =
                judged.iter().map(|(_, answer)| answer).collect();
            let json = if hashes.len() == 1 {
                report::answer_to_json(answers[0])
            } else {
                report::answers_to_json(&answers)
            };
            match json {
                Ok(text) => text,
                Err(e) => {
                    tracing::error!("cannot serialise answer: {e}");
                    return ExitCode::from(70);
                }
            }
        }
        OutputFormat::Csv => {
            tracing::error!("--format csv describes a window; use text, json or markdown");
            return ExitCode::from(78);
        }
    };
    if let Err(e) = write_stdout(&format!("{}\n", rendered.trim_end_matches('\n'))) {
        tracing::error!("cannot write to stdout: {e}");
        return ExitCode::from(74);
    }
    let code = worst.1;
    tracing::info!(
        asked = hashes.len(),
        judged = judged.len(),
        missing = missing.len(),
        chain_tip = judged[0].1.chain_tip,
        exit_code = code,
        "inspect finished"
    );
    ExitCode::from(code)
}

/// Renders one or more answers; a single hash keeps the unlabelled shape.
fn inspect_text(judged: &[(String, model::RecordAnswer)], single: bool) -> String {
    if single {
        return report::answer_to_text(&judged[0].1);
    }
    judged
        .iter()
        .map(|(transaction, answer)| {
            format!(
                "transaction={transaction}\n{}",
                report::answer_to_text(answer).trim_end()
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Markdown counterpart of [`inspect_text`]: one section per transaction.
fn inspect_markdown(judged: &[(String, model::RecordAnswer)], single: bool) -> String {
    if single {
        return report::answer_to_markdown(&judged[0].1);
    }
    judged
        .iter()
        .map(|(transaction, answer)| {
            format!(
                "### `{transaction}`\n\n{}",
                report::answer_to_markdown(answer).trim_end()
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Severity order used when several answers share one exit code: an unjudgeable
/// hash outranks a money difference, which outranks "not decided yet".
fn inspect_severity(code: u8) -> u8 {
    match code {
        66 => 3,
        1 => 2,
        2 => 1,
        _ => 0,
    }
}

/// `recon inspect` exit code: the verdict decides, because there is no gate to
/// select for a single record.
fn inspect_code(outcome: model::Outcome) -> u8 {
    match outcome {
        model::Outcome::Matched => 0,
        model::Outcome::Mismatched | model::Outcome::Failed => 1,
        model::Outcome::Pending | model::Outcome::Unknown => 2,
    }
}

/// `recon doctor`: the first command to run on a new install, and the one to run
/// when a report looks wrong. Each finding names the fix; nothing is repaired
/// automatically, because the whole point of a read-only auditor is that it does
/// not change what it observes.
async fn doctor(
    config: &Config,
    chain: std::sync::Arc<dyn ChainClient + Send + Sync>,
    format: OutputFormat,
) -> ExitCode {
    if matches!(format, OutputFormat::Csv | OutputFormat::Markdown) {
        tracing::error!("doctor prints text or json; --format csv/markdown describe a scan window");
        return ExitCode::from(78);
    }
    let mut report = kite_x402_recon::doctor::DoctorReport::new(config);
    report.push(kite_x402_recon::doctor::config_check(config));
    for check in kite_x402_recon::doctor::chain_checks(config, chain.as_ref()).await {
        report.push(check);
    }

    // A ledger that cannot even be built is a finding, not a reason to exit: the
    // operator asked "what is wrong", and the answer is this line.
    let bind = kite_x402_recon::doctor::probe_bind(&config.server.bind);
    let (ledger_desc, records) = match ledger_from_config(config) {
        Ok(ledger) => {
            let desc = ledger.describe();
            match ledger.fetch().await {
                Ok(records) => (Some(desc), Ok(records)),
                Err(e) => (Some(desc), Err(e)),
            }
        }
        Err(e) => (None, Err(e)),
    };
    // The sidecar `scan` will read, read here first: a ledger whose window no
    // longer describes it is a 66 in the middle of an audit otherwise.
    let ledger_file = match config.ledger.kind {
        kite_x402_recon::config::LedgerKind::Http => None,
        _ => Some(std::path::Path::new(config.ledger.path.as_str())),
    };
    let window_probe = kite_x402_recon::doctor::WindowProbe::resolve(config, ledger_file);
    // The lock `capture` would take is the one finding doctor cannot make for
    // the operator later: `73` is the only symptom, and only if they retry.
    let lock_probe = kite_x402_recon::doctor::LockProbe::resolve(ledger_file);
    for check in kite_x402_recon::doctor::local_checks(
        config,
        ledger_desc.as_deref(),
        &records,
        &window_probe,
        &lock_probe,
        config.api_token().is_some(),
        &bind,
    ) {
        report.push(check);
    }

    let rendered = match format {
        OutputFormat::Json => match report.to_json() {
            Ok(text) => text,
            Err(e) => {
                tracing::error!("cannot serialise doctor report: {e}");
                return ExitCode::from(70);
            }
        },
        _ => report.to_text(),
    };
    if let Err(e) = write_stdout(&format!("{}\n", rendered.trim_end_matches('\n'))) {
        tracing::error!("cannot write to stdout: {e}");
        return ExitCode::from(74);
    }
    let code = report.exit_code();
    tracing::info!(
        ok = report.count(kite_x402_recon::doctor::Status::Ok),
        warn = report.count(kite_x402_recon::doctor::Status::Warn),
        fail = report.count(kite_x402_recon::doctor::Status::Fail),
        skip = report.count(kite_x402_recon::doctor::Status::Skip),
        exit_code = code,
        "doctor finished"
    );
    ExitCode::from(code)
}

async fn serve(
    config: &Config,
    chain: std::sync::Arc<dyn ChainClient + Send + Sync>,
    bind: Option<String>,
    watch: bool,
) -> ExitCode {
    let ledger = match ledger_from_config(config) {
        Ok(ledger) => ledger,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::from(78);
        }
    };
    // A served report answers for the blocks it searched, so the ledger has to be
    // the file it claims before the first pass runs: a capture that stopped leaves
    // a prefix whose missing records read as "no transfer there" in every window
    // that passes it, and anyone polling this API would act on that. `scan`
    // refuses the same states through the same preflight — a guard one reader
    // applies and another skips is a guard that gets laundered.
    //
    // `proven_window` stays a CLI field on purpose (see docs/ARCHITECTURE.md):
    // every served pass resolves its own window, so a capture's window is a fact
    // about the file, not about the report being served now.
    if let Err(code) = capture_preflight(config) {
        return code;
    }
    let metrics = match metrics::Metrics::new() {
        Ok(metrics) => metrics,
        Err(e) => {
            tracing::error!("cannot build the metrics registry: {e}");
            return ExitCode::from(70);
        }
    };
    let alerts = match alerts::AlertConfig::from_parts(
        &config.server.webhook_url,
        config.server.webhook_max_attempts,
        std::time::Duration::from_secs(config.server.webhook_timeout_seconds),
    ) {
        Some(alert_config) => match alerts::AlertNotifier::new(&alert_config) {
            Ok(notifier) => {
                tracing::info!(
                    attempts = alert_config.max_attempts,
                    timeout_seconds = alert_config.timeout.as_secs(),
                    "flip alerts enabled"
                );
                Some(std::sync::Arc::new(notifier))
            }
            Err(e) => {
                tracing::error!("cannot build the webhook client: {e}");
                return ExitCode::from(78);
            }
        },
        None => None,
    };
    let rate_limit = config.server.rate_limit_per_minute.and_then(|per_minute| {
        let limiter = kite_x402_recon::rate_limit::RateLimiter::new(per_minute)?;
        tracing::info!(
            per_minute,
            max_clients = kite_x402_recon::rate_limit::DEFAULT_MAX_CLIENTS,
            "per-client rate limit enabled for /api/v1"
        );
        Some(std::sync::Arc::new(limiter))
    });
    let state = AppState {
        reconciler: std::sync::Arc::new(reconciler_from_config(config, chain)),
        ledger,
        token: config.api_token(),
        mode: mode_label(config),
        refresh_seconds: config.server.refresh_seconds,
        request_timeout: std::time::Duration::from_secs(config.server.request_timeout_seconds),
        cache: Default::default(),
        history: kite_x402_recon::changes::RunHistory::new(config.server.change_history as usize),
        metrics: std::sync::Arc::new(metrics),
        alerts,
        rate_limit,
    };
    let bind = bind.unwrap_or_else(|| config.server.bind.clone());
    let listener = match tokio::net::TcpListener::bind(&bind).await {
        Ok(listener) => listener,
        Err(e) => {
            tracing::error!("cannot bind {bind}: {e}");
            return ExitCode::from(71);
        }
    };
    if state.token.is_none() {
        tracing::warn!("api token is not set; mount this only on loopback or behind your own auth");
    }
    // `--watch`, `server.watch` and RECON_WATCH are three ways to say the same
    // thing; the flag wins because it is the one typed on this command line.
    let watching = watch || config.server.watch;
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let scheduler = if watching {
        let period = std::time::Duration::from_secs(state.refresh_seconds.max(1));
        tracing::info!(
            period_seconds = period.as_secs(),
            "scheduled reconciliation enabled"
        );
        let watch_state = state.clone();
        Some(tokio::spawn(kite_x402_recon::server::watch_loop(
            watch_state,
            period,
            stop_rx,
        )))
    } else {
        None
    };
    tracing::info!(addr = %bind, mode = mode_label(config), "serving read-only API");
    // The peer address is what the rate limit is keyed on, so it has to reach
    // the router: `axum::serve` only attaches `ConnectInfo` when asked for it.
    let served = axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown().await;
        // The scheduler owns no listener, so it stops with the server rather
        // than outliving it: signal first, then let the run in flight finish.
        let _ = stop_tx.send(true);
    })
    .await;
    if let Some(scheduler) = scheduler {
        // A run already in flight holds the window lock and is allowed to finish;
        // this await is what keeps the process from exiting under it.
        if let Err(e) = scheduler.await {
            tracing::error!("scheduler stopped unexpectedly: {e}");
            return ExitCode::from(70);
        }
        tracing::info!("scheduler stopped");
    }
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("server stopped: {e}");
            ExitCode::from(70)
        }
    }
}

async fn shutdown() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

fn default_config_path() -> Option<PathBuf> {
    let candidate = PathBuf::from("recon.toml");
    candidate.exists().then_some(candidate)
}

fn write_stdout(text: &str) -> std::io::Result<()> {
    let mut out = std::io::stdout();
    out.write_all(text.as_bytes())?;
    out.flush()
}

/// Verify a received report document against the fingerprint it carries, then
/// against itself.
///
/// The answer has three shapes because there are three actions: the document is
/// the one that was produced (`0`), it changed after the digest was taken (`1`,
/// stop and ask who edited it), or it cannot answer at all (`66`, do not call
/// it forged — an older report simply has no digest to compare). A document that
/// passes the digest but contradicts itself — a summary whose counts disagree
/// with the records, an outcome outside the five the reconciler emits — is also
/// `66`: the bytes may be the ones produced, and the report still cannot be used
/// as evidence of anything.
fn verify_report(path: &std::path::Path, json: bool) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) => {
            tracing::error!("cannot read {}: {e}", path.display());
            return ExitCode::from(74);
        }
    };
    let document = match serde_json::from_slice::<serde_json::Value>(&bytes) {
        Ok(document) => document,
        Err(e) => {
            tracing::error!("{} is not a JSON document: {e}", path.display());
            return ExitCode::from(66);
        }
    };
    if !document.is_object() {
        tracing::error!(
            "{} is not a report: expected one JSON object at the top level",
            path.display()
        );
        return ExitCode::from(66);
    }
    let verification = match fingerprint::verify_document(&document) {
        Ok(verification) => verification,
        Err(e) => {
            tracing::error!("cannot recompute the fingerprint: {e}");
            return ExitCode::from(70);
        }
    };

    let (verdict, code) = if verification.matches() {
        ("ok", 0)
    } else if verification.claims_a_digest() {
        ("mismatch", 1)
    } else {
        ("unverifiable", 66)
    };

    // The fingerprint proves the bytes; it cannot prove the document agrees with
    // itself. A report whose summary contradicts its records is unusable to a
    // third party even when the digest is correct, so both answers are reported
    // and the weaker one decides the exit code: an edited body (`1`) outranks an
    // incoherent one (`66`), which outranks a clean pass (`0`).
    let shape = kite_x402_recon::shape::check(&document);
    let code = if code == 0 && !shape.ok() { 66 } else { code };

    let text = if json {
        serde_json::json!({
            "report": path.display().to_string(),
            "verdict": verdict,
            "claimed": verification.claimed,
            "recomputed": verification.recomputed,
            "shape": if shape.ok() { serde_json::Value::Null } else { serde_json::json!({ "problems": shape.problems }) },
        })
        .to_string()
    } else {
        let mut first = format!("fingerprint {verdict}  {}", path.display());
        if verdict == "ok" {
            // A pass still names the digest it matched: "this file is that
            // report" is only checkable when the report is named.
            first.push_str("  ");
            first.push_str(&verification.recomputed);
        }
        let mut lines = vec![first];
        match verdict {
            "ok" => {}
            "mismatch" => {
                if let Some(claimed) = &verification.claimed {
                    lines.push(format!("claimed     {claimed}"));
                }
                lines.push(format!("recomputed  {}", verification.recomputed));
            }
            _ => {
                match &verification.claimed {
                    Some(claimed) => {
                        lines.push(format!("claimed     {claimed}"));
                        lines.push(
                            "reason      the fingerprint is not sha256:<64 lowercase hex digits>"
                                .to_string(),
                        );
                    }
                    None => lines
                        .push("reason      the document carries no fingerprint member".to_string()),
                }
                lines.push(format!("recomputed  {}", verification.recomputed));
            }
        }
        if shape.ok() {
            lines.push("shape       ok".to_string());
        } else {
            lines.push(format!("shape       disagrees: {}", shape.problems.len()));
            for problem in &shape.problems {
                lines.push(format!("  {problem}"));
            }
        }
        lines.join("\n")
    };

    match write_stdout(&format!("{text}\n")) {
        Ok(()) => ExitCode::from(code),
        Err(e) => {
            tracing::error!("cannot write to stdout: {e}");
            ExitCode::from(74)
        }
    }
}

/// Name what moved between two saved reports.
///
/// The codes match the reading: `0` nothing moved, `1` something did, `66` the
/// pair cannot be compared (a different chain, one hash claimed twice, a
/// document without records) — "cannot answer" must never read as "no drift",
/// because a drift gate that passes on unreadable input is worse than none.
fn diff_files(before: &std::path::Path, after: &std::path::Path, json: bool) -> ExitCode {
    let mut documents = Vec::new();
    for path in [before, after] {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) => {
                tracing::error!("cannot read {}: {e}", path.display());
                return ExitCode::from(74);
            }
        };
        // Checked before parsing: a one-record ledger is also valid JSON, so the
        // parser would accept it and the report check would answer "not a
        // report" — true, and silent about the file being a ledger that needs a
        // scan first.
        if kite_x402_recon::diff::is_ledger(&bytes) {
            tracing::error!(
                "{} is a capture ledger (one JSON record per line), not a report: \
                 scan it first (`recon scan --format json --out <report>`) and compare \
                 the two reports",
                path.display()
            );
            return ExitCode::from(66);
        }
        match serde_json::from_slice::<serde_json::Value>(&bytes) {
            Ok(document) => documents.push(document),
            Err(e) => {
                tracing::error!("{} is not a JSON document: {e}", path.display());
                return ExitCode::from(66);
            }
        }
    }
    let diff = match kite_x402_recon::diff::diff_reports(&documents[0], &documents[1]) {
        Ok(diff) => diff,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::from(66);
        }
    };
    let rendered = if json {
        kite_x402_recon::diff::to_json(
            &diff,
            &before.display().to_string(),
            &after.display().to_string(),
        )
        .to_string()
    } else {
        kite_x402_recon::diff::to_text(&diff)
    };
    let code = diff.exit_code();
    if let Err(e) = write_stdout(&format!("{rendered}\n")) {
        tracing::error!("cannot write to stdout: {e}");
        return ExitCode::from(74);
    }
    tracing::info!(
        appeared = diff.appeared.len(),
        disappeared = diff.disappeared.len(),
        changed = diff.changed.len(),
        unchanged = diff.unchanged,
        exit_code = code,
        "diff finished"
    );
    ExitCode::from(code)
}

#[cfg(test)]
mod gap_tests {
    use super::gap_window;
    use std::path::PathBuf;

    fn write_report(name: &str, body: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("recon-gap-window-{name}.json"));
        if let Err(e) = std::fs::write(&path, body) {
            panic!("cannot write the report: {e}");
        }
        path
    }

    fn write_json(name: &str, value: &serde_json::Value) -> PathBuf {
        write_report(name, &value.to_string())
    }

    #[test]
    fn a_report_without_a_gap_asks_for_nothing() {
        for body in [
            serde_json::json!({}),
            serde_json::json!({"search": {"from_block": 900, "to_block": 1000}}),
        ] {
            let path = write_json("nogap", &body);
            assert_eq!(gap_window(&path), Ok(None));
        }
    }

    #[test]
    fn a_gap_names_the_blocks_an_audit_should_read() {
        let path = write_json(
            "gap",
            &serde_json::json!({
                "chain_tip": 1360,
                "search": {"from_block": 1350, "to_block": 1360},
                "coverage": {
                    "previous_from_block": 1290,
                    "previous_to_block": 1300,
                    "uncovered_from": 1301,
                    "uncovered_to": 1349,
                    "uncovered_blocks": 49,
                },
            }),
        );
        assert_eq!(gap_window(&path), Ok(Some((1301, 1349))));
    }

    #[test]
    fn a_coverage_member_without_block_numbers_cannot_be_backfilled() {
        for body in [
            serde_json::json!({"coverage": {"uncovered_blocks": 49}}),
            serde_json::json!({"coverage": {"uncovered_from": "1301", "uncovered_to": 1349}}),
            serde_json::json!({"coverage": {"uncovered_from": 1349, "uncovered_to": 1301}}),
        ] {
            let path = write_json("unreadable", &body);
            assert_eq!(gap_window(&path), Err(66));
        }
    }

    #[test]
    fn a_gap_a_producer_wrote_verifies_but_an_edited_one_does_not() {
        let mut value = serde_json::json!({
            "coverage": {"uncovered_from": 1301, "uncovered_to": 1349},
        });
        let digest = match kite_x402_recon::fingerprint::of_document(&value) {
            Ok(digest) => digest,
            Err(e) => panic!("cannot fingerprint the fixture: {e}"),
        };
        value["fingerprint"] = serde_json::json!(digest);

        let produced = write_json("fingerprinted", &value);
        assert_eq!(gap_window(&produced), Ok(Some((1301, 1349))));

        // Moving one end after the digest was taken must stop the backfill: the
        // range may name blocks that were audited perfectly well.
        value["coverage"]["uncovered_to"] = serde_json::json!(1499);
        let edited = write_json("edited", &value);
        assert_eq!(gap_window(&edited), Err(1));
    }

    #[test]
    fn a_missing_or_non_json_file_is_not_a_gap() {
        let missing = std::env::temp_dir().join("recon-gap-window-does-not-exist.json");
        let _ = std::fs::remove_file(&missing);
        assert_eq!(gap_window(&missing), Err(74));

        let not_json = write_report("not-json", "range 1301..1349");
        assert_eq!(gap_window(&not_json), Err(66));

        let array = write_report("array", "[1, 2]");
        assert_eq!(gap_window(&array), Err(66));
    }
}
