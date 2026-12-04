//! Per-thread wire-conversation bookkeeping for providers whose backend
//! tracks conversation identity inside the request envelope.
//!
//! The motivating case is the Google Antigravity (Cloud Code) envelope: a
//! live 1.5.12 capture (`docs/reference/openapi/antigravity.yml`) shows the
//! shipped CLI carries a `sessionId` (constant across the conversation's
//! turns), and inside `request` a `labels` map whose `cascade_id` /
//! `root_cascade_id` are fresh per user-initiated cascade while
//! `request_id` = `trajectory_id-{step}` advances one step per agentic model
//! turn. Emulating that shape needs *thread-scoped* mutable state — which is
//! exactly what this type hands the dispatch assembly path (the engine owns
//! one instance per thread, rotates the cascade per round, and the provider
//! stamps the envelope from it at send time).
//!
//! Identity derivation is a stable hash (FNV-1a) over the thread key, not a
//! process-random hash: a resumed conversation must keep the `sessionId` it
//! was born with. Cascade/trajectory ids mix in a process boot nonce and the
//! round counter, so they are fresh per round and never reused across
//! process lifetimes — matching the "fresh per cascade" observation — while
//! the conversation-level `sessionId` stays stable.

use std::sync::atomic::{AtomicU64, Ordering};

/// FNV-1a 64-bit, the stable-across-processes hash this module derives all
/// its ids from (`std`'s `DefaultHasher` is keyed per process and would make
/// a resumed conversation change identity).
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// One process-lifetime nonce, mixed into per-cascade ids so a cascade never
/// reuses the id an earlier process lifetime minted for the same
/// thread/round pair (the thread's `sessionId` deliberately does *not* mix
/// this in — conversation identity survives restarts).
fn boot_nonce() -> u64 {
    static NONCE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *NONCE.get_or_init(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as u64 ^ (d.as_secs() << 20))
            .unwrap_or(0);
        fnv1a(&nanos.to_le_bytes())
    })
}

/// Format 16 bytes as a hyphenated UUID with v4 version and RFC-4122 variant
/// bits set, so the id is shape-identical to the `uuid4` values the shipped
/// CLI mints (`cascade_id`, `trajectory_id`). The bytes themselves come from
/// the stable hash, not from an RNG — shape fidelity is the goal.
fn uuid_v4_shaped(bytes: &[u8; 16]) -> String {
    let mut b = *bytes;
    b[6] = (b[6] & 0x0f) | 0x40; // version 4
    b[8] = (b[8] & 0x3f) | 0x80; // variant 10xx
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

/// Derive four independent hash words from a salted domain so cascade and
/// trajectory ids (and their thread/round inputs) never collide.
fn hash_words(domain: &[u8], salt: u64) -> [u8; 16] {
    let mut words = [0u64; 2];
    for (index, word) in words.iter_mut().enumerate() {
        let mut hasher = fnv1a(&(salt.wrapping_add(index as u64)).to_le_bytes());
        for chunk in domain.chunks(64) {
            hasher ^= fnv1a(chunk);
            hasher = hasher.wrapping_mul(0x0000_0100_0000_01b3).rotate_left(17);
        }
        *word = hasher;
    }
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&words[0].to_le_bytes());
    bytes[8..].copy_from_slice(&words[1].to_le_bytes());
    bytes
}

/// The `sessionId` the shipped CLI carries: a negative int64 as a decimal
/// string, constant across the conversation's turns. Derived from the thread
/// key alone, so it survives server restarts and process moves.
fn session_id_for(thread_key: &str) -> String {
    let hash = fnv1a(thread_key.as_bytes()) & 0x7fff_ffff_ffff_ffff;
    format!("-{}", hash.max(1))
}

/// Thread-scoped envelope bookkeeping (see the module docs). One instance per
/// thread; the engine rotates it per user round and the provider reads it at
/// send time.
#[derive(Debug)]
pub struct WireCascadeState {
    /// Envelope + inner `sessionId`: stable negative-int64 decimal string.
    pub session_id: String,
    /// `labels.cascade_id` — fresh per user round.
    pub cascade_id: String,
    /// `labels.root_cascade_id` — a thread-root cascade is its own root.
    pub root_cascade_id: String,
    /// `labels.trajectory_id` — fresh per round, distinct from the cascade id.
    pub trajectory_id: String,
    /// Dispatched agent-turn step within the cascade, 0-based. Bumped by the
    /// provider at send time, so a transport retry of the same pending request
    /// counts as another attempt (its envelope `requestId` is freshly minted
    /// per send anyway).
    step: AtomicU64,
}

impl WireCascadeState {
    /// Mint the bookkeeping for one round of one thread.
    pub fn for_thread_round(thread_key: &str, round: u64) -> Self {
        let session_id = session_id_for(thread_key);
        let boot = boot_nonce();
        let domain = format!("{thread_key}\u{0}{round}\u{0}{boot}");
        let cascade_id = uuid_v4_shaped(&hash_words(domain.as_bytes(), 0x6361_7363));
        let trajectory_id = uuid_v4_shaped(&hash_words(domain.as_bytes(), 0x7472_616a));
        Self {
            session_id,
            root_cascade_id: cascade_id.clone(),
            cascade_id,
            trajectory_id,
            step: AtomicU64::new(0),
        }
    }

    /// The 0-based step for the request being sent now.
    pub fn next_step(&self) -> u64 {
        self.step.fetch_add(1, Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `sessionId` shape: a negative int64 as a decimal string, stable
    /// across rounds and calls (conversation identity survives restarts).
    #[test]
    fn session_id_is_a_stable_negative_int64_string() {
        let first = WireCascadeState::for_thread_round("thread-a", 0);
        let second = WireCascadeState::for_thread_round("thread-a", 1);
        assert_eq!(first.session_id, second.session_id);
        assert!(first.session_id.starts_with('-'));
        let magnitude: u64 = first.session_id[1..]
            .parse()
            .expect("sessionId is a decimal int64 string");
        assert!(magnitude < (1 << 63), "sessionId fits in an int64");
        assert!(
            magnitude > 0,
            "sessionId is never zero (the capture shows a full-width value)"
        );
        let other = WireCascadeState::for_thread_round("thread-b", 0);
        assert_ne!(first.session_id, other.session_id);
    }

    /// Cascade/trajectory ids are uuid-v4-shaped, fresh per round, and the
    /// thread-root cascade is its own root — matching the live capture.
    #[test]
    fn cascade_and_trajectory_ids_are_fresh_per_round() {
        let first = WireCascadeState::for_thread_round("thread-a", 0);
        let second = WireCascadeState::for_thread_round("thread-a", 1);
        for (a, b) in [
            (&first.cascade_id, &second.cascade_id),
            (&first.trajectory_id, &second.trajectory_id),
            (&first.cascade_id, &first.trajectory_id),
        ] {
            assert_ne!(a, b, "ids are fresh per round and per role");
        }
        for id in [&first.cascade_id, &first.trajectory_id] {
            let uuid = uuid::Uuid::parse_str(id).expect("cascade ids are uuid-shaped");
            assert_eq!(
                uuid.get_version_num(),
                4,
                "the shape matches the capture's uuid4"
            );
        }
        assert_eq!(first.root_cascade_id, first.cascade_id);
        assert_eq!(first.next_step(), 0, "steps are 0-based");
        assert_eq!(first.next_step(), 1);
    }
}
