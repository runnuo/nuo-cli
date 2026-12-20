#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use nuo::continuity::{Bench, BenchStore, EntryKey, LaunchContext};

#[test]
fn a_restart_restores_focus_only_for_the_matching_launch_context() {
    let tmp = tempfile::tempdir().unwrap();
    let local = EntryKey::derive(LaunchContext::Project(tmp.path()));
    let remote = EntryKey::derive(LaunchContext::Remote("wss://example.invalid"));
    let mut bench = Bench::new(vec!["a".into(), "b".into()], Some("b".into()));
    BenchStore::new(tmp.path().into())
        .save(&local, &mut bench)
        .unwrap();
    let reopened = BenchStore::new(tmp.path().into());
    assert_eq!(reopened.load(&local).unwrap().focus_target(), Some("b"));
    assert!(reopened.load(&remote).is_none());
    reopened.retire(&local, &["b".into()]).unwrap();
    assert_eq!(reopened.load(&local).unwrap().focus_target(), Some("a"));
}
