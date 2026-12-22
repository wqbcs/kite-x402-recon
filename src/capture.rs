//! Bootstrapping a ledger from the chain itself.
//!
//! A gateway is the usual source of ledger records, but when there is no
//! ledger yet — or when records were lost — the chain is the only surviving
//! witness. `recon capture` reads `Transfer` logs for the configured token
//! over a block range and writes them as a ledger file that `recon scan`
//! accepts unchanged.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::chain::{ChainClient, Transfer, TransferQuery};
use crate::error::{ReconError, Result};
use crate::model::{LedgerRecord, NetworkInfo};

/// How many blocks back to sample when measuring block time. 1000 blocks is
/// enough to smooth out bursts on a normal chain and cheap on any of them.
pub const BLOCK_TIME_SAMPLE: u64 = 1000;

/// Measure the chain's own block time in whole seconds.
///
/// A fixed lookback in blocks is meaningless without knowing how long a block
/// lasts: on Kite testnet (2026-11-23) blocks averaged 886 s, so 2000 blocks was
/// about 20 days rather than the ~7 hours the default assumed. Flooring a
/// sub-second average and rounding the derived block count up can only widen a
/// window, which is the safe direction for an audit.
pub async fn average_block_seconds<C>(chain: &C, tip: u64) -> Result<u64>
where
    C: ChainClient + Send + Sync + ?Sized,
{
    let span = BLOCK_TIME_SAMPLE.min(tip);
    if span == 0 {
        return Err(ReconError::Chain(
            "cannot measure block time at block 0".into(),
        ));
    }
    let tip_time = chain.block_timestamp(tip).await?;
    let old_time = chain.block_timestamp(tip - span).await?;
    Ok((tip_time.saturating_sub(old_time) / span).max(1))
}

/// Blocks needed to cover a wall-clock window at a measured block time.
///
/// `avg_block_seconds` must be at least 1; callers clamp a measured 0 or
/// sub-second average before calling. The result is rounded up: half a block
/// short would hide a transfer that settled right at the window edge.
pub fn blocks_for_window(window_minutes: u64, avg_block_seconds: u64) -> u64 {
    let seconds = window_minutes.saturating_mul(60);
    let per_block = avg_block_seconds.max(1);
    seconds.div_ceil(per_block).max(1)
}

/// Turn decoded transfers into ledger records.
///
/// `observed_at` is the capture time, not the payment time: `eth_getLogs` does
/// not expose a wall clock and block timestamps would cost one extra call per
/// block. The report therefore says when the evidence was read, and the
/// `tx_hash` is what ties the record back to its true settlement moment.
///
/// The chain and token the transfers were read from are stamped onto every
/// record. A captured ledger is evidence gathered from one specific chain; the
/// audit's cross-network guard refuses a record that names another chain or
/// token, and a record that names nothing would be judged against whatever
/// configuration happened to run later. Stamping provenance here keeps the
/// evidence self-describing instead of silently trusted.
///
/// Record ids are the lowercased transaction hash. A transaction can emit
/// several `Transfer` logs (batch payouts), so later collisions get a
/// `#2`, `#3` … suffix instead of silently overwriting the first one.
pub fn ledger_from_transfers(
    transfers: &[Transfer],
    observed_at: &str,
    chain_id: u64,
    token_address: &str,
    token_decimals: u8,
) -> Vec<LedgerRecord> {
    IdPool::new().records(
        transfers,
        observed_at,
        chain_id,
        token_address,
        token_decimals,
    )
}

/// Hands out ledger ids that are unique across every chunk of one capture.
///
/// A capture that reads a window in pieces, or resumes an interrupted one, may
/// meet the same transaction twice (a transaction with several `Transfer` logs
/// in different blocks, a resumed chunk boundary). Ids have to stay unique
/// across the whole file, not just inside one batch, or `scan` would read the
/// second copy as a duplicate claim and call an honest settlement a double
/// charge.
#[derive(Debug, Default)]
pub struct IdPool {
    used: HashSet<String>,
}

impl IdPool {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Seeds the pool with the ids an earlier (interrupted) run already wrote.
    #[must_use]
    pub fn with_existing<I: IntoIterator<Item = String>>(ids: I) -> Self {
        Self {
            used: ids.into_iter().collect(),
        }
    }

