//! `recon doctor`: answer one question before the first audit — *can this install
//! actually judge a settlement, and if not, what exactly is wrong?*
//!
//! Every failure this project has produced in the field was a configuration
//! mismatch that read like a money problem: an RPC on another chain turned paid
//! invoices into `pending`, a token with different decimals turned a correct
//! receipt into `mismatched`, a ledger path with the wrong shape turned a whole
//! batch into orphans. The reconciler is right to report those as it does — it
//! only has the ledger and the chain — but an operator needs the diagnosis in one
//! command, with the fix named, instead of inferring it from a report tail.
//!
//! The checks are deliberately shallow and read-only: no writes, no repairs, no
//! retries. Each one either proves a fact (RPC serves the configured chain id,
//! the token reports the configured decimals) or states plainly that it could not
//! be established. A check that cannot run is `skip`, never a silent `ok`.

use std::fmt::Write as _;
use std::net::{SocketAddr, TcpListener, ToSocketAddrs};
use std::time::Instant;

use serde::Serialize;

use crate::chain::ChainClient;
use crate::config::{ChainMode, Config};
use crate::lookup;
use crate::model::LedgerRecord;

/// Outcome of one check. `Skip` is ranked with `Ok`: a check that could not run
/// has no vote on the exit code, but it is never rendered as a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Warn,
    Fail,
    Skip,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
            Self::Skip => "skip",
        }
    }
}

/// One named check and what it found.
#[derive(Debug, Clone, Serialize)]
pub struct Check {
    /// Stable identifier, also the machine-readable key in `--format json`.
    pub name: &'static str,
    pub status: Status,
    pub detail: String,
    /// The next action, written as something an operator can type. Present for
    /// every `warn` and `fail`; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

impl Check {
    pub fn new(name: &'static str, status: Status, detail: impl Into<String>) -> Self {
        Self {
            name,
            status,
            detail: detail.into(),
            fix: None,
        }
    }

    pub fn with_fix(mut self, fix: impl Into<String>) -> Self {
        self.fix = Some(fix.into());
        self
    }

    pub fn ok(name: &'static str, detail: impl Into<String>) -> Self {
        Self::new(name, Status::Ok, detail)
    }

    pub fn warn(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::new(name, Status::Warn, detail).with_fix(fix)
    }

    pub fn fail(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::new(name, Status::Fail, detail).with_fix(fix)
    }

    pub fn skip(name: &'static str, detail: impl Into<String>) -> Self {
        Self::new(name, Status::Skip, detail)
    }
}

/// Everything doctor learned, in the order it was checked.
#[derive(Debug, Clone, Serialize)]
pub struct DoctorReport {
    pub mode: String,
    pub chain_id: u64,
    pub checks: Vec<Check>,
}

impl DoctorReport {
    pub fn new(config: &Config) -> Self {
        Self {
            mode: crate::mode_label(config),
            chain_id: config.chain.chain_id,
            checks: Vec::new(),
        }
    }

    pub fn push(&mut self, check: Check) {
        self.checks.push(check);
    }

    pub fn count(&self, status: Status) -> usize {
        self.checks.iter().filter(|c| c.status == status).count()
    }

    /// `0` = nothing to fix, `1` = advisory warnings only, `2` = a check failed
    /// and a report produced from this configuration cannot be trusted yet.
    ///
    /// The split matters for CI: `1` is the "alerts are off, that is allowed"
    /// case an operator may keep, while `2` is "your chain id is wrong" and must
    /// block. A `skip` never votes — silence is not a pass.
    pub fn exit_code(&self) -> u8 {
        if self.count(Status::Fail) > 0 {
            2
        } else if self.count(Status::Warn) > 0 {
            1
        } else {
            0
        }
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "recon doctor: mode={} chain_id={} checks={}",
            self.mode,
            self.chain_id,
            self.checks.len()
        );
        // Name column is fixed so the output can be diffed between runs and
        // `grep '^\[fail\]'`-ed without a parser.
        for check in &self.checks {
            let _ = writeln!(
                out,
                "[{:<4}] {:<10} {}",
                check.status.label(),
                check.name,
                check.detail
            );
            if let Some(fix) = &check.fix {
                let _ = writeln!(out, "       fix: {fix}");
            }
        }
        let _ = writeln!(
            out,
            "summary: {} ok, {} warn, {} fail, {} skip (exit {})",
            self.count(Status::Ok),
            self.count(Status::Warn),
            self.count(Status::Fail),
            self.count(Status::Skip),
            self.exit_code()
        );
        out
    }

    /// Machine-readable form for a CI gate: `exit_code` and the per-status
    /// counts are repeated inside the document so a script never has to
    /// recompute what the process already decided.
    pub fn to_json(&self) -> crate::error::Result<String> {
        let body = serde_json::json!({
            "mode": self.mode,
            "chain_id": self.chain_id,
            "exit_code": self.exit_code(),
            "summary": {
                "ok": self.count(Status::Ok),
                "warn": self.count(Status::Warn),
                "fail": self.count(Status::Fail),
                "skip": self.count(Status::Skip),
            },
            "checks": self.checks,
        });
        Ok(serde_json::to_string_pretty(&body)?)
    }
}

