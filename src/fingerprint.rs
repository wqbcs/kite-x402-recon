//! A fingerprint for one report, so two people can tell whether they are looking
//! at the same evidence.
//!
//! The recipe is deliberately boring and reproducible outside this program:
//! serialise the report as JSON, strip the top-level `fingerprint` member, write
//! it back as compact JSON with sorted keys, and take the SHA-256 of those bytes.
//! `sha256:<hex>` is what lands in the document. Anything that can emit sorted
//! compact JSON can therefore check a report it received, without trusting this
//! binary:
//!
//! ```text
//! python -c 'import hashlib,json,sys; d=json.load(sys.stdin); d.pop("fingerprint",None); print("sha256:"+hashlib.sha256(json.dumps(d,sort_keys=True,separators=(",",":"),ensure_ascii=False).encode()).hexdigest())'
//! ```
//!
//! What it answers: "did the body change after it was produced?" What it does
//! not answer: whether the evidence itself is true. A fingerprint over a lying
//! report is a perfectly valid fingerprint of that report — the chain is the
//! witness, this is only tamper-evidence for the document.
//!
//! SHA-256 is implemented here rather than pulled in: the dependency tree stays
//! at what the audit already needs, and the only primitive required is one hash
//! with published test vectors (see the unit tests).

use serde_json::Value;

use crate::error::Result;
use crate::model::Report;

/// The prefix every fingerprint carries, so a bare hex digest is never mistaken
/// for a different algorithm's output.
pub const PREFIX: &str = "sha256:";

/// Round constants, FIPS 180-4 §4.2.2.
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Initial hash value, FIPS 180-4 §5.3.3.
const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

fn compress(state: &mut [u32; 8], block: &[u8]) {
    let mut w = [0u32; 64];
    for (index, word) in block.chunks_exact(4).enumerate() {
        w[index] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
    }
    for index in 16..64 {
        let s0 =
            w[index - 15].rotate_right(7) ^ w[index - 15].rotate_right(18) ^ (w[index - 15] >> 3);
        let s1 =
            w[index - 2].rotate_right(17) ^ w[index - 2].rotate_right(19) ^ (w[index - 2] >> 10);
        w[index] = w[index - 16]
            .wrapping_add(s0)
            .wrapping_add(w[index - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for index in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K[index])
            .wrapping_add(w[index]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *slot = slot.wrapping_add(value);
    }
}

/// SHA-256 of `input`, hex-encoded, prefixed with `sha256:`.
///
/// The prefix is part of the value: a report that names its algorithm can be
/// re-checked after someone proposes a different one.
pub fn sha256_hex(input: &[u8]) -> String {
    let mut message = Vec::with_capacity(input.len() + 72);
    message.extend_from_slice(input);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&(input.len() as u64).wrapping_mul(8).to_be_bytes());

    let mut state = H0;
    for block in message.chunks_exact(64) {
        compress(&mut state, block);
    }

    let mut out = String::with_capacity(PREFIX.len() + 64);
    out.push_str(PREFIX);
    for word in state {
        // Writing into a String cannot fail, and the width is fixed at 8.
        use std::fmt::Write as _;
        let _ = write!(out, "{word:08x}");
    }
    out
}

/// The fingerprint of a report, without serialising it twice.
///
/// `serde_json::Map` is ordered, so serialising the report to a [`Value`] and
/// back is the sorted-key canonical form the recipe above describes. The value
/// hashed has no `fingerprint` member, so recomputing it is a matter of removing
/// that one key from the document a caller received.
pub fn of_report(report: &Report) -> Result<String> {
    let value = serde_json::to_value(report)?;
    Ok(sha256_hex(&serde_json::to_vec(&value)?))
}

/// The report as a JSON document carrying its own `fingerprint`.
pub fn document(report: &Report) -> Result<(Value, String)> {
    let mut value = serde_json::to_value(report)?;
    let fingerprint = sha256_hex(&serde_json::to_vec(&value)?);
    value["fingerprint"] = Value::String(fingerprint.clone());
    Ok((value, fingerprint))
}

/// Recompute the fingerprint of a JSON document a caller received.
///
/// This is the same recipe [`document`] applies while producing a report, but
/// it takes a [`Value`] instead of a [`Report`]: a report that travelled through
/// another program, a text editor or a log sink and came back has no typed
/// struct to deserialise into, and refusing to check exactly those files would
/// make the fingerprint useless. The `fingerprint` member is removed before
/// hashing, so a document carrying its own digest verifies by itself.
pub fn of_document(value: &Value) -> Result<String> {
    let mut canonical = value.clone();
    if let Some(object) = canonical.as_object_mut() {
        object.remove("fingerprint");
    }
    Ok(sha256_hex(&serde_json::to_vec(&canonical)?))
}

/// What a received document claims about itself, next to what it actually is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verification {
    /// The `fingerprint` member, when the document carries one as a string.
    pub claimed: Option<String>,
    /// The digest recomputed from this document's own bytes.
    pub recomputed: String,
}