    /// Turns transfers into records, suffixing ids that are already taken.
    pub fn records(
        &mut self,
        transfers: &[Transfer],
        observed_at: &str,
        chain_id: u64,
        token_address: &str,
        token_decimals: u8,
    ) -> Vec<LedgerRecord> {
        let network = NetworkInfo {
            chain_id,
            token_address: token_address.trim().to_ascii_lowercase(),
            token_decimals,
        };
        let mut records = Vec::with_capacity(transfers.len());
        for transfer in transfers {
            let base = transfer.tx_hash.to_ascii_lowercase();
            let mut id = base.clone();
            let mut suffix = 1u32;
            while !self.used.insert(id.clone()) {
                suffix += 1;
                id = format!("{base}#{suffix}");
            }
            records.push(LedgerRecord {
                id,
                pay_to: transfer.to.clone(),
                payer: Some(transfer.from.clone()),
                amount_atomic: transfer.amount_atomic.to_string(),
                tx_hash: Some(transfer.tx_hash.clone()),
                observed_at: observed_at.to_string(),
                network: Some(network.clone()),
            });
        }
        records
    }
}

/// One capture run, as the caller resolved it.
#[derive(Debug, Clone)]
pub struct CapturePlan {
    /// Token contract whose `Transfer` logs are read.
    pub token: String,
    /// Receiver every transfer has to be paid to.
    pub receiver: String,
    pub from_block: u64,
    pub to_block: u64,
    /// Most transfers one query may return. Coming back with this many is read
    /// as "there may be more", never as a complete answer.
    pub limit: usize,
    /// First block still to read: `from_block` on a fresh run, the checkpoint's
    /// resume point otherwise.
    pub start_block: u64,
}

impl CapturePlan {
    fn query(&self, from_block: u64, to_block: u64) -> TransferQuery {
        TransferQuery {
            token: self.token.clone(),
            from: None,
            to: self.receiver.clone(),
            from_block,
            to_block,
            limit: self.limit,
        }
    }
}

/// What a capture actually did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CaptureStats {
    /// Queries issued, including the ones thrown away by a split.
    pub queries: usize,
    /// How often a full query was replaced by two smaller ones.
    pub splits: usize,
    pub transfers: usize,
}

/// A capture that could not be completed, and why.
#[derive(Debug)]
pub enum CaptureError {
    /// A chain call failed; the range can be retried.
    Chain(ReconError),
    /// A finished chunk could not be stored; nothing further was read.
    Store(ReconError),
    /// One block on its own holds at least `limit` transfers, so no block range
    /// can read it completely.
    Saturated { block: u64, limit: usize },
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Chain(error) => write!(f, "chain: {error}"),
            Self::Store(error) => write!(f, "store: {error}"),
            Self::Saturated { block, limit } => write!(
                f,
                "block {block} alone returned {limit} transfers, its query limit; \
                 raise --chunk-limit or capture that block by a narrower filter"
            ),
        }
    }
}

impl std::error::Error for CaptureError {}

/// Reads a block range in ascending block order, splitting any range whose
/// query comes back full.
///
/// `eth_getLogs` has no cursor: a node that returns `limit` logs for a range
/// leaves the caller unable to tell "that is all of them" from "that is the
/// cap". Treating a full page as incomplete and halving the range is the only
/// way to make the captured ledger provably complete — and a single block that
/// is full is reported as [`CaptureError::Saturated`] instead of being written
/// out short.
///
/// The sink is called once per completed chunk, in ascending block order, with
/// that chunk's transfers already sorted by block. A chunk is handed over only
/// after the previous one is stored, so a resumed run can trust `next_block`.
pub async fn capture_range<C, S>(
    chain: &C,
    plan: &CapturePlan,
    mut sink: S,
) -> std::result::Result<CaptureStats, CaptureError>
where
    C: ChainClient + Send + Sync + ?Sized,
    S: FnMut(u64, u64, &[Transfer]) -> Result<()>,
{
    if plan.limit < 2 {
        // A one-transfer page can never be read as complete: every block with a
        // transfer comes back full, and every block without one is indistinguishable
        // from a block the node refused to answer. Fail before touching the chain.
        return Err(CaptureError::Chain(ReconError::Config(
            "capture needs a page of at least 2 transfers; a page of 1 cannot tell a full block from a complete one".into(),
        )));
    }
    if plan.start_block > plan.to_block {
        return Ok(CaptureStats::default());
    }
    let mut stats = CaptureStats::default();
    let mut stack = vec![(plan.start_block, plan.to_block)];
    while let Some((from, to)) = stack.pop() {
        let mut transfers = chain
            .find_transfers(plan.query(from, to))
            .await
            .map_err(CaptureError::Chain)?;
        stats.queries += 1;
        if transfers.len() >= plan.limit {
            if from == to {
                return Err(CaptureError::Saturated {
                    block: from,
                    limit: plan.limit,
                });
            }
            let mid = from + (to - from) / 2;
            stats.splits += 1;
            tracing::warn!(
                from_block = from,
                to_block = to,
                limit = plan.limit,
                "capture query came back full; splitting the block range"
            );
            stack.push((mid + 1, to));
            stack.push((from, mid));
            continue;
        }
        transfers.sort_by(|a, b| {
            a.block_number
                .cmp(&b.block_number)
                .then_with(|| a.tx_hash.cmp(&b.tx_hash))
        });
        sink(from, to, &transfers).map_err(CaptureError::Store)?;
        stats.transfers += transfers.len();
    }
    Ok(stats)
}