/// Result of trying to claim the configured listen address. "Already in use" is
/// not an error: the healthy case is doctor running next to the live service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindProbe {
    Free(SocketAddr),
    InUse(SocketAddr),
    Unusable(String),
}

pub fn probe_bind(bind: &str) -> BindProbe {
    let resolved = match bind.to_socket_addrs() {
        Ok(mut addrs) => match addrs.next() {
            Some(addr) => addr,
            None => return BindProbe::Unusable(format!("{bind:?} resolved to no address")),
        },
        Err(e) => return BindProbe::Unusable(format!("{bind:?} does not resolve: {e}")),
    };
    match TcpListener::bind(resolved) {
        Ok(listener) => {
            drop(listener);
            BindProbe::Free(resolved)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => BindProbe::InUse(resolved),
        Err(e) => BindProbe::Unusable(format!("cannot bind {resolved}: {e}")),
    }
}

/// Checks that need only the config file, the parsed ledger and the process
/// environment. Kept synchronous so they can be unit-tested without a runtime.
///
/// The caller puts [`config_check`] first and the chain checks between it and
/// these, so the output reads in the order an operator debugs: what am I
/// configured as, does the chain agree, does the ledger parse, can I serve.
pub fn local_checks(
    config: &Config,
    ledger_desc: Option<&str>,
    records: &crate::error::Result<Vec<LedgerRecord>>,
    window: &WindowProbe,
    lock: &LockProbe,
    api_token_present: bool,
    bind: &BindProbe,
) -> Vec<Check> {
    vec![
        ledger_check(config, ledger_desc, records),
        window_check(window),
        lock_check(lock),
        bind_check(bind),
        auth_check(config, api_token_present, bind),
        alert_check(config),
    ]
}

pub fn config_check(config: &Config) -> Check {
    let ledger = match &config.ledger.kind {
        crate::config::LedgerKind::Http => config.ledger.url.clone(),
        _ => config.ledger.path.clone(),
    };
    Check::ok(
        "config",
        format!(
            "chain {} ({}) · ledger {} · receiver {} · window {}m",
            config.chain.chain_id,
            match config.chain.mode {
                ChainMode::Live => "live",
                ChainMode::Mock => "mock",
            },
            ledger,
            config.reconcile.receiver,
            config.reconcile.window_minutes
        ),
    )
}

fn ledger_check(
    config: &Config,
    desc: Option<&str>,
    records: &crate::error::Result<Vec<LedgerRecord>>,
) -> Check {
    let where_ = desc.unwrap_or(config.ledger.path.as_str());
    match records {
        Err(e) => Check::fail(
            "ledger",
            format!("cannot read {where_}: {e}"),
            "fix ledger.path/ledger.url (or run `recon capture` to rebuild a ledger from the chain)",
        ),
        Ok(records) if records.is_empty() => Check::warn(
            "ledger",
            format!("{where_} parsed but holds 0 records"),
            "point ledger.path at the gateway's JSONL export; an empty ledger makes every chain transfer look like an orphan",
        ),
        Ok(records) => {
            let duplicates = duplicate_claims(records);
            if duplicates > 0 {
                Check::warn(
                    "ledger",
                    format!(
                        "{where_} holds {} records, {duplicates} transaction(s) claimed more than once",
                        records.len()
                    ),
                    "the duplicate claimants are reported as `unknown`; keep one record per settlement to make the ledger authoritative",
                )
            } else {
                Check::ok(
                    "ledger",
                    format!("{where_} holds {} records", records.len()),
                )
            }
        }
    }
}

fn duplicate_claims(records: &[LedgerRecord]) -> usize {
    let mut seen: Vec<(String, usize)> = Vec::new();
    for record in records {
        let Some(hash) = record
            .tx_hash
            .as_deref()
            .and_then(lookup::normalize_transaction)
        else {
            continue;
        };
        match seen.iter_mut().find(|(candidate, _)| *candidate == hash) {
            Some((_, count)) => *count += 1,
            None => seen.push((hash, 1)),
        }
    }
    seen.iter().filter(|(_, count)| *count > 1).count()
}

fn bind_check(bind: &BindProbe) -> Check {
    match bind {
        BindProbe::Free(addr) => Check::ok("server.bind", format!("{addr} is free to bind")),
        BindProbe::InUse(addr) => Check::warn(
            "server.bind",
            format!("{addr} is already in use"),
            "expected when doctor runs beside the live service; otherwise `serve --bind <addr>`",
        ),
        BindProbe::Unusable(e) => Check::fail(
            "server.bind",
            e.clone(),
            "set server.bind to an `ip:port` this host owns, e.g. 127.0.0.1:8081",
        ),
    }
}

fn auth_check(config: &Config, token_present: bool, bind: &BindProbe) -> Check {
    // A loopback bind without a token is the documented local mode, so it is not
    // a finding; anything reachable from off-host is.
    let loopback =
        matches!(bind, BindProbe::Free(addr) | BindProbe::InUse(addr) if addr.ip().is_loopback());
    let env = config.server.api_token_env.as_str();
    if token_present {
        return Check::ok("auth", format!("API token is set in ${env}"));
    }
    if loopback {
        return Check::ok(
            "auth",
            format!("no token in ${env}; loopback bind, unauthenticated by design"),
        );
    }
    Check::warn(
        "auth",
        format!(
            "no token in ${env} while {} is not loopback",
            config.server.bind
        ),
        "export the token variable (the value never goes in the config file) or bind loopback and put a proxy in front",
    )
}

fn alert_check(config: &Config) -> Check {
    if config.server.webhook_url.is_empty() {
        return if config.server.watch {
            Check::warn(
                "alerts",
                "server.watch is on but server.webhook_url is empty: flips are reconciled but never pushed",
                "set server.webhook_url (https for a remote receiver) or read /api/v1/changes?since= yourself",
            )
        } else {
            Check::ok(
                "alerts",
                "push alerts disabled; flips are visible on /api/v1/changes?since=",
            )
        };
    }
    Check::ok(
        "alerts",
        format!(
            "flip alerts POST to {} ({} attempts, {}s each)",
            config.server.webhook_url,
            config.server.webhook_max_attempts,
            config.server.webhook_timeout_seconds
        ),
    )
}

/// The seconds of chain history one pass searches, from the same arithmetic
/// `Reconciler` uses, so the check cannot disagree with the run it predicts.
fn searched_window_seconds(config: &Config, block_seconds: u64) -> u64 {
    let per_block = block_seconds.max(1);
    if config.reconcile.align_window {
        crate::capture::blocks_for_window(config.reconcile.window_minutes, per_block)
            .saturating_mul(per_block)
    } else {
        config
            .reconcile
            .search_lookback_blocks
            .saturating_mul(per_block)
    }
}

/// `serve --watch` audits a trailing window per tick. A window narrower than the
/// tick interval leaves the blocks between two runs searched by neither: a
/// transfer that settled there is not `pending` and not an orphan, it is
/// invisible, and the report still reads like a clean audit. No single run can
/// notice the hole — only the two settings, read together, say how wide the
/// window is and how often the runs happen.
async fn window_coverage(
    config: &Config,
    chain: &(dyn ChainClient + Send + Sync),
    tip: u64,
) -> Check {
    if !config.server.watch {
        return Check::skip(
            "window.coverage",
            "watch is off: a poll-driven service reconciles when asked, so no two runs have to tile",
        );
    }
    let block_seconds = match crate::capture::average_block_seconds(chain, tip).await {
        Ok(seconds) => seconds,
        Err(e) => {
            return Check::skip(
                "window.coverage",
                format!("cannot measure block time, so the searched window cannot be sized: {e}"),
            )
        }
    };
    let window = searched_window_seconds(config, block_seconds);
    let refresh = config.server.refresh_seconds;
    if window < refresh {
        let gap = refresh - window;
        let needed = refresh.div_ceil(60).max(1);
        return Check::fail(
            "window.coverage",
            format!(
                "one pass searches about {window}s of blocks ({block_seconds}s/block) but watch reconciles every {refresh}s: about {gap}s of chain history falls between two runs and is never audited"
            ),
            format!(
                "set [reconcile] window_minutes to at least {needed}, or [server] refresh_seconds to {window} or less, so consecutive windows tile the chain"
            ),
        );
    }
    Check::ok(
        "window.coverage",
        format!(
            "one pass searches about {window}s of blocks ({block_seconds}s/block), tiling a {refresh}s tick"
        ),
    )
}

/// What the provenance beside the configured ledger allowed doctor to say,
/// resolved once by the caller (it needs the filesystem) so the verdict stays a
/// pure function of this value.
///
/// `scan` refuses a captured ledger it cannot stand behind with exit `66`.
/// Doctor's job is to say the same thing *before* an operator discovers it in
/// the middle of a CI run, and to name the re-capture that fixes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowProbe {
    /// Not a local file: an HTTP ledger was never written by a capture, so
    /// there is no sidecar to look for.
    NotAFile,
    /// A file ledger with no sidecar. Not a finding on its own — gateway ledgers
    /// and ledgers written before this feature have none — but it also means the
    /// file cannot say which blocks it read.
    Unclaimed,
    /// A capture's own record that it stopped: `<path>.checkpoint.json` is still
    /// beside a ledger that has no window. The file is a prefix of one, so no
    /// reader may judge it; `scan` and `serve` both refuse `66` before looking at
    /// any sidecar, and doctor must not answer `skip` here — an unclaimed file and
    /// a known-incomplete one are different questions.
    Stopped,
    /// A capture read the range to the end and wrote the window, then stopped
    /// before removing its checkpoint. Nothing is left to read — the only work
    /// for a resume is the removal — but every reader still refuses `66` because
    /// the checkpoint is there, so the operator needs to be told which of the two
    /// states they are in.
    Finished {
        from_block: u64,
        to_block: u64,
        records: usize,
    },
    /// A sidecar that is there and cannot be used at all; the reason is
    /// [`crate::capture::read_window`]'s own.
    Unreadable(String),
    /// Written for another chain, token or receiver.
    Foreign,
    /// Declares a different number of records than the file holds.
    Records { declared: usize, actual: usize },
    /// The file's bytes are not the ones the sidecar was written for.
    Edited,
    /// The sidecar describes exactly the file on disk.
    Proven {
        from_block: u64,
        to_block: u64,
        records: usize,
    },
}