impl Verification {
    /// Whether the document's claim is well formed and equals the recomputation.
    #[must_use]
    pub fn matches(&self) -> bool {
        well_formed(self.claimed.as_deref()) && self.claimed.as_deref() == Some(&self.recomputed)
    }

    /// Whether the document carries a string that looks like a digest at all.
    ///
    /// Kept apart from [`Self::matches`] so a caller can say "this report has no
    /// fingerprint" instead of "this report was tampered with": the two call for
    /// different actions, and a missing member is the common case for reports
    /// written before one existed.
    #[must_use]
    pub fn claims_a_digest(&self) -> bool {
        well_formed(self.claimed.as_deref())
    }
}

/// `sha256:` followed by 64 lowercase hex digits, nothing else.
fn well_formed(value: Option<&str>) -> bool {
    let Some(rest) = value.and_then(|value| value.strip_prefix(PREFIX)) else {
        return false;
    };
    rest.len() == 64
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Verify a received report document: recompute its digest and compare it with
/// the `fingerprint` member it carries.
pub fn verify_document(value: &Value) -> Result<Verification> {
    let claimed = value
        .get("fingerprint")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok(Verification {
        claimed,
        recomputed: of_document(value)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{OrphanTransfer, Summary};

    fn report() -> Report {
        Report {
            mode: "mock".into(),
            chain_id: 2368,
            receiver: "0x2222222222222222222222222222222222222222".into(),
            generated_at: "2026-12-06T00:00:00Z".into(),
            run_id: None,
            window_minutes: 60,
            chain_tip: 1000,
            anchored: false,
            search: crate::model::SearchWindow {
                from_block: 500,
                to_block: 1000,
                lookback_blocks: 500,
                block_seconds: None,
            },
            summary: Summary::default(),
            records: Vec::new(),
            orphans: vec![OrphanTransfer {
                tx_hash: "0xaa".into(),
                block_number: 900,
                from: "0xbb".into(),
                to: "0x2222222222222222222222222222222222222222".into(),
                amount_atomic: "10000".into(),
            }],
            coverage: None,
            proven_window: None,
        }
    }

    #[test]
    fn matches_the_published_sha256_vectors() {
        // FIPS 180-4 examples: the empty string, one short block, and the
        // two-block case.
        let vectors: [(&[u8], &str); 3] = [
            (
                b"",
                "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                b"abc",
                "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "sha256:248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
        ];
        for (input, expected) in vectors {
            assert_eq!(
                sha256_hex(input),
                expected,
                "input {:?}",
                String::from_utf8_lossy(input)
            );
        }
    }

    #[test]
    fn pads_each_block_boundary() {
        // The padding rule changes at 55/56 and 63/64 bytes; the four digests
        // are hashlib's, so a padding bug cannot pass by agreeing with itself.
        let expectations = [
            (
                55,
                "sha256:9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318",
            ),
            (
                56,
                "sha256:b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a",
            ),
            (
                63,
                "sha256:7d3e74a05d7db15bce4ad9ec0658ea98e3f06eeecf16b4c6fff2da457ddc2f34",
            ),
            (
                64,
                "sha256:ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb",
            ),
        ];
        for (len, expected) in expectations {
            assert_eq!(sha256_hex(&vec![b'a'; len]), expected, "len {len}");
        }
    }

    #[test]
    fn a_report_document_verifies_by_removing_one_key() {
        // The exact recipe README/API.md publish: strip `fingerprint`, compact
        // sorted JSON, sha256.
        let report = report();
        let (document, fingerprint) = match document(&report) {
            Ok(pair) => pair,
            Err(e) => panic!("document: {e}"),
        };
        assert_eq!(document["fingerprint"], fingerprint);
        let mut stripped = document.clone();
        stripped
            .as_object_mut()
            .unwrap_or_else(|| panic!("report document is not an object"))
            .remove("fingerprint");
        let recomputed =
            sha256_hex(&serde_json::to_vec(&stripped).unwrap_or_else(|e| panic!("{e}")));
        assert_eq!(recomputed, fingerprint);
    }

    #[test]
    fn any_change_to_the_report_changes_the_fingerprint() {
        let original = match of_report(&report()) {
            Ok(value) => value,
            Err(e) => panic!("{e}"),
        };
        let mut tampered = report();
        tampered.chain_tip += 1;
        let changed = match of_report(&tampered) {
            Ok(value) => value,
            Err(e) => panic!("{e}"),
        };
        assert_ne!(original, changed);
        // A report id is part of the evidence: the same findings from two
        // different runs are not the same document.
        let mut run = report();
        run.run_id = Some("r7".into());
        let with_run = match of_report(&run) {
            Ok(value) => value,
            Err(e) => panic!("{e}"),
        };
        assert_ne!(original, with_run);
    }

    fn published_document() -> (Value, String) {
        match document(&report()) {
            Ok(pair) => pair,
            Err(e) => panic!("{e}"),
        }
    }

    /// The producer and the verifier must apply one recipe, not two. If
    /// `document` hashed something `of_document` would not reproduce, every
    /// report this program writes would fail its own check.
    #[test]
    fn a_document_the_producer_wrote_verifies_against_its_member() {
        let (document, fingerprint) = published_document();
        let verification = match verify_document(&document) {
            Ok(verification) => verification,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(verification.claimed.as_deref(), Some(fingerprint.as_str()));
        assert!(verification.matches(), "{verification:?}");
        assert!(verification.claims_a_digest());
    }

    #[test]
    fn one_edited_byte_is_reported_as_a_mismatch() {
        let (mut document, fingerprint) = published_document();
        document["chain_tip"] = Value::from(1001_u64);
        let verification = match verify_document(&document) {
            Ok(verification) => verification,
            Err(e) => panic!("{e}"),
        };
        // The claim is untouched and still well formed; only the body moved.
        assert_eq!(verification.claimed.as_deref(), Some(fingerprint.as_str()));
        assert!(!verification.matches());
        assert!(verification.claims_a_digest());
    }

    /// A report from before the fingerprint existed is not a forgery. It has to
    /// be reported as unverifiable, which is a different answer and a different
    /// exit code at the call site.
    #[test]
    fn a_document_without_the_member_is_unverifiable_not_mismatched() {
        let (mut document, _) = published_document();
        document
            .as_object_mut()
            .unwrap_or_else(|| panic!("report document is not an object"))
            .remove("fingerprint");
        let verification = match verify_document(&document) {
            Ok(verification) => verification,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(verification.claimed, None);
        assert!(!verification.matches());
        assert!(!verification.claims_a_digest());
        // The recomputation still names what the document is.
        assert!(verification.recomputed.starts_with(PREFIX));
    }

    #[test]
    fn only_a_sha256_prefixed_lowercase_digest_counts() {
        let (mut document, fingerprint) = published_document();
        let hex = fingerprint.trim_start_matches(PREFIX);
        for bad in [
            hex.to_string(),
            format!("sha256:{}", hex.to_uppercase()),
            format!("sha-256:{hex}"),
            format!("sha256:{hex}0"),
            format!("sha256:{}", &hex[..63]),
            format!("sha256:{hex} "),
            String::new(),
        ] {
            document["fingerprint"] = Value::String(bad.clone());
            let verification = match verify_document(&document) {
                Ok(verification) => verification,
                Err(e) => panic!("{e}"),
            };
            assert!(
                !verification.claims_a_digest(),
                "{bad:?} must not look like a digest"
            );
            assert!(!verification.matches(), "{bad:?} must not verify");
        }
    }
}