/// Serialised form of `capture --resume` state, written beside the output file.
///
/// Version 2 additionally names the bytes written so far (`ledger_digest`). A
/// record count says how many records the prefix holds, not which bytes they
/// were: rewriting one record in place, or replacing the file with another
/// capture that happens to hold as many records, leaves the count matching while
/// the file holds something the capture never wrote. The resumed run would then
/// finish over those bytes and write a window that certifies them, so the
/// tampered prefix would come out wearing the capture's own proof.
pub const CHECKPOINT_VERSION: u32 = 2;

/// Path of the checkpoint that belongs to a capture's output file.
#[must_use]
pub fn checkpoint_path(out: &std::path::Path) -> std::path::PathBuf {
    let mut name = out
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(".checkpoint.json");
    out.with_file_name(name)
}

/// The inputs a capture was started with, so a resume cannot silently mix two
/// different questions into one ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureCheckpoint {
    pub version: u32,
    pub chain_id: u64,
    pub token: String,
    pub receiver: String,
    pub from_block: u64,
    pub to_block: u64,
    pub limit: usize,
    /// Next block to read; `to_block + 1` once the range is done.
    pub next_block: u64,
    /// Records already written to the output file.
    pub records: usize,
    /// Digest of the exact bytes of the output file after the last stored chunk,
    /// in the `sha256:<hex>` form [`crate::fingerprint::sha256_hex`] produces.
    ///
    /// `default` keeps a version 1 checkpoint parseable, so the version check
    /// reports the upgrade instead of a missing field; an empty digest is never
    /// accepted for a resume.
    #[serde(default)]
    pub ledger_digest: String,
}

impl CaptureCheckpoint {
    #[must_use]
    pub fn new(plan: &CapturePlan, chain_id: u64) -> Self {
        Self {
            version: CHECKPOINT_VERSION,
            chain_id,
            token: plan.token.trim().to_ascii_lowercase(),
            receiver: plan.receiver.trim().to_ascii_lowercase(),
            from_block: plan.from_block,
            to_block: plan.to_block,
            limit: plan.limit,
            next_block: plan.start_block,
            records: 0,
            ledger_digest: String::new(),
        }
    }

    /// Names the first input that differs, or `None` when this checkpoint
    /// describes exactly this run.
    #[must_use]
    pub fn conflict_with(&self, plan: &CapturePlan, chain_id: u64) -> Option<String> {
        let differing = [
            ("chain_id", self.chain_id != chain_id),
            ("token", !self.token.eq_ignore_ascii_case(plan.token.trim())),
            (
                "receiver",
                !self.receiver.eq_ignore_ascii_case(plan.receiver.trim()),
            ),
            ("from_block", self.from_block != plan.from_block),
            ("to_block", self.to_block != plan.to_block),
            // `limit` is deliberately not an input here: it says how coarsely we
            // ask, not which window we are asking about. Every stored chunk came
            // back short of its page, so it is complete regardless of the page
            // size; after a `Saturated` refusal the operator's only remedy is a
            // larger page, and forcing a re-read of the whole window would throw
            // away the blocks that were already read honestly.
        ];
        differing
            .iter()
            .find(|(_, differs)| *differs)
            .map(|(name, _)| {
                format!(
                    "the checkpoint was written for a different {name}; \
                     finish that capture or start a new output file"
                )
            })
    }