impl WindowProbe {
    /// Reads the sidecar beside `path` and compares it with the file. Reads
    /// only: no writes, no repairs, no re-capture.
    #[must_use]
    pub fn resolve(config: &Config, path: Option<&std::path::Path>) -> Self {
        let Some(path) = path else {
            return Self::NotAFile;
        };
        // The checkpoint is checked before the sidecar: a capture that stopped
        // writes no window, so "no sidecar" would otherwise read as `Unclaimed`
        // (a skip) beside a file every other reader refuses. A checkpoint beside a
        // window that proves the file is the other state `capture` can be killed
        // in — the range was read end to end and only the removal is missing — and
        // `Finished` says so instead of asking for a re-capture. Any other window
        // beside a checkpoint leaves the verdict at `Stopped`: whichever of the two
        // files is wrong, `scan` and `serve` refuse the ledger until a resume has
        // settled it, and the resume is where the specific defect surfaces.
        let stopped = crate::capture::checkpoint_path(path).exists();
        let window = match crate::capture::read_window(path) {
            Ok(Some(window)) => window,
            Ok(None) if stopped => return Self::Stopped,
            Ok(None) => return Self::Unclaimed,
            Err(_) if stopped => return Self::Stopped,
            Err(reason) => return Self::Unreadable(reason),
        };
        if !window.describes(
            config.chain.chain_id,
            &config.chain.token_address,
            &config.reconcile.receiver,
        ) {
            return if stopped {
                Self::Stopped
            } else {
                Self::Foreign
            };
        }
        let actual = match crate::capture::count_records(path) {
            Ok(actual) => actual,
            Err(reason) => return Self::Unreadable(reason),
        };
        if actual != window.records {
            return if stopped {
                Self::Stopped
            } else {
                Self::Records {
                    declared: window.records,
                    actual,
                }
            };
        }
        match crate::capture::ledger_matches(path, &window) {
            Ok(true) if stopped => Self::Finished {
                from_block: window.from_block,
                to_block: window.to_block,
                records: window.records,
            },
            Ok(true) => Self::Proven {
                from_block: window.from_block,
                to_block: window.to_block,
                records: window.records,
            },
            Ok(false) if stopped => Self::Stopped,
            Ok(false) => Self::Edited,
            Err(e) => Self::Unreadable(format!("cannot read {}: {e}", path.display())),
        }
    }
}

