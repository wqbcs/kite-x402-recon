//! Push the flips out instead of waiting to be asked.
//!
//! `GET /api/v1/changes` answers "what moved" — but only to whoever asks. That is
//! still a pull: the person on call learns about a `pending → mismatched` flip
//! when they next poll, which is the failure mode the change feed exists to
//! remove. This module posts the events of a run pair to a webhook as soon as the
//! pair exists.
//!
//! What counts as worth waking someone up:
//!
//! * every `flipped` event — a record that answered differently than last run;
//! * an `appeared` event only when its outcome is already bad (`mismatched`,
//!   `failed`, `unknown`). A new invoice that reads `matched` or `pending` is
//!   business as usual; alerting on it would bury the flips under payment
//!   traffic, and a feed nobody reads is the same as no feed.
//!
//! Three limits are deliberate and documented rather than papered over:
//!
//! * **Delivery never changes an audit answer.** The report is computed, cached
//!   and returned before a delivery is attempted; a webhook that is down costs a
//!   counter and a log line, never a failed reconcile.
//! * **The queue is this process's memory.** It is not persisted: a restart drops
//!   pending deliveries. A store that claims durability here would be a second
//!   source of truth for "did we tell anyone", which is worse than best effort.
//! * **The webhook URL is the credential** (the Slack/Discord model), so a
//!   non-loopback URL has to be `https` — see `config::validate`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::Serialize;

use crate::changes::{ChangeEvent, ChangeKind, ChangeSet};
use crate::model::Outcome;

/// Attempts per delivery before giving up, when the run pair has events.
pub const DEFAULT_MAX_ATTEMPTS: u32 = 3;
/// Upper bound on one HTTP attempt.
pub const DEFAULT_TIMEOUT_SECONDS: u64 = 5;

/// Where to post, and how hard to try.
#[derive(Debug, Clone)]
pub struct AlertConfig {
    /// Empty means disabled; the caller converts that to `None` before building
    /// a notifier, so a notifier always has somewhere to post.
    pub url: String,
    pub max_attempts: u32,
    pub timeout: Duration,
}

impl AlertConfig {
    /// A notifier configuration, or `None` when no URL is set.
    pub fn from_parts(url: &str, max_attempts: u32, timeout: Duration) -> Option<Self> {
        let url = url.trim();
        (!url.is_empty()).then(|| Self {
            url: url.to_owned(),
            max_attempts: max_attempts.max(1),
            timeout,
        })
    }
}

/// What one dispatch did, so the caller can count and log it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// Nothing in this pair was worth sending.
    Nothing,
    /// This pair was already sent by this process.
    AlreadySent,
    /// Posted successfully, with the receiver's status code.
    Sent { status: u16 },
    /// Every attempt failed; the string is the last failure.
    Failed { error: String },
}

impl Delivery {
    /// Short label for the `result` metric label.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::AlreadySent => "already_sent",
            Self::Sent { .. } => "sent",
            Self::Failed { .. } => "failed",
        }
    }

    /// Error text worth logging, if this delivery failed.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        match self {
            Self::Failed { error } => Some(error),
            _ => None,
        }
    }
}

/// One event as the receiver sees it.
#[derive(Debug, Clone, Serialize)]
pub struct AlertEvent {
    pub event_id: String,
    pub kind: ChangeKind,
    pub record_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tx_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Outcome>,
    pub after: Outcome,
    pub reason: String,
}

/// The POST body.
///
/// `text` is the field Slack and Discord render for incoming webhooks; the rest
/// is there so a receiver that wants structure does not have to parse prose.
#[derive(Debug, Clone, Serialize)]
pub struct AlertPayload {
    pub text: String,
    /// Constant so a receiver can route on it without guessing.
    pub event: &'static str,
    pub chain_id: u64,
    pub since: String,
    pub latest: String,
    pub chain_tip: u64,
    pub generated_at: String,
    pub window_minutes: u64,
    pub flips: usize,
    pub appeared: usize,
    pub events: Vec<AlertEvent>,
}

impl AlertPayload {
    /// Build the payload for a change set, or `None` when nothing warrants an
    /// alert.
    #[must_use]
    pub fn for_changes(set: &ChangeSet) -> Option<Self> {
        let events = set
            .changes
            .iter()
            .filter(|change| worth_alerting(change))
            .map(|change| AlertEvent {
                event_id: change.event_id.clone(),
                kind: change.kind,
                record_id: change.record_id.clone(),
                tx_hash: change.tx_hash.clone(),
                before: change.before,
                after: change.after,
                reason: change.reason.clone(),
            })
            .collect::<Vec<_>>();
        if events.is_empty() {
            return None;
        }
        let flips = events
            .iter()
            .filter(|event| event.kind == ChangeKind::Flipped)
            .count();
        let appeared = events.len() - flips;
        Some(Self {
            text: summary_line(&events, set),
            event: "recon.flip",
            chain_id: set.chain_id,
            since: set.since.clone(),
            latest: set.latest.clone(),
            chain_tip: set.chain_tip,
            generated_at: set.generated_at.clone(),
            window_minutes: set.window_minutes,
            flips,
            appeared,
            events,
        })
    }
}

