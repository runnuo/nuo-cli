//! The bench session: one window's live relationship to its desk.
//!
//! The `Bench` on disk is the durable record; this is the in-process mirror
//! that decides *when* to write it. Keeping the decision here rather than at
//! each tab mutation site is what makes the feature cheap: every mutation path
//! (user tab action, server-driven mount, restored tab retirement) already
//! funnels through one frame boundary, so one comparison there catches them
//! all.
//!
//! # Ownership vs. authorship
//!
//! Two facts are deliberately separate here, and conflating them is exactly what
//! let a new window re-attach a desk a live window still owned:
//!
//! - **Ownership** is the entry's advisory lease (`[INV-CONT-04]`). Exactly one
//!   live window per entry holds it, and every desk-capable window claims it —
//!   including an explicit launch (`--new`, `-t <id>`, the picker), which
//!   [occupies](BenchSession::occupy) a desk it must not restore.
//! - **Authorship** is the `store`. Only a window that owns *and* restores a
//!   desk may write it, and only when the tab signature actually changed, so a
//!   scroll or a keystroke never turns into a file write.
//!
//! A **secondary** window therefore never writes: its desk belongs to the live
//! primary, and a second writer would clobber the primary's tab set with its
//! own. A non-thread view (dashboard, settings) does not erase a real desk,
//! while an *explicitly* emptied one ([`BenchSession::clear`]) does. A failure
//! is logged and retried on the next change; it never fails a frame.
//!
//! # Lifetime
//!
//! The session owns the entry's advisory [`EntryLease`]. That is load-bearing:
//! the lock must be released when the *window* ends, not when the plan that
//! resolved it was built (`runner::plan_restore`), or the next window in the
//! same project sees a free desk and re-attaches the threads this one has open.

use crate::continuity::{BenchStore, EntryKey, EntryLease, LeaseOutcome};

/// What a window knows about its own desk.
#[derive(Debug, Default)]
pub struct BenchSession {
    /// The entry this window belongs to, once the launch context is resolved.
    entry: Option<EntryKey>,
    /// Whether this window **owns** the desk (see [`Self::is_primary`]).
    primary: bool,
    /// The store, present only when this window may *write* the desk.
    store: Option<BenchStore>,
    /// The last signature written (or adopted from a restore), so unchanged
    /// frames are free.
    last: Option<(Vec<String>, Option<String>)>,
    /// The advisory lock that makes this window the desk's primary owner
    /// (`[INV-CONT-04]`).
    ///
    /// It must live exactly as long as the window's [`BenchSession`]: dropping
    /// it while the TUI is still running would let the next window claim a desk
    /// this process still owns, and that window would restore (and then
    /// overwrite) the same tab set.
    _lease: Option<EntryLease>,
}

impl BenchSession {
    /// A session that never persists anything.
    ///
    /// Used by dashboard/settings launches, tests, and any process without a
    /// resolved entry: no desk, no writes.
    pub fn detached() -> Self {
        Self::default()
    }

    /// Forget this window's desk, so the next cold start in this entry opens
    /// clean.
    ///
    /// [`Self::sync`] calls this when a window that *held* a desk loses its last
    /// thread tab, so no close path has to know about the desk. It is inert on
    /// every window that does not author the desk (a secondary window, an
    /// explicit launch, a panel).
    pub fn clear(&mut self) {
        let (Some(store), Some(entry)) = (self.store.as_ref(), self.entry.as_ref()) else {
            return;
        };
        if let Err(error) = store.clear(entry) {
            tracing::warn!(%error, "could not clear the bench; will retry on the next change");
            return;
        }
        self.last = Some((Vec::new(), None));
    }

    /// Bind this window to `entry`, taking ownership of the desk lease.
    ///
    /// Only a primary lease may write; the lease outcome is the sole caller
    /// that answers it. Taking the outcome **by value** is what keeps the lock
    /// held: a primary window stores the [`EntryLease`] here and releases the
    /// desk only when this session (and therefore the window) is dropped.
    pub fn attach(entry: EntryKey, outcome: LeaseOutcome) -> Self {
        match outcome {
            LeaseOutcome::Primary(lease) => Self {
                entry: Some(entry),
                primary: true,
                store: Some(BenchStore::default()),
                last: None,
                _lease: Some(lease),
            },
            LeaseOutcome::Secondary => Self {
                entry: Some(entry),
                primary: false,
                store: None,
                last: None,
                _lease: None,
            },
        }
    }

    /// Bind to explicit components (tests and sandboxes).
    pub fn with_store(entry: EntryKey, store: BenchStore, primary: bool) -> Self {
        Self {
            entry: Some(entry),
            primary,
            store: primary.then_some(store),
            last: None,
            _lease: None,
        }
    }

