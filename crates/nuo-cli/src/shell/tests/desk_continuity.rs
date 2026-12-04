//! the desk a window leaves behind, and when it must be forgotten.
//!
//! The planning half lives in `runner::plan_restore` (the reported defect: a
//! new window re-attaching the desk a live window still owns). This half pins
//! the *other* direction — a desk the user deliberately emptied must not come
//! back on the next launch, and a secondary window may never delete the
//! primary's desk on its way out.

use super::*;
use crate::continuity::{BenchStore, EntryKey};
use crate::shell::bench_session::BenchSession;
use crate::shell::client::ClientOutbound;
use crate::shell::event_loop::UiRuntime;
use crate::shell::event_loop::actions::{ActionFlow, handle_close_tab};
use crate::shell::surfaces::ClientTab;

const A: &str = "t-a";
const B: &str = "t-b";

/// An `App` whose bench session is bound to a temp desk store, so a test never
/// touches `$XDG_STATE_HOME/nuo/benches`.
///
/// The returned `TempDir` must be held for the test's lifetime: dropping it
/// deletes the desk directory (the store would silently recreate it, hiding any
/// mistake in the path it writes).
fn app_on_desk(primary: bool) -> (App, BenchStore, EntryKey, tempfile::TempDir) {
    let mut app = new_app_for_relay_tests();
    // A live outbound channel: closing a tab unsubscribes its thread, and a
    // closed placeholder channel would turn that into a link-loss diagnostic.
    let (tx, _rx) = mpsc::unbounded_channel::<ClientOutbound>();
    app.link.tx = tx;
    let dir = tempfile::tempdir().expect("tempdir");
    let store = BenchStore::new(dir.path().to_path_buf());
    let entry = EntryKey::Project {
        bucket: "desk-continuity-test".into(),
    };
    app.surfaces.bench = BenchSession::with_store(entry.clone(), store.clone(), primary);
    (app, store, entry, dir)
}

/// Drive the frame-level write-through the event loop performs after every
/// input frame (`event_loop::run_app_loop`).
fn frame_boundary(app: &mut App) {
    app.surfaces
        .bench
        .sync(app.surfaces.surfaces.thread_signature());
}

fn close_focused_tab(app: &mut App) -> ActionFlow {
    let runtime = UiRuntime::minimal_for_test();
    let viewed = app.session.current_session_id.clone();
    handle_close_tab(app, &runtime, &viewed)
}

/// Closing one of two thread tabs leaves a desk with the survivor.
#[test]
fn closing_one_of_two_thread_tabs_keeps_the_desk() {
    let (mut app, store, entry, _desk) = app_on_desk(true);
    app.open_tab(ClientTab::thread(A, Some("A")));
    app.open_tab(ClientTab::thread(B, Some("B")));
    app.surfaces.surfaces.select_tab(0);
    frame_boundary(&mut app);
    assert!(store.load(&entry).is_some(), "the desk must be persisted");

    assert!(matches!(close_focused_tab(&mut app), ActionFlow::Handled));
    frame_boundary(&mut app);

    let bench = store
        .load(&entry)
        .expect("one thread tab remains: keep the desk");
    assert_eq!(bench.open_threads, vec![B.to_string()]);
}

/// Closing the **last** thread tab empties the desk: the next cold start must
/// open clean instead of resurrecting the conversation the user just closed.
///
/// Regression: a tab close is a bench write-through trigger, but
/// `BenchSession::sync` ignored an empty thread signature wholesale and the
/// close path detached before the next frame boundary, so nothing ever forgot
/// the desk.
///
/// The client now *stays* on the emptied desk instead of detaching,
/// so the ordinary frame boundary is the writer — the rule no longer depends on
/// an exit flush that a surviving window never runs.
#[test]
fn closing_the_last_thread_tab_forgets_the_desk() {
    let (mut app, store, entry, _desk) = app_on_desk(true);
    app.open_tab(ClientTab::thread(A, Some("A")));
    frame_boundary(&mut app);
    assert!(store.load(&entry).is_some());

    assert!(matches!(close_focused_tab(&mut app), ActionFlow::Handled));
    assert_eq!(
        app.current_scene(),
        crate::shell::surfaces::SceneKind::Home,
        "closing the last view lands on the empty desk"
    );
    frame_boundary(&mut app);
    assert!(
        store.load(&entry).is_none(),
        "an explicitly emptied desk must not survive the close"
    );
}

/// The same guarantee through a path that does *not* detach: the desk rule lives
/// in the frame boundary, so any close — chord, pointer, fleet action, session
/// modal — reports it identically.
#[test]
fn emptying_the_desk_through_a_surviving_view_still_forgets_it() {
    let (mut app, store, entry, _desk) = app_on_desk(true);
    app.open_tab(ClientTab::thread(A, Some("A")));
    app.open_tab(ClientTab::dashboard());
    frame_boundary(&mut app);
    assert!(store.load(&entry).is_some());

    app.surfaces.surfaces.select_tab(0);
    let _ = close_focused_tab(&mut app);
    // Only the dashboard tab is left: the app keeps running, so the ordinary
    // frame boundary is the only writer.
    frame_boundary(&mut app);
    assert!(
        store.load(&entry).is_none(),
        "a desk with no thread tabs left is empty even while a panel stays open"
    );
}

/// Opening a panel beside live thread tabs is a view change, not a desk change.
#[test]
fn opening_the_dashboard_beside_live_threads_keeps_the_desk() {
    let (mut app, store, entry, _desk) = app_on_desk(true);
    app.open_tab(ClientTab::thread(A, Some("A")));
    app.open_tab(ClientTab::dashboard());
    frame_boundary(&mut app);

    let bench = store
        .load(&entry)
        .expect("the desk must survive a panel tab");
    assert_eq!(bench.open_threads, vec![A.to_string()]);
}

/// The same close in a secondary window must leave the primary's desk intact
/// (`[INV-CONT-04]`): a secondary window owns no desk and never writes one.
#[test]
fn a_secondary_window_closing_its_tabs_leaves_the_primary_desk_alone() {
    let (mut app, store, entry, _desk) = app_on_desk(false);
    store
        .record(&entry, vec![A.into(), B.into()], Some(A.into()))
        .expect("seed the primary's desk");

    app.open_tab(ClientTab::thread(A, Some("A")));
    frame_boundary(&mut app);
    assert!(matches!(close_focused_tab(&mut app), ActionFlow::Handled));

    let bench = store.load(&entry).expect("the primary's desk must survive");
    assert_eq!(bench.open_threads, vec![A.to_string(), B.to_string()]);
}