/// The lock a `recon capture` takes on the ledger it writes.
///
/// `capture` creates `<ledger>.lock` before it reads a checkpoint and removes it
/// on every way out, so a lock that is still there means one of two things: a
/// capture is writing this ledger right now, or one was killed before it could
/// remove the file. Doctor cannot tell those apart — the pid inside is a hint,
/// and pids are reused — so it names both and leaves the decision to the
/// operator instead of reporting a pass or a failure it cannot support.
#[derive(Debug)]
pub enum LockProbe {
    /// Not a local file: no capture writes a lock beside an HTTP ledger.
    NotAFile,
    /// Free to write: the lock a capture would take is not there.
    Free { lock: std::path::PathBuf },
    /// Taken. `pid` is the lock file's own content, kept verbatim.
    Held {
        lock: std::path::PathBuf,
        pid: Option<String>,
    },
}

impl LockProbe {
    /// Looks for the lock beside `path`. Reads only: it never takes the lock,
    /// never removes it, and never opens the ledger.
    #[must_use]
    pub fn resolve(path: Option<&std::path::Path>) -> Self {
        let Some(path) = path else {
            return Self::NotAFile;
        };
        let lock = crate::capture::lock_path(path);
        if !lock.exists() {
            return Self::Free { lock };
        }
        let pid = std::fs::read_to_string(&lock)
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        Self::Held { lock, pid }
    }
}

fn lock_check(probe: &LockProbe) -> Check {
    match probe {
        LockProbe::NotAFile => Check::skip(
            "ledger.lock",
            "ledger is an HTTP endpoint: `recon capture` writes no lock beside it",
        ),
        LockProbe::Free { lock } => Check::ok(
            "ledger.lock",
            format!(
                "no capture holds {}: this ledger is free to write",
                lock.display()
            ),
        ),
        LockProbe::Held { lock, pid } => {
            let holder = match pid {
                Some(pid) => format!(" by a capture that wrote `{pid}`"),
                None => String::new(),
            };
            Check::warn(
                "ledger.lock",
                format!(
                    "{} is held{holder}: a capture may be writing this ledger, or a killed one left the file behind",
                    lock.display()
                ),
                format!(
                    "once no `recon capture` is running, remove {} — until then `capture` refuses this ledger with exit 73",
                    lock.display()
                ),
            )
        }
    }
}