/// A flip always matters; an appearance only when it already reads badly.
fn worth_alerting(change: &ChangeEvent) -> bool {
    match change.kind {
        ChangeKind::Flipped => true,
        ChangeKind::Appeared => matches!(
            change.after,
            Outcome::Mismatched | Outcome::Failed | Outcome::Unknown
        ),
    }
}

/// One line for a human: what changed, on which chain, and the first few details.
fn summary_line(events: &[AlertEvent], set: &ChangeSet) -> String {
    const INLINE: usize = 5;
    let mut text = format!(
        "recon: {} change{} on chain {} ({}→{})",
        events.len(),
        if events.len() == 1 { "" } else { "s" },
        set.chain_id,
        set.since,
        set.latest
    );
    for event in events.iter().take(INLINE) {
        text.push_str("; ");
        text.push_str(&event.record_id);
        match (event.before, event.after) {
            (Some(before), after) => {
                text.push(' ');
                text.push_str(outcome_label(before));
                text.push('→');
                text.push_str(outcome_label(after));
            }
            (None, after) => {
                text.push_str(" new ");
                text.push_str(outcome_label(after));
            }
        }
        if !event.reason.is_empty() {
            text.push_str(": ");
            text.push_str(&event.reason);
        }
    }
    if events.len() > INLINE {
        text.push_str(&format!(" (+{} more)", events.len() - INLINE));
    }
    text
}

fn outcome_label(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Matched => "matched",
        Outcome::Pending => "pending",
        Outcome::Mismatched => "mismatched",
        Outcome::Failed => "failed",
        Outcome::Unknown => "unknown",
    }
}

/// Posts change sets to one webhook, at most once per run pair.
#[derive(Debug)]
pub struct AlertNotifier {
    client: reqwest::Client,
    url: String,
    max_attempts: u32,
    backoff: Duration,
    /// The pair already posted by this process. One entry, because a pair is
    /// dispatched once when its run is produced; it exists to make a repeated
    /// dispatch a no-op instead of a second page.
    last_pair: std::sync::Mutex<Option<(String, String)>>,
    sent: AtomicU64,
    failed: AtomicU64,
    skipped: AtomicU64,
}

impl AlertNotifier {
    /// Build a notifier for `config`.
    ///
    /// The HTTP client is created here with the delivery timeout, so a receiver
    /// that accepts a connection and then stalls costs one timeout per attempt
    /// rather than a task that never finishes.
    pub fn new(config: &AlertConfig) -> Result<Self, reqwest::Error> {
        let client = reqwest::Client::builder().timeout(config.timeout).build()?;
        Ok(Self {
            client,
            url: config.url.clone(),
            max_attempts: config.max_attempts,
            backoff: Duration::from_millis(200),
            last_pair: std::sync::Mutex::new(None),
            sent: AtomicU64::new(0),
            failed: AtomicU64::new(0),
            skipped: AtomicU64::new(0),
        })
    }

    /// Deliveries that reached the receiver.
    pub fn sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    /// Deliveries that exhausted their attempts.
    pub fn failed(&self) -> u64 {
        self.failed.load(Ordering::Relaxed)
    }

    /// Pairs that were not worth sending, or had already been sent.
    pub fn skipped(&self) -> u64 {
        self.skipped.load(Ordering::Relaxed)
    }