    /// Own `entry`'s desk for this window's lifetime **without** restoring or
    /// rewriting it.
    ///
    /// An explicit launch (`--new`, `-t <id>`, the picker) resolves its own
    /// thread, so the desk on disk is not this window's to restore or overwrite.
    /// It is still the live window in that entry, though, so it must hold the
    /// lease (`[INV-CONT-04]`): with the desk left unclaimed, the next bare
    /// `nuo` would load a stale tab set and re-attach threads this window
    /// already has open — the same failure as a dozen cloned windows, just
    /// delayed by one launch.
    ///
    /// `primary` here means "owns the desk", and `store` means "may write it";
    /// they are deliberately separate facts, which is why the write methods are
    /// inert on this session while the lease is not.
    pub fn occupy(entry: EntryKey, outcome: LeaseOutcome) -> Self {
        let (primary, lease) = match outcome {
            LeaseOutcome::Primary(lease) => (true, Some(lease)),
            LeaseOutcome::Secondary => (false, None),
        };
        Self {
            entry: Some(entry),
            primary,
            store: None,
            last: None,
            _lease: lease,
        }
    }

    /// Whether this window **owns** the desk (`[INV-CONT-04]`).
    ///
    /// Ownership is not authorship: an explicit launch owns the desk so no other
    /// window restores a stale tab set on top of it, yet writes nothing because
    /// the desk on disk is not its own. The `store` — not this flag — is what
    /// makes the write methods inert.
    pub fn is_primary(&self) -> bool {
        self.primary
    }

    /// The entry this window belongs to.
    pub fn entry(&self) -> Option<&EntryKey> {
        self.entry.as_ref()
    }

    /// Adopt a signature that was just restored, so the first frame after a
    /// restore is not mistaken for a change and rewritten.
    pub fn adopt(&mut self, open: Vec<String>, active: Option<String>) {
        self.last = Some((open, active));
    }

    /// Persist the desk when the tab signature has changed.
    ///
    /// This is the **only** place the desk write is decided:
    /// every path that can change the tab set — a user tab action, a
    /// server-driven mount, a retired tab, a clean exit — funnels through the
    /// frame boundary, so no mutation site has to remember to record anything.
    pub fn sync(&mut self, signature: (Vec<String>, Option<String>)) {
        let (Some(store), Some(entry)) = (self.store.as_ref(), self.entry.as_ref()) else {
            return;
        };
        let (open, active) = signature;
        if open.is_empty() {
            // An empty thread set means one of two things, and `last` is what
            // tells them apart: a window that never had thread tabs (nothing to
            // forget, and a fresh `App` is empty on its first frame — clearing
            // here would delete a desk at boot) or a window that **lost** them
            // all, which is a user deliberately emptying the desk. `last` is
            // seeded by a restore (`adopt`) and advanced by every write, so it
            // is non-empty exactly when this window held a desk.
            if self.last.as_ref().is_some_and(|(last, _)| !last.is_empty()) {
                self.clear();
            }
            return;
        }
        if self
            .last
            .as_ref()
            .is_some_and(|(last_open, last_active)| *last_open == open && *last_active == active)
        {
            return;
        }
        if let Err(error) = store.record(entry, open.clone(), active.clone()) {
            tracing::warn!(%error, "could not persist the bench; will retry on the next change");
            return;
        }
        self.last = Some((open, active));
    }

