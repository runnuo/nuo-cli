#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use nuo::continuity::{Handoff, handoff};

#[test]
fn in_place_restart_handoff_round_trips_open_tabs_and_focus() {
    let tmp = tempfile::tempdir().unwrap();
    let ticket = Handoff::new(vec!["a".into(), "b".into()], Some("b".into()));
    let path = handoff::write(tmp.path(), &ticket).unwrap();
    let read_back: Handoff = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(read_back.open_threads, vec!["a", "b"]);
    assert_eq!(read_back.active_thread.as_deref(), Some("b"));
}