    /// Whether every block has been read.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.next_block > self.to_block
    }
}

/// Render records as the JSONL format `ledger.kind = "file"` reads.
pub fn to_jsonl(records: &[LedgerRecord]) -> Result<String> {
    let mut out = String::new();
    for record in records {
        let line = serde_json::to_string(record)?;
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

/// Serialised form of the window a captured ledger proves complete.
///
/// Version 2 additionally names the exact bytes of the ledger. A record count
/// alone cannot tell a captured ledger from one edited after the capture:
/// rewriting a record, or swapping in another capture that happens to hold as
/// many records, keeps the count and the declared window intact while changing
/// which blocks the file actually speaks for.
pub const WINDOW_VERSION: u32 = 2;

/// Path of the provenance file that belongs to a captured ledger.
#[must_use]
pub fn window_path(out: &std::path::Path) -> std::path::PathBuf {
    let mut name = out
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(".window.json");
    out.with_file_name(name)
}

/// Path of the write lock that belongs to a captured ledger.
///
/// `capture` appends chunk by chunk and updates the checkpoint behind the bytes,
/// so two runs pointed at one path do not merely overwrite each other: they
/// interleave records from two questions and counters that describe neither. The
/// digest and the count then describe a file neither run wrote, which is exactly
/// what every reader in this crate refuses to notice later.
#[must_use]
pub fn lock_path(out: &std::path::Path) -> std::path::PathBuf {
    let mut name = out
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(".lock");
    out.with_file_name(name)
}

/// What a captured ledger can speak for: the blocks it read end to end, and the
/// question it read them for.
///
/// The JSONL alone cannot say this. Its records name the blocks they landed in,
/// but "no transfer in this block" and "nobody ever captured this block" produce
/// the same file once the ledger leaves the machine that wrote it — so a report
/// that names `700..1000` over a ledger only proved for `900..1000` would call
/// the unwatched blocks clean without any evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerWindow {
    /// Format version, so an older sidecar is refused rather than misread.
    pub version: u32,
    pub chain_id: u64,
    pub token: String,
    pub receiver: String,
    /// First block read end to end.
    pub from_block: u64,
    /// Last block read end to end.
    pub to_block: u64,
    /// Records the ledger holds, so a truncated file is noticed.
    pub records: usize,
    /// Digest of the exact ledger bytes, in the `sha256:<hex>` form
    /// [`crate::fingerprint::sha256_hex`] produces.
    ///
    /// [`write_window`] fills it from the file it is written beside, so it
    /// cannot disagree with the ledger at capture time; [`ledger_matches`]
    /// re-checks it before a window is believed. The record count above cannot
    /// do that job: an edited ledger that still holds as many records passes it.
    pub ledger_digest: String,
}

impl LedgerWindow {
    /// The window `plan` was read over, once the run finished.
    ///
    /// The digest is left empty here and filled by [`write_window`], the only
    /// code that can see the finished file.
    #[must_use]
    pub fn new(plan: &CapturePlan, chain_id: u64, records: usize) -> Self {
        Self {
            version: WINDOW_VERSION,
            chain_id,
            token: plan.token.trim().to_ascii_lowercase(),
            receiver: plan.receiver.trim().to_ascii_lowercase(),
            from_block: plan.from_block,
            to_block: plan.to_block,
            records,
            ledger_digest: String::new(),
        }
    }

    /// Whether this sidecar answers the same question as `chain_id`/`token`/`receiver`.
    #[must_use]
    pub fn describes(&self, chain_id: u64, token: &str, receiver: &str) -> bool {
        self.chain_id == chain_id
            && self.token.eq_ignore_ascii_case(token.trim())
            && self.receiver.eq_ignore_ascii_case(receiver.trim())
    }
}

/// Writes the provenance beside `out`, through a temporary file so a reader
/// cannot observe half a sidecar.
///
/// The digest is taken from `out` here rather than passed in, so the sidecar
/// and the ledger it describes cannot be written from two different values.
pub fn write_window(out: &std::path::Path, window: &LedgerWindow) -> Result<()> {
    let window = LedgerWindow {
        ledger_digest: ledger_digest(out)?,
        ..window.clone()
    };
    let path = window_path(out);
    let mut temp = path.clone().into_os_string();
    temp.push(".tmp");
    let temp = std::path::PathBuf::from(temp);
    std::fs::write(&temp, serde_json::to_vec_pretty(&window)?)?;
    std::fs::rename(&temp, &path)?;
    Ok(())
}

/// The `sha256:<hex>` digest of a file's bytes.
///
/// Public because three readers now compare it: the window written at the end of
/// a capture, `scan`/`serve`/`doctor` checking that window, and a resume checking
/// that the prefix it is about to continue is the one this capture wrote.
pub fn ledger_digest(path: &std::path::Path) -> Result<String> {
    Ok(crate::fingerprint::sha256_hex(&std::fs::read(path)?))
}

/// Whether a digest string is a usable `sha256:<64 hex>` claim.
///
/// Anything else — empty, another algorithm, the wrong length, non-hex — cannot
/// name bytes, so a reader must refuse it rather than compare it.
#[must_use]
pub fn is_usable_digest(digest: &str) -> bool {
    let hex = digest
        .strip_prefix(crate::fingerprint::PREFIX)
        .unwrap_or_default();
    hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether the ledger on disk is the exact file `window` was written for.
///
/// A window is a statement about the bytes that were read. Once those bytes
/// change — a record rewritten, a line replaced, another capture copied over
/// the path — the statement describes a file that no longer exists, even when
/// the replacement holds the same number of records.
pub fn ledger_matches(out: &std::path::Path, window: &LedgerWindow) -> Result<bool> {
    Ok(ledger_digest(out)? == window.ledger_digest)
}

/// Counts the records a JSONL ledger holds, so a window that declares how many
/// it wrote can be checked against the file actually there.
pub fn count_records(path: &std::path::Path) -> std::result::Result<usize, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(text.lines().filter(|line| !line.trim().is_empty()).count())
}

/// Reads the provenance beside `out`.
///
/// `Ok(None)` means the ledger has none — a ledger written before this sidecar
/// existed, or one from a gateway rather than a capture. `Err` names why a
/// sidecar that *is* there cannot be trusted, so a judge can refuse instead of
/// assuming the wider window.
pub fn read_window(out: &std::path::Path) -> std::result::Result<Option<LedgerWindow>, String> {
    let path = window_path(out);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let window: LedgerWindow = serde_json::from_str(&text)
        .map_err(|e| format!("{} is not a ledger window ({e})", path.display()))?;
    if window.version != WINDOW_VERSION {
        return Err(format!(
            "{} was written by window version {}; this build reads version {}",
            path.display(),
            window.version,
            WINDOW_VERSION
        ));
    }
    // A sidecar without a digest cannot say which bytes it certified, which is
    // the whole point of version 2; refuse it rather than accept a window that
    // may describe a different file.
    if !is_usable_digest(&window.ledger_digest) {
        return Err(format!(
            "{} does not name the ledger bytes it was written for",
            path.display()
        ));
    }
    Ok(Some(window))
}

#[cfg(test)]
mod tests {
    use super::{average_block_seconds, blocks_for_window, ledger_from_transfers, to_jsonl};
    use crate::chain::Transfer;
    use crate::mock::{in_memory, MOCK_BLOCK_SECONDS};

    const PAYER: &str = "0x4444444444444444444444444444444444444444";
    const PAY_TO: &str = "0x2222222222222222222222222222222222222222";
    const HASH: &str = "0x1111111111111111111111111111111111111111111111111111111111111111";
    const TOKEN: &str = "0x00000000000000000000000000000000000000aa";

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map(|rt| rt.block_on(future))
            .unwrap_or_else(|e| panic!("runtime: {e}"))
    }

    #[test]
    fn measured_block_time_matches_the_fixture_clock() {
        let chain = in_memory(2368, 1000, vec![], vec![]);
        let seconds = block_on(average_block_seconds(&chain, 1000));
        let seconds = match seconds {
            Ok(seconds) => seconds,
            Err(e) => panic!("measurement failed: {e}"),
        };
        assert_eq!(seconds, MOCK_BLOCK_SECONDS);
    }

    #[test]
    fn measurement_refuses_block_zero() {
        let chain = in_memory(2368, 0, vec![], vec![]);
        assert!(block_on(average_block_seconds(&chain, 0)).is_err());
    }

    fn transfer(hash: &str, amount: u128) -> Transfer {
        Transfer {
            tx_hash: hash.to_string(),
            block_number: 990,
            from: PAYER.to_string(),
            to: PAY_TO.to_string(),
            amount_atomic: amount,
        }
    }

    #[test]
    fn window_converts_to_blocks() {
        // 60 minutes at 12 s/block is 300 blocks; 61 minutes rounds up.
        assert_eq!(blocks_for_window(60, 12), 300);
        assert_eq!(blocks_for_window(61, 12), 305);
        // Degenerate averages must not divide by zero or return an empty range.
        assert_eq!(blocks_for_window(1, 0), 60);
        assert_eq!(blocks_for_window(0, 12), 1);
    }

    #[test]
    fn transfers_become_records() {
        let records = ledger_from_transfers(
            &[transfer(HASH, 10_000)],
            "2026-11-22T16:00:00Z",
            2368,
            TOKEN,
            18,
        );
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].id, HASH);
        assert_eq!(records[0].amount_atomic, "10000");
        assert_eq!(records[0].pay_to, PAY_TO);
        assert_eq!(records[0].payer.as_deref(), Some(PAYER));
        assert_eq!(records[0].observed_at, "2026-11-22T16:00:00Z");
        // Provenance travels with the evidence: chain, token and decimals.
        let network = records[0]
            .network
            .as_ref()
            .unwrap_or_else(|| panic!("captured record has no network"));
        assert_eq!(network.chain_id, 2368);
        assert_eq!(network.token_address, TOKEN);
        assert_eq!(network.token_decimals, 18);
    }

    #[test]
    fn captured_token_address_is_normalised() {
        // Config values are hand-written; a checksummed or padded address must
        // not leak into the ledger, where the audit compares it to the token it
        // reads with `eq_ignore_ascii_case` on trimmed input.
        let records = ledger_from_transfers(
            &[transfer(HASH, 10_000)],
            "2026-11-22T16:00:00Z",
            2368,
            "  0x00000000000000000000000000000000000000AA ",
            18,
        );
        let network = records[0]
            .network
            .as_ref()
            .unwrap_or_else(|| panic!("no network"));
        assert_eq!(network.token_address, TOKEN);
    }

    #[test]
    fn ids_stay_unique_for_batch_transfers() {
        let records = ledger_from_transfers(
            &[transfer(HASH, 10_000), transfer(HASH, 20_000)],
            "2026-11-22T16:00:00Z",
            2368,
            TOKEN,
            18,
        );
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].id, HASH);
        assert_eq!(records[1].id, format!("{HASH}#2"));
        assert_ne!(records[0].id, records[1].id);
    }

    #[test]
    fn jsonl_round_trips_through_the_file_ledger_shape() {
        let records = ledger_from_transfers(
            &[transfer(HASH, 10_000)],
            "2026-11-22T16:00:00Z",
            2368,
            TOKEN,
            18,
        );
        let text = match to_jsonl(&records) {
            Ok(text) => text,
            Err(e) => panic!("render failed: {e}"),
        };
        assert_eq!(text.lines().count(), 1);
        let parsed: crate::model::LedgerRecord = match serde_json::from_str(text.trim()) {
            Ok(record) => record,
            Err(e) => panic!("captured line is not a ledger record: {e}"),
        };
        assert_eq!(parsed.id, HASH);
    }

    // ---- chunked capture ---------------------------------------------------

    use super::{capture_range, CaptureCheckpoint, CaptureError, CapturePlan, IdPool};
    use crate::error::ReconError;

    fn transfer_at(hash: &str, block: u64) -> Transfer {
        Transfer {
            tx_hash: hash.to_string(),
            block_number: block,
            from: PAYER.to_string(),
            to: PAY_TO.to_string(),
            amount_atomic: 1_000,
        }
    }

    fn plan(start_block: u64, limit: usize) -> CapturePlan {
        CapturePlan {
            token: TOKEN.to_string(),
            receiver: PAY_TO.to_string(),
            from_block: 1,
            to_block: 100,
            limit,
            start_block,
        }
    }

    #[test]
    fn a_full_query_is_split_instead_of_written_short() {
        // Three transfers, a two-transfer page: a page that comes back full may
        // hide more, so the range is halved until every answer is short of the
        // page — the only reading of `eth_getLogs` that can claim completeness.
        let chain = in_memory(
            2368,
            100,
            vec![],
            vec![
                transfer_at("0x10", 10),
                transfer_at("0x20", 20),
                transfer_at("0x30", 30),
            ],
        );
        let mut chunks: Vec<(u64, u64, Vec<u64>)> = Vec::new();
        let stats = match block_on(capture_range(&chain, &plan(1, 2), |from, to, transfers| {
            chunks.push((from, to, transfers.iter().map(|t| t.block_number).collect()));
            Ok(())
        })) {
            Ok(stats) => stats,
            Err(e) => panic!("capture failed: {e}"),
        };
        assert_eq!(stats.transfers, 3, "every transfer must be captured once");
        assert!(stats.splits >= 2, "a full page must be halved: {stats:?}");
        assert_eq!(
            stats.queries,
            stats.splits + chunks.len(),
            "every split spends one full query"
        );
        let blocks: Vec<u64> = chunks
            .iter()
            .flat_map(|(_, _, block)| block.clone())
            .collect();
        assert_eq!(
            blocks,
            vec![10, 20, 30],
            "chunks must arrive in block order"
        );
        // The chunks must also tile the requested range without a gap: a hole
        // would be a window nobody read and nobody would notice.
        let mut expected_from = 1;
        for (from, to, _) in &chunks {
            assert_eq!(*from, expected_from, "gap before block {from}: {chunks:?}");
            assert!(from <= to);
            expected_from = to + 1;
        }
        assert_eq!(
            expected_from, 101,
            "the last chunk must reach to_block: {chunks:?}"
        );
    }

    #[test]
    fn a_page_too_small_to_judge_is_refused_before_the_chain() {
        let chain = in_memory(2368, 100, vec![], vec![transfer_at("0x10", 50)]);
        match block_on(capture_range(&chain, &plan(1, 1), |_, _, _| Ok(()))) {
            Err(CaptureError::Chain(ReconError::Config(message))) => {
                assert!(message.contains("at least 2"), "{message}");
            }
            Err(e) => panic!("wrong failure: {e}"),
            Ok(stats) => panic!("a one-transfer page must be refused: {stats:?}"),
        }
    }

    #[test]
    fn a_block_that_alone_fills_the_page_is_reported_not_dropped() {
        let chain = in_memory(
            2368,
            100,
            vec![],
            vec![transfer_at("0x10", 50), transfer_at("0x11", 50)],
        );
        let mut stored = 0usize;
        let outcome = block_on(capture_range(&chain, &plan(1, 2), |_, _, transfers| {
            stored += transfers.len();
            Ok(())
        }));
        match outcome {
            Err(CaptureError::Saturated { block, limit }) => {
                assert_eq!((block, limit), (50, 2));
            }
            Err(e) => panic!("wrong failure: {e}"),
            Ok(stats) => panic!("a short page must not pass for a complete one: {stats:?}"),
        }
        assert_eq!(
            stored, 0,
            "nothing may be written from a range that cannot be read"
        );
    }

    #[test]
    fn a_resume_starts_at_the_checkpoint_block() {
        let chain = in_memory(
            2368,
            100,
            vec![],
            vec![transfer_at("0x10", 10), transfer_at("0x30", 30)],
        );
        let mut seen: Vec<u64> = Vec::new();
        let stats = match block_on(capture_range(&chain, &plan(25, 500), |_, _, transfers| {
            seen.extend(transfers.iter().map(|t| t.block_number));
            Ok(())
        })) {
            Ok(stats) => stats,
            Err(e) => panic!("capture failed: {e}"),
        };
        assert_eq!(seen, vec![30], "blocks before the resume point stay read");
        assert_eq!(stats.transfers, 1);
    }

    #[test]
    fn ids_stay_unique_across_chunks() {
        // A transaction with two Transfer logs can straddle a chunk boundary;
        // the second id must not collide with the first or `scan` reads an
        // honest settlement as a duplicate claim.
        let mut pool = IdPool::new();
        let first = pool.records(
            &[transfer_at(HASH, 10)],
            "2026-11-22T16:00:00Z",
            2368,
            TOKEN,
            18,
        );
        let second = pool.records(
            &[transfer_at(HASH, 11)],
            "2026-11-22T16:00:00Z",
            2368,
            TOKEN,
            18,
        );
        assert_eq!(first[0].id, HASH.to_ascii_lowercase());
        assert_eq!(second[0].id, format!("{}#2", HASH.to_ascii_lowercase()));
    }

    #[test]
    fn a_checkpoint_refuses_a_different_question() {
        let plan = plan(1, 500);
        let checkpoint = CaptureCheckpoint::new(&plan, 2368);
        assert_eq!(checkpoint.conflict_with(&plan, 2368), None);
        assert!(!checkpoint.is_complete());

        let other_receiver = CapturePlan {
            receiver: "0x9999999999999999999999999999999999999999".to_string(),
            ..plan.clone()
        };
        let conflict = checkpoint
            .conflict_with(&other_receiver, 2368)
            .unwrap_or_default();
        assert!(conflict.contains("receiver"), "{conflict}");
        let conflict = checkpoint.conflict_with(&plan, 9999).unwrap_or_default();
        assert!(conflict.contains("chain_id"), "{conflict}");

        // A larger page is how the operator answers a `Saturated` refusal, so it
        // must resume the blocks already stored instead of demanding a re-read.
        let wider_page = CapturePlan {
            limit: plan.limit * 4,
            ..plan.clone()
        };
        assert_eq!(checkpoint.conflict_with(&wider_page, 2368), None);

        let done = CaptureCheckpoint {
            next_block: 101,
            ..checkpoint
        };
        assert!(done.is_complete());
    }

    #[test]
    fn the_checkpoint_sits_beside_the_output() {
        let path = super::checkpoint_path(std::path::Path::new("captured.jsonl"));
        assert_eq!(path, std::path::Path::new("captured.jsonl.checkpoint.json"));
    }

    #[test]
    fn a_checkpoint_carries_the_digest_of_its_bytes() {
        // A fresh checkpoint names no bytes yet: nothing has been written, so a
        // resume that finds one has to refuse rather than assume the prefix.
        let plan = plan(900, 500);
        let checkpoint = super::CaptureCheckpoint::new(&plan, 2368);
        assert_eq!(checkpoint.ledger_digest, "");
        assert!(!super::is_usable_digest(&checkpoint.ledger_digest));

        // The digest survives the round trip the file goes through, which is what
        // lets a later resume compare it against the bytes on disk.
        let digest = crate::fingerprint::sha256_hex(b"{}\n");
        let named = super::CaptureCheckpoint {
            ledger_digest: digest.clone(),
            ..checkpoint
        };
        let text = match serde_json::to_string(&named) {
            Ok(text) => text,
            Err(e) => panic!("cannot serialise: {e}"),
        };
        let back: super::CaptureCheckpoint = match serde_json::from_str(&text) {
            Ok(back) => back,
            Err(e) => panic!("cannot parse back ({e}): {text}"),
        };
        assert_eq!(back, named);
    }

    #[test]
    fn a_version_one_checkpoint_parses_so_the_version_check_can_speak() {
        // A checkpoint from the build that only counted records still parses, so
        // the resume answers "written by version 1; this build reads version 2"
        // instead of a missing-field error, and its empty digest is unusable.
        let text = r#"{"version":1,"chain_id":2368,"token":"0xaa","receiver":"0xbb","from_block":900,"to_block":1000,"limit":500,"next_block":995,"records":1}"#;
        let back: super::CaptureCheckpoint = match serde_json::from_str(text) {
            Ok(back) => back,
            Err(e) => panic!("version 1 checkpoint no longer parses ({e}): {text}"),
        };
        assert_eq!(back.version, 1);
        assert_ne!(back.version, super::CHECKPOINT_VERSION);
        assert!(!super::is_usable_digest(&back.ledger_digest));
    }

    #[test]
    fn only_a_sha256_shape_counts_as_naming_bytes() {
        let good = crate::fingerprint::sha256_hex(b"prefix");
        assert!(super::is_usable_digest(&good));
        for bad in [
            "",
            "sha256:",
            "sha256:abc",
            // 64 hex characters of the wrong algorithm.
            "md5:0000000000000000000000000000000000000000000000000000000000000000",
            // Right prefix, right length, one character that is not hex.
            "sha256:000000000000000000000000000000000000000000000000000000000000000g",
            // Right prefix, one character short.
            "sha256:000000000000000000000000000000000000000000000000000000000000000",
        ] {
            assert!(!super::is_usable_digest(bad), "accepted {bad:?}");
        }
    }
}