    /// Post the alertable events of one run pair, retrying a failed attempt with
    /// exponential backoff. Never returns an error to the caller: this runs after
    /// the answer is already on its way, and a dead receiver must not be able to
    /// make an audit look failed.
    pub async fn dispatch(&self, set: &ChangeSet) -> Delivery {
        let Some(payload) = AlertPayload::for_changes(set) else {
            self.skipped.fetch_add(1, Ordering::Relaxed);
            return Delivery::Nothing;
        };
        let pair = (set.since.clone(), set.latest.clone());
        {
            let mut last = self
                .last_pair
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if last.as_ref() == Some(&pair) {
                self.skipped.fetch_add(1, Ordering::Relaxed);
                return Delivery::AlreadySent;
            }
            // Marked before the attempt: the pair is settled either way, and the
            // next run produces its own pair with the current state.
            *last = Some(pair);
        }

        let mut delay = self.backoff;
        let mut last_error = String::new();
        for attempt in 1..=self.max_attempts {
            match self.client.post(&self.url).json(&payload).send().await {
                Ok(response) if response.status().is_success() => {
                    self.sent.fetch_add(1, Ordering::Relaxed);
                    return Delivery::Sent {
                        status: response.status().as_u16(),
                    };
                }
                Ok(response) => {
                    last_error = format!("receiver answered {}", response.status());
                }
                Err(e) => {
                    last_error = format!("request failed: {e}");
                }
            }
            if attempt < self.max_attempts {
                tokio::time::sleep(delay).await;
                delay = delay.saturating_mul(2);
            }
        }
        self.failed.fetch_add(1, Ordering::Relaxed);
        Delivery::Failed { error: last_error }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{ChangeSet, ChangeSummary};
    use std::sync::{Arc, Mutex};

    fn event(id: &str, composition: (Option<Outcome>, Outcome)) -> ChangeEvent {
        let (before, after) = composition;
        ChangeEvent {
            event_id: format!("r1:r2:{id}"),
            kind: if before.is_some() {
                ChangeKind::Flipped
            } else {
                ChangeKind::Appeared
            },
            record_id: id.to_string(),
            tx_hash: None,
            before,
            after,
            reason: format!("{} now", outcome_label(after)),
        }
    }

    fn set(events: Vec<ChangeEvent>) -> ChangeSet {
        ChangeSet {
            mode: "mock".to_string(),
            chain_id: 2368,
            since: "r1".to_string(),
            latest: "r2".to_string(),
            generated_at: "2026-12-03T00:00:00Z".to_string(),
            chain_tip: 1000,
            window_minutes: 60,
            summary: ChangeSummary {
                changes: events.len(),
                records_before: 2,
                records_after: 3,
                ..ChangeSummary::default()
            },
            changes: events,
        }
    }

    /// Answer the next `statuses.len()` requests, one status each, recording every
    /// body. A sequence is what separates "retried" from "gave up" in a test.
    async fn respond(
        listener: tokio::net::TcpListener,
        statuses: Vec<u16>,
        bodies: Arc<Mutex<Vec<String>>>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for status in statuses {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 1024];
            while let Ok(read) = socket.read(&mut chunk).await {
                if read == 0 {
                    break;
                }
                buffer.extend_from_slice(&chunk[..read]);
                if let Some(head) = find_body_start(&buffer) {
                    let text = String::from_utf8_lossy(&buffer).into_owned();
                    let length = content_length(&text).unwrap_or(0);
                    if buffer.len() >= head + length {
                        captured(&bodies).push(
                            String::from_utf8_lossy(&buffer[head..head + length]).into_owned(),
                        );
                        break;
                    }
                }
            }
            let reply =
                format!("HTTP/1.1 {status} X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            let _ = socket.write_all(reply.as_bytes()).await;
            let _ = socket.flush().await;
        }
    }

    /// Bodies recorded by the test receiver. Poisoning is not interesting here:
    /// a panicking assertion still wants to see what arrived.
    fn captured(bodies: &Arc<Mutex<Vec<String>>>) -> std::sync::MutexGuard<'_, Vec<String>> {
        bodies
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn find_body_start(buffer: &[u8]) -> Option<usize> {
        buffer
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .map(|index| index + 4)
    }

    fn content_length(head: &str) -> Option<usize> {
        head.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse().ok())?
        })
    }

    #[test]
    fn a_flip_is_an_alert_and_a_new_pending_record_is_not() {
        let quiet = set(vec![
            event("inv_new", (None, Outcome::Pending)),
            event("inv_paid", (None, Outcome::Matched)),
        ]);
        assert!(AlertPayload::for_changes(&quiet).is_none());

        let loud = set(vec![
            event("inv_ok", (Some(Outcome::Pending), Outcome::Mismatched)),
            event("inv_lost", (None, Outcome::Unknown)),
        ]);
        let payload = AlertPayload::for_changes(&loud).unwrap_or_else(|| panic!("payload"));
        assert_eq!(payload.flips, 1);
        assert_eq!(payload.appeared, 1);
        assert_eq!(payload.events.len(), 2);
    }

    #[test]
    fn the_text_line_names_both_sides_and_the_reason() {
        let payload = AlertPayload::for_changes(&set(vec![event(
            "inv_ok",
            (Some(Outcome::Pending), Outcome::Mismatched),
        )]))
        .unwrap_or_else(|| panic!("payload"));
        assert!(payload
            .text
            .starts_with("recon: 1 change on chain 2368 (r1→r2)"));
        assert!(payload
            .text
            .contains("inv_ok pending→mismatched: mismatched now"));
    }

    #[tokio::test]
    async fn a_server_error_is_retried_and_the_second_attempt_lands() {
        let (url, task, bodies) = local_receiver(vec![500, 200]).await;
        let notifier = notifier(&url, 2);
        let set = set(vec![event(
            "inv_ok",
            (Some(Outcome::Pending), Outcome::Mismatched),
        )]);

        let outcome = notifier.dispatch(&set).await;
        let _ = task.await;
        assert_eq!(outcome, Delivery::Sent { status: 200 });
        assert_eq!(notifier.sent(), 1);
        assert_eq!(captured(&bodies).len(), 2, "one failed, one retried");
    }

    #[tokio::test]
    async fn delivery_gives_up_after_the_attempt_limit() {
        let (url, task, bodies) = local_receiver(vec![500, 500]).await;
        let notifier = notifier(&url, 2);
        let set = set(vec![event(
            "inv_ok",
            (Some(Outcome::Pending), Outcome::Mismatched),
        )]);

        let outcome = notifier.dispatch(&set).await;
        let _ = task.await;
        match outcome {
            Delivery::Failed { error } => assert!(error.contains("500"), "{error}"),
            other => panic!("expected a failure, got {other:?}"),
        }
        assert_eq!(notifier.failed(), 1);
        assert_eq!(notifier.sent(), 0);
        assert_eq!(captured(&bodies).len(), 2, "both attempts were made");
    }

    #[tokio::test]
    async fn a_successful_post_carries_the_structured_payload() {
        let (url, task, bodies) = local_receiver(vec![200]).await;
        let notifier = notifier(&url, 1);
        let set = set(vec![event(
            "inv_ok",
            (Some(Outcome::Pending), Outcome::Mismatched),
        )]);

        let outcome = notifier.dispatch(&set).await;
        let _ = task.await;
        assert_eq!(outcome, Delivery::Sent { status: 200 });
        assert_eq!(notifier.sent(), 1);

        let bodies = captured(&bodies);
        let payload: serde_json::Value = serde_json::from_str(&bodies[0])
            .unwrap_or_else(|e| panic!("json: {e} in {}", bodies[0]));
        assert_eq!(payload["event"], "recon.flip");
        assert_eq!(payload["since"], "r1");
        assert_eq!(payload["latest"], "r2");
        assert_eq!(payload["events"][0]["event_id"], "r1:r2:inv_ok");
        assert_eq!(payload["events"][0]["before"], "pending");
        assert_eq!(payload["events"][0]["after"], "mismatched");
        assert!(payload["text"].as_str().unwrap_or_default().len() > 10);
    }

    #[tokio::test]
    async fn a_pair_is_posted_at_most_once_per_process() {
        let (url, task, bodies) = local_receiver(vec![200]).await;
        let notifier = notifier(&url, 1);
        let set = set(vec![event(
            "inv_ok",
            (Some(Outcome::Pending), Outcome::Mismatched),
        )]);

        assert_eq!(
            notifier.dispatch(&set).await,
            Delivery::Sent { status: 200 }
        );
        let _ = task.await;
        assert_eq!(notifier.dispatch(&set).await, Delivery::AlreadySent);
        assert_eq!(notifier.sent(), 1);
        assert_eq!(notifier.skipped(), 1);
        assert_eq!(captured(&bodies).len(), 1);
    }

    #[tokio::test]
    async fn a_pair_with_nothing_alertable_is_never_posted() {
        let (url, task, bodies) = local_receiver(vec![200]).await;
        let notifier = notifier(&url, 1);
        let set = set(vec![event("inv_new", (None, Outcome::Matched))]);

        assert_eq!(notifier.dispatch(&set).await, Delivery::Nothing);
        assert_eq!(notifier.skipped(), 1);
        assert_eq!(captured(&bodies).len(), 0, "nothing was posted");
        // The listener was never answered; the task ends with the test.
        task.abort();
    }

    /// A loopback receiver for `statuses`, plus its URL and recorded bodies.
    async fn local_receiver(
        statuses: Vec<u16>,
    ) -> (String, tokio::task::JoinHandle<()>, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap_or_else(|e| panic!("bind: {e}"));
        let url = format!(
            "http://{}/hook",
            listener
                .local_addr()
                .unwrap_or_else(|e| panic!("addr: {e}"))
        );
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let task = {
            let bodies = Arc::clone(&bodies);
            tokio::spawn(respond(listener, statuses, bodies))
        };
        (url, task, bodies)
    }

    fn notifier(url: &str, max_attempts: u32) -> AlertNotifier {
        AlertNotifier::new(&AlertConfig {
            url: url.to_string(),
            max_attempts,
            timeout: Duration::from_secs(2),
        })
        .unwrap_or_else(|e| panic!("notifier: {e}"))
    }
}