fn window_check(probe: &WindowProbe) -> Check {
    match probe {
        WindowProbe::NotAFile => Check::skip(
            "ledger.window",
            "ledger is an HTTP endpoint: no capture wrote a window beside it, so `scan` judges what the records support",
        ),
        WindowProbe::Unclaimed => Check::skip(
            "ledger.window",
            "no window beside the ledger: it cannot say which blocks it read, so `scan` only refuses ranges its records contradict",
        ),
        WindowProbe::Stopped => Check::fail(
            "ledger.window",
            "the capture beside this ledger stopped before the end of its range: the file is a prefix of a window, not a window",
            "resume it with `recon capture --resume --out <ledger>`, or `recon capture` the window again: `scan` and `serve` refuse this file with exit 66",
        ),
        WindowProbe::Finished {
            from_block,
            to_block,
            records,
        } => Check::fail(
            "ledger.window",
            format!(
                "the capture read {from_block}..={to_block} ({records} records) to the end and its window proves these bytes, but its checkpoint is still beside the ledger: every reader refuses it with exit 66 until the resume that only removes it runs"
            ),
            "run `recon capture --resume --out <ledger>`: nothing is left to read, it removes the checkpoint and the file is a window you can scan",
        ),
        WindowProbe::Unreadable(reason) => Check::fail(
            "ledger.window",
            format!("the window beside the ledger cannot be used: {reason}"),
            "re-run `recon capture` for this ledger: the sidecar is written by the capture that read the blocks",
        ),
        WindowProbe::Foreign => Check::fail(
            "ledger.window",
            "the window beside the ledger was written for another chain, token or receiver",
            "point ledger.path at the ledger that window belongs to, or `recon capture` this one",
        ),
        WindowProbe::Records { declared, actual } => Check::fail(
            "ledger.window",
            format!(
                "the window declares {declared} records but the ledger holds {actual}: the file was truncated or swapped after its capture"
            ),
            "re-run `recon capture`: a scan would refuse this file with exit 66",
        ),
        WindowProbe::Edited => Check::fail(
            "ledger.window",
            "the ledger is not the file its window was written for: the bytes changed after the capture",
            "re-run `recon capture`: a scan would refuse this file with exit 66",
        ),
        WindowProbe::Proven {
            from_block,
            to_block,
            records,
        } => Check::ok(
            "ledger.window",
            format!(
                "the ledger proves {from_block}..={to_block} ({records} records); `scan` holds it to that window"
            ),
        ),
    }
}

