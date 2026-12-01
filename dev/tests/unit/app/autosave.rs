use super::*;
use std::time::Duration;

#[test]
fn recovery_decision_table() {
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
    let new = old + Duration::from_secs(50);
    let d = decide_recovery;
    assert_eq!(d(Some(new), Some(old), true, false), Recovery::OfferRestore);
    assert_eq!(d(Some(old), Some(new), true, false), Recovery::None);
    assert_eq!(d(Some(new), None, false, false), Recovery::OfferRestore);
    assert_eq!(d(Some(old), Some(new), false, false), Recovery::OfferRestore);
    assert_eq!(d(Some(new), Some(old), true, true), Recovery::None);
    assert_eq!(d(None, Some(old), true, false), Recovery::None);
    assert_eq!(d(None, None, false, false), Recovery::None);
    assert_eq!(d(Some(new), None, true, false), Recovery::None);
}

#[test]
fn policy_thresholds() {
    let p = AutosavePolicy { enabled: true, interval_secs: 30, every_edits: 20 };
    assert!(!p.should_autosave(false, 999.0, 99));
    assert!(!p.should_autosave(true, 999.0, 0));
    assert!(!p.should_autosave(true, 29.9, 19));
    assert!(p.should_autosave(true, 30.0, 1));
    assert!(p.should_autosave(true, 1.0, 20));
    assert!(!AutosavePolicy { enabled: false, ..p }.should_autosave(true, 999.0, 99));
}

#[test]
fn session_marker() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    assert!(was_clean_exit(dir));
    mark_running(dir).unwrap();
    assert!(!was_clean_exit(dir));
    mark_clean_exit(dir).unwrap();
    assert!(was_clean_exit(dir));
}