    /// Retire thread ids the server reported as gone.
    ///
    /// Called when a restore finds a dead thread, so the desk self-heals rather
    /// than offering a dead tab forever (`[INV-CONT-05]`).
    pub fn retire(&mut self, gone: &[String]) {
        let (Some(store), Some(entry)) = (self.store.as_ref(), self.entry.as_ref()) else {
            return;
        };
        if let Err(error) = store.retire(entry, gone) {
            tracing::warn!(%error, "could not retire restored threads from the bench");
            return;
        }
        if let Some((open, active)) = self.last.take() {
            let kept: Vec<String> = open
                .into_iter()
                .filter(|id| !gone.iter().any(|gone| gone == id))
                .collect();
            self.last = Some((kept, active.filter(|id| gone.iter().all(|gone| gone != id))));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, BenchStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = BenchStore::new(dir.path().to_path_buf());
        (dir, store)
    }

    fn entry(tag: &str) -> EntryKey {
        EntryKey::Project {
            bucket: tag.to_string(),
        }
    }

    fn signature(ids: &[&str], active: Option<&str>) -> (Vec<String>, Option<String>) {
        (
            ids.iter().map(|id| id.to_string()).collect(),
            active.map(str::to_string),
        )
    }

    #[test]
    fn a_secondary_window_never_writes_the_desk() {
        let (_dir, store) = store();
        let mut session = BenchSession::with_store(entry("desk-secondary"), store.clone(), false);
        session.sync(signature(&["th_1"], Some("th_1")));
        assert!(store.load(&entry("desk-secondary")).is_none());
        assert!(!session.is_primary());
    }

    /// `[INV-CONT-04]`: the desk lease must be owned by the live window, not by
    /// the launch-planning function that acquired it.
    ///
    /// Regression: `plan_restore` acquired the lock, built a `BenchSession` from
    /// a *borrowed* outcome, and returned — dropping the lease at the end of the
    /// call. Every later window therefore saw a free desk, restored the same
    /// bench, and re-attached the threads the first window still had open.
    #[test]
    fn a_primary_session_holds_the_desk_lease_for_its_lifetime() {
        let key = entry("desk-lease-held");
        let outcome = crate::continuity::lease::acquire(&key);
        assert!(
            matches!(outcome, LeaseOutcome::Primary(_)),
            "the test desk must start unheld"
        );

        let session = BenchSession::attach(key.clone(), outcome);
        assert!(session.is_primary());
        assert!(
            matches!(
                crate::continuity::lease::acquire(&key),
                LeaseOutcome::Secondary
            ),
            "a live primary window must keep the desk claimed"
        );

        drop(session);
        assert!(
            matches!(
                crate::continuity::lease::acquire(&key),
                LeaseOutcome::Primary(_)
            ),
            "closing the window must hand the desk to the next claimant"
        );
    }

    #[test]
    fn an_unchanged_desk_is_never_rewritten() {
        let (_dir, store) = store();
        let mut session = BenchSession::with_store(entry("desk-idempotent"), store.clone(), true);
        session.sync(signature(&["th_1", "th_2"], Some("th_2")));
        let first = store.load(&entry("desk-idempotent")).unwrap();
        // A second identical frame must be a no-op, not another write; the
        // timestamp is the observable difference.
        session.sync(signature(&["th_1", "th_2"], Some("th_2")));
        let second = store.load(&entry("desk-idempotent")).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn changing_tabs_updates_the_desk() {
        let (_dir, store) = store();
        let mut session = BenchSession::with_store(entry("desk-change"), store.clone(), true);
        session.sync(signature(&["th_1"], Some("th_1")));
        session.sync(signature(&["th_1", "th_2"], Some("th_2")));
        let bench = store.load(&entry("desk-change")).unwrap();
        assert_eq!(bench.open_threads, vec!["th_1", "th_2"]);
        assert_eq!(bench.focus_target(), Some("th_2"));
    }

    #[test]
    fn a_non_thread_view_does_not_erase_a_real_desk() {
        let (_dir, store) = store();
        let mut session = BenchSession::with_store(entry("desk-view"), store.clone(), true);
        session.sync(signature(&["th_1"], Some("th_1")));
        // A dashboard/settings *tab* is not a thread tab, so it never empties the
        // thread signature. Opening one is a view change, not a desk change.
        session.sync(signature(&["th_1"], Some("th_1")));
        assert!(
            store.load(&entry("desk-view")).is_some(),
            "opening the dashboard must not forget the user's threads"
        );
    }

    /// A fresh window is empty on its very first frame. Clearing on that empty
    /// signature would delete the desk at boot, before any thread is mounted.
    #[test]
    fn an_empty_first_frame_never_clears_a_desk() {
        let (_dir, store) = store();
        let key = entry("desk-boot");
        store
            .record(&key, vec!["th_1".into()], Some("th_1".into()))
            .unwrap();
        let mut session = BenchSession::with_store(key.clone(), store.clone(), true);

        // No `adopt` and no prior write: this window holds no desk yet.
        session.sync(signature(&[], None));
        assert!(
            store.load(&key).is_some(),
            "an empty first frame must never erase the desk"
        );
    }

    /// A ticket that carries no thread tabs (a panel window restarting in place,
    /// or a window emptied just before `/restart`) adopts an empty desk. It owns
    /// the desk but has nothing to say about the tab set yet, so its first frames
    /// must not delete it.
    #[test]
    fn an_adopted_empty_desk_does_not_erase_stored_tabs() {
        let (_dir, store) = store();
        let key = entry("desk-adopted-empty");
        store
            .record(&key, vec!["th_1".into()], Some("th_1".into()))
            .unwrap();
        let mut session = BenchSession::with_store(key.clone(), store.clone(), true);

        session.adopt(Vec::new(), None);
        session.sync(signature(&[], None));
        assert!(
            store.load(&key).is_some(),
            "an adopted empty desk is silence, not a deletion"
        );

        // The moment this window mounts a thread, its desk is its own again.
        session.sync(signature(&["th_9"], Some("th_9")));
        assert_eq!(store.load(&key).unwrap().open_threads, vec!["th_9"]);
    }

    /// The other half of the same rule: a window that *had* thread tabs and lost
    /// them all has emptied the desk, and every close path reports it the same
    /// way — through the signature.
    #[test]
    fn losing_every_thread_tab_clears_the_desk() {
        let (_dir, store) = store();
        let key = entry("desk-emptied");
        let mut session = BenchSession::with_store(key.clone(), store.clone(), true);
        session.sync(signature(&["th_1", "th_2"], Some("th_2")));
        assert!(store.load(&key).is_some());

        session.sync(signature(&["th_2"], Some("th_2")));
        assert_eq!(
            store.load(&key).unwrap().open_threads,
            vec!["th_2".to_string()]
        );

        session.sync(signature(&[], None));
        assert!(
            store.load(&key).is_none(),
            "the last thread tab closed is an emptied desk, not a view change"
        );
    }

    #[test]
    fn retiring_gone_threads_heals_the_desk() {
        let (_dir, store) = store();
        let mut session = BenchSession::with_store(entry("desk-retire"), store.clone(), true);
        session.sync(signature(&["th_1", "th_2"], None));
        session.retire(&["th_1".to_string()]);
        let bench = store.load(&entry("desk-retire")).unwrap();
        assert_eq!(bench.open_threads, vec!["th_2"]);
    }

    #[test]
    fn adopting_a_restored_signature_avoids_a_redundant_write() {
        let (_dir, store) = store();
        let mut session = BenchSession::with_store(entry("desk-adopt"), store.clone(), true);
        session.adopt(vec!["th_1".to_string()], Some("th_1".to_string()));
        session.sync(signature(&["th_1"], Some("th_1")));
        assert!(
            store.load(&entry("desk-adopt")).is_none(),
            "restoring the same desk must not write it back"
        );
    }

    #[test]
    fn a_detached_session_is_inert() {
        let mut session = BenchSession::detached();
        session.sync(signature(&["th_1"], Some("th_1")));
        session.retire(&["th_1".to_string()]);
        session.clear();
        assert!(session.entry().is_none());
        assert!(!session.is_primary());
    }

    /// Closing the last thread tab must forget the desk: the next cold start
    /// would otherwise resurrect a conversation the user deliberately closed.
    #[test]
    fn clearing_a_desk_deletes_it_instead_of_leaving_a_stale_tab() {
        let (_dir, store) = store();
        let mut session = BenchSession::with_store(entry("desk-cleared"), store.clone(), true);
        session.sync(signature(&["th_1"], Some("th_1")));
        assert!(store.load(&entry("desk-cleared")).is_some());

        session.clear();
        assert!(
            store.load(&entry("desk-cleared")).is_none(),
            "an explicitly emptied desk must not come back on the next launch"
        );
    }

    /// An explicit launch owns the desk without touching it: it must block a
    /// second window from resurrecting a stale tab set, and it must never write
    /// a desk that is not its own (`[INV-CONT-04]`).
    #[test]
    fn an_occupying_window_holds_the_desk_without_writing_it() {
        let (_dir, store) = store();
        let key = entry("desk-occupied");
        store
            .record(&key, vec!["th_1".into()], Some("th_1".into()))
            .unwrap();

        let mut session =
            BenchSession::occupy(key.clone(), crate::continuity::lease::acquire(&key));
        assert!(session.is_primary(), "occupying means owning");
        assert!(
            matches!(
                crate::continuity::lease::acquire(&key),
                LeaseOutcome::Secondary
            ),
            "the occupant must hold the lock, or the next window restores a \
             stale desk on top of a live one"
        );

        session.sync(signature(&["th_2"], Some("th_2")));
        session.clear();
        let bench = store.load(&key).expect("the desk must survive");
        assert_eq!(
            bench.open_threads,
            vec!["th_1".to_string()],
            "an explicit launch resolves its own thread and must not rewrite or \
             clear the desk it merely occupies"
        );

        drop(session);
        assert!(matches!(
            crate::continuity::lease::acquire(&key),
            LeaseOutcome::Primary(_)
        ));
    }

    #[test]
    fn a_secondary_window_cannot_clear_the_primary_desk() {
        let (_dir, store) = store();
        store
            .record(&entry("desk-secondary-clear"), vec!["th_1".into()], None)
            .unwrap();
        let mut session =
            BenchSession::with_store(entry("desk-secondary-clear"), store.clone(), false);
        session.clear();
        assert!(
            store.load(&entry("desk-secondary-clear")).is_some(),
            "a secondary window owns no desk and must leave the primary's alone"
        );
    }
}