/// Checks that read the chain. A mock install still runs them: a fixture carries
/// its own tip and token, and a fixture that disagrees with the config is the
/// same class of bug as a live RPC that does.
pub async fn chain_checks(config: &Config, chain: &(dyn ChainClient + Send + Sync)) -> Vec<Check> {
    let mut checks = Vec::new();

    if config.chain.mode == ChainMode::Mock {
        checks.push(Check::skip(
            "chain.id",
            format!(
                "mock fixture; nothing to compare with chain.chain_id {}",
                config.chain.chain_id
            ),
        ));
    } else {
        checks.push(match chain.remote_chain_id().await {
            Ok(remote) if remote == config.chain.chain_id => Check::ok(
                "chain.id",
                format!("RPC reports chain {remote}, matching chain.chain_id"),
            ),
            Ok(remote) => Check::fail(
                "chain.id",
                format!(
                    "RPC serves chain {remote} but chain.chain_id is {}",
                    config.chain.chain_id
                ),
                format!(
                    "point chain.rpc_url at a chain {} endpoint, or set chain.chain_id = {remote} — until then every verdict is judged on the wrong chain",
                    config.chain.chain_id
                ),
            ),
            Err(e) => Check::fail(
                "chain.id",
                format!("eth_chainId failed: {e}"),
                "check chain.rpc_url and network reachability; `recon probe` shows the same error",
            ),
        });
    }

    let started = Instant::now();
    let tip = chain.tip().await;
    checks.push(match &tip {
        Ok(tip) => Check::ok(
            "chain.tip",
            format!("block {tip} in {} ms", started.elapsed().as_millis()),
        ),
        Err(e) => Check::fail(
            "chain.tip",
            format!("eth_blockNumber failed: {e}"),
            "the audit cannot start without a tip: check chain.rpc_url, chain.timeout_ms and the provider's rate limit",
        ),
    });

    // The window check needs a tip to measure block time against, and it is the
    // only check whose subject is the *relationship* between two settings.
    checks.push(match tip {
        Ok(tip) => window_coverage(config, chain, tip).await,
        Err(_) => Check::skip(
            "window.coverage",
            "no tip, so the window a run searches cannot be sized",
        ),
    });

    checks.push(match chain.token_decimals().await {
        Ok(decimals) if decimals == config.chain.token_decimals => Check::ok(
            "token",
            format!("{} reports {decimals} decimals, matching config", config.chain.token_address),
        ),
        Ok(decimals) => Check::fail(
            "token",
            format!(
                "{} reports {decimals} decimals but chain.token_decimals is {}",
                config.chain.token_address, config.chain.token_decimals
            ),
            format!(
                "set chain.token_decimals = {decimals}; with the wrong scale every amount compares against a different number"
            ),
        ),
        Err(e) => Check::fail(
            "token",
            format!("decimals() call failed on {}: {e}", config.chain.token_address),
            "verify chain.token_address against the chain's token list; a wrong address reads as a contract without the ERC-20 methods",
        ),
    });

    // Symbol is the human confirmation that the address is the token the operator
    // thinks it is; it orders nothing, so a failure here is a note, not a blocker.
    let symbol = chain.token_symbol().await;
    checks.push(match symbol {
        Ok(symbol) => Check::ok("token.symbol", format!("token reports symbol {symbol}")),
        Err(e) => Check::warn(
            "token.symbol",
            format!("symbol() call failed: {e}"),
            "informational only; decimals() decided the `token` check",
        ),
    });

    checks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LedgerRecord;

    fn config() -> Config {
        let mut config = Config::default();
        config.reconcile.receiver = "0x00000000000000000000000000000000000000aa".into();
        config.chain.token_address = "0x00000000000000000000000000000000000000bb".into();
        config
    }

    fn record(id: &str, tx: Option<&str>) -> LedgerRecord {
        LedgerRecord {
            id: id.into(),
            pay_to: "0x00000000000000000000000000000000000000aa".into(),
            payer: None,
            amount_atomic: "10000".into(),
            observed_at: "2026-12-04T00:00:00Z".into(),
            tx_hash: tx.map(str::to_owned),
            network: None,
        }
    }

    #[test]
    fn a_healthy_install_exits_zero() {
        let config = config();
        let checks = local_checks(
            &config,
            Some("fixtures/ledger.jsonl"),
            &Ok(vec![record("a", None)]),
            &WindowProbe::Unclaimed,
            &LockProbe::Free {
                lock: "/tmp/ledger.jsonl.lock".into(),
            },
            true,
            &BindProbe::Free(
                "127.0.0.1:8081"
                    .parse()
                    .unwrap_or_else(|e| panic!("ip:port literal: {e}")),
            ),
        );
        let mut report = DoctorReport::new(&config);
        report.push(config_check(&config));
        for check in checks {
            report.push(check);
        }
        assert_eq!(report.count(Status::Fail), 0);
        assert_eq!(report.count(Status::Warn), 0);
        assert_eq!(report.exit_code(), 0);
    }

    #[test]
    fn warnings_alone_exit_one_and_failures_exit_two() {
        let mut report = DoctorReport::new(&config());
        report.push(Check::ok("config", "fine"));
        report.push(Check::skip("chain.id", "mock"));
        assert_eq!(report.exit_code(), 0, "a skip must not vote");
        report.push(Check::warn(
            "alerts",
            "no webhook",
            "set server.webhook_url",
        ));
        assert_eq!(report.exit_code(), 1);
        report.push(Check::fail("chain.id", "wrong chain", "fix it"));
        assert_eq!(report.exit_code(), 2);
    }

    #[test]
    fn every_finding_carries_a_fix_and_a_skip_never_does() {
        let mut report = DoctorReport::new(&config());
        report.push(Check::warn(
            "alerts",
            "no webhook",
            "set server.webhook_url",
        ));
        report.push(Check::fail("ledger", "unreadable", "fix ledger.path"));
        report.push(Check::skip("chain.id", "mock fixture"));
        report.push(Check::ok("config", "fine"));
        for check in &report.checks {
            match check.status {
                Status::Warn | Status::Fail => {
                    assert!(check.fix.is_some(), "{} has no fix", check.name)
                }
                Status::Ok | Status::Skip => {
                    assert!(check.fix.is_none(), "{} invented a fix", check.name)
                }
            }
        }
        let text = report.to_text();
        assert!(text.contains("[warn] alerts"), "{text}");
        assert!(text.contains("       fix: fix ledger.path"), "{text}");
        assert!(
            text.contains("summary: 1 ok, 1 warn, 1 fail, 1 skip (exit 2)"),
            "{text}"
        );
    }

    #[test]
    fn watching_without_a_webhook_is_a_warning_not_a_pass() {
        let mut config = config();
        config.server.watch = true;
        assert_eq!(alert_check(&config).status, Status::Warn);
        config.server.watch = false;
        assert_eq!(alert_check(&config).status, Status::Ok);
        config.server.webhook_url = "https://hooks.example.com/recon".into();
        assert_eq!(alert_check(&config).status, Status::Ok);
        assert!(alert_check(&config).detail.contains("hooks.example.com"));
    }

    #[test]
    fn an_unauthenticated_non_loopback_bind_is_called_out() {
        let config = config();
        let lan: BindProbe = BindProbe::InUse(
            "0.0.0.0:8081"
                .parse()
                .unwrap_or_else(|e| panic!("ip:port literal: {e}")),
        );
        assert_eq!(auth_check(&config, false, &lan).status, Status::Warn);
        let loopback: BindProbe = BindProbe::InUse(
            "127.0.0.1:8081"
                .parse()
                .unwrap_or_else(|e| panic!("ip:port literal: {e}")),
        );
        assert_eq!(auth_check(&config, false, &loopback).status, Status::Ok);
        assert_eq!(auth_check(&config, true, &lan).status, Status::Ok);
    }

    #[test]
    fn an_empty_ledger_is_a_warning_and_an_unreadable_one_a_failure() {
        let config = config();
        let empty = ledger_check(&config, Some("ledger.jsonl"), &Ok(Vec::new()));
        assert_eq!(empty.status, Status::Warn);
        assert!(empty.detail.contains("0 records"));
        let broken = ledger_check(
            &config,
            None,
            &Err(crate::error::ReconError::Ledger("boom".into())),
        );
        assert_eq!(broken.status, Status::Fail);
    }

    #[test]
    fn duplicate_claims_are_counted_once_per_transaction() {
        let upper = format!("0x{}", "A".repeat(64));
        let lower = format!("0x{}", "a".repeat(64));
        let other = format!("0x{}", "c".repeat(64));
        let records = vec![
            record("a", Some(&upper)),
            record("b", Some(&lower)),
            record("c", Some(&other)),
            record("d", None),
            record("e", None),
        ];
        assert_eq!(
            duplicate_claims(&records),
            1,
            "case-folded, and records without a hash never collide"
        );
        let check = ledger_check(&config(), None, &Ok(records));
        assert_eq!(check.status, Status::Warn);
        assert!(
            check
                .detail
                .contains("1 transaction(s) claimed more than once"),
            "{}",
            check.detail
        );
    }

    #[test]
    fn the_window_verdict_matches_what_a_scan_would_do_with_the_same_file() {
        // A claim that cannot be checked is a `fail` with the re-capture named:
        // scan exits 66 on exactly these, and doctor must not let the operator
        // find out mid-audit.
        for (probe, want) in [
            (WindowProbe::Unreadable("bad version".into()), Status::Fail),
            (WindowProbe::Foreign, Status::Fail),
            (
                WindowProbe::Records {
                    declared: 4,
                    actual: 3,
                },
                Status::Fail,
            ),
            (WindowProbe::Edited, Status::Fail),
            (WindowProbe::Stopped, Status::Fail),
            (
                WindowProbe::Finished {
                    from_block: 900,
                    to_block: 1000,
                    records: 4,
                },
                Status::Fail,
            ),
        ] {
            let check = window_check(&probe);
            assert_eq!(check.status, want, "{probe:?}");
            let fix = check.fix.as_deref().unwrap_or_default();
            assert!(
                fix.contains("recon capture") || fix.contains("ledger.path"),
                "{probe:?} names no action: {fix}"
            );
        }

        // A stopped capture is not "unclaimed": it is a known-incomplete file,
        // and answering `skip` would be the one reader disagreeing with `scan`
        // and `serve`, which both refuse it.
        let stopped = window_check(&WindowProbe::Stopped);
        assert!(stopped
            .fix
            .as_deref()
            .unwrap_or_default()
            .contains("--resume"));

        // A finished capture whose checkpoint was left behind is a different
        // question from a stopped one: the ledger is already complete and the
        // resume reads nothing, so the fix must not ask for a re-capture.
        let finished = window_check(&WindowProbe::Finished {
            from_block: 900,
            to_block: 1000,
            records: 4,
        });
        assert_eq!(finished.status, Status::Fail);
        assert!(
            finished.detail.contains("900..=1000 (4 records)"),
            "{}",
            finished.detail
        );
        let fix = finished.fix.as_deref().unwrap_or_default();
        assert!(
            fix.contains("--resume") && fix.contains("nothing is left to read"),
            "the fix must say the resume only removes the checkpoint: {fix}"
        );

        // "Nobody claimed anything" is not a failure: a gateway ledger and a
        // pre-feature ledger are both unclaimed, and a skip never votes.
        for probe in [WindowProbe::NotAFile, WindowProbe::Unclaimed] {
            let check = window_check(&probe);
            assert_eq!(check.status, Status::Skip, "{probe:?}");
            assert!(check.fix.is_none(), "a skip carries no fix: {probe:?}");
        }

        let proven = window_check(&WindowProbe::Proven {
            from_block: 900,
            to_block: 1000,
            records: 4,
        });
        assert_eq!(proven.status, Status::Ok);
        assert!(
            proven.detail.contains("900..=1000 (4 records)"),
            "{}",
            proven.detail
        );
    }

    /// The lock `capture` takes is invisible in every report and only shows up
    /// as a `73` if the operator happens to retry. It therefore has to be named
    /// here — with both readings, because a live capture and a killed one leave
    /// the same file behind and doctor cannot tell them apart.
    #[test]
    fn a_lock_on_the_ledger_is_a_warning_that_names_both_readings() {
        let free = lock_check(&LockProbe::Free {
            lock: "/data/ledger.jsonl.lock".into(),
        });
        assert_eq!(free.status, Status::Ok);
        assert!(free.detail.contains("free to write"), "{}", free.detail);
        assert!(free.fix.is_none(), "a pass carries no fix");

        let held = lock_check(&LockProbe::Held {
            lock: "/data/ledger.jsonl.lock".into(),
            pid: Some("pid 4242".into()),
        });
        assert_eq!(held.status, Status::Warn, "a lock may be legitimate");
        assert!(held.detail.contains("pid 4242"), "{}", held.detail);
        assert!(held.detail.contains("may be writing"), "{}", held.detail);
        let fix = held.fix.as_deref().unwrap_or_default();
        assert!(fix.contains("recon capture"), "{fix}");
        assert!(
            fix.contains("exit 73"),
            "the refusal it prevents must be named: {fix}"
        );

        // A lock whose content cannot be read is still a lock: the file decides,
        // the pid is only a hint.
        let unreadable = lock_check(&LockProbe::Held {
            lock: "/data/ledger.jsonl.lock".into(),
            pid: None,
        });
        assert_eq!(unreadable.status, Status::Warn);
        assert!(unreadable.fix.is_some());

        let remote = lock_check(&LockProbe::NotAFile);
        assert_eq!(remote.status, Status::Skip);
        assert!(remote.fix.is_none(), "a skip carries no fix");
    }

    #[test]
    fn resolve_reads_the_lock_beside_the_ledger_and_never_takes_it() {
        let dir = std::env::temp_dir().join(format!("recon_doctor_lock_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("temp dir: {e}"));
        let ledger = dir.join("ledger.jsonl");
        assert!(matches!(LockProbe::resolve(None), LockProbe::NotAFile));
        match LockProbe::resolve(Some(&ledger)) {
            LockProbe::Free { lock } => assert_eq!(lock, crate::capture::lock_path(&ledger)),
            other => panic!("expected a free lock, got {other:?}"),
        }
        let lock = crate::capture::lock_path(&ledger);
        std::fs::write(&lock, "pid 4242\n").unwrap_or_else(|e| panic!("write lock: {e}"));
        match LockProbe::resolve(Some(&ledger)) {
            LockProbe::Held { pid, .. } => assert_eq!(pid.as_deref(), Some("pid 4242")),
            other => panic!("expected a held lock, got {other:?}"),
        }
        // Resolving is read-only: the file is still exactly what the other
        // process wrote, and looking at it did not remove it.
        assert_eq!(
            std::fs::read_to_string(&lock).unwrap_or_default(),
            "pid 4242\n"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn binding_a_port_that_is_taken_is_reported_as_in_use() {
        let listener =
            TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| panic!("ephemeral port: {e}"));
        let taken = listener
            .local_addr()
            .unwrap_or_else(|e| panic!("bound address: {e}"))
            .to_string();
        assert_eq!(
            probe_bind(&taken),
            BindProbe::InUse(
                taken
                    .parse()
                    .unwrap_or_else(|e| panic!("ip:port literal: {e}"))
            )
        );
        drop(listener);
        assert!(matches!(probe_bind("127.0.0.1:0"), BindProbe::Free(_)));
        assert!(matches!(
            probe_bind("not a bind address"),
            BindProbe::Unusable(_)
        ));
    }

    #[tokio::test]
    async fn a_window_narrower_than_the_tick_is_a_failure_that_names_both_knobs() {
        let chain = crate::mock::in_memory(2368, 1000, Vec::new(), Vec::new());
        let mut config = config();
        config.server.watch = true;
        config.server.refresh_seconds = 3600;
        config.reconcile.window_minutes = 1;
        let check = window_coverage(&config, &chain, 1000).await;
        assert_eq!(check.status, Status::Fail);
        assert_eq!(check.name, "window.coverage");
        assert!(
            check.detail.contains("about 60s of blocks"),
            "{}",
            check.detail
        );
        assert!(check.detail.contains("never audited"), "{}", check.detail);
        let fix = check.fix.as_deref().unwrap_or_default();
        assert!(fix.contains("window_minutes to at least 60"), "{fix}");
        assert!(fix.contains("refresh_seconds to 60"), "{fix}");
    }

    #[tokio::test]
    async fn a_tiling_window_passes_and_a_poll_driven_service_has_no_window_to_tile() {
        let chain = crate::mock::in_memory(2368, 1000, Vec::new(), Vec::new());
        let mut config = config();
        config.server.watch = true;
        config.server.refresh_seconds = 30;
        assert_eq!(
            window_coverage(&config, &chain, 1000).await.status,
            Status::Ok
        );
        config.server.watch = false;
        config.server.refresh_seconds = 3600;
        config.reconcile.window_minutes = 1;
        let skipped = window_coverage(&config, &chain, 1000).await;
        assert_eq!(skipped.status, Status::Skip);
        assert!(skipped.fix.is_none(), "a skip must not carry a fix");
    }

    #[tokio::test]
    async fn the_lookback_is_sized_with_the_measured_block_time_when_alignment_is_off() {
        let chain = crate::mock::in_memory(2368, 1000, Vec::new(), Vec::new());
        let mut config = config();
        config.server.watch = true;
        config.server.refresh_seconds = 3600;
        config.reconcile.align_window = false;
        config.reconcile.search_lookback_blocks = 5;
        assert_eq!(
            window_coverage(&config, &chain, 1000).await.status,
            Status::Fail
        );
        config.reconcile.search_lookback_blocks = 400;
        let ok = window_coverage(&config, &chain, 1000).await;
        assert_eq!(ok.status, Status::Ok);
        assert!(ok.detail.contains("4800s of blocks"), "{}", ok.detail);
    }
}
