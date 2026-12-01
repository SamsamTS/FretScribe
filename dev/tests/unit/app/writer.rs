use super::*;
use fretscribe_core::{load_autosave, Project, TimeSignature, Track, TrackRole};

fn file() -> ProjectFile {
    ProjectFile::new(Project::new(Track::new(1, "t", TrackRole::Guitar), 10.0, 120.0, TimeSignature::COMMON))
}

#[test]
fn autosaves_leave_generations_without_temporaries_and_discard_removes_them() {
    let dir = tempfile::tempdir().unwrap();
    let f = file();
    let path = dir.path().join("autosave/a.autosave");
    let writer = Writer::spawn();
    for _ in 0..3 {
        writer.autosave(path.clone(), f.clone());
        writer.sync();
    }
    assert_eq!(load_autosave(&path).unwrap().map(|l| l.project_id), Some(f.project_id));
    let names: Vec<String> = std::fs::read_dir(path.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(names.iter().all(|n| !n.ends_with(".tmp")));
    writer.discard_autosave(path.clone());
    writer.sync();
    assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 0);
}

#[test]
fn the_newest_job_of_each_path_wins() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b, c) = (dir.path().join("s/a"), dir.path().join("b"), dir.path().join("s/c"));
    let writer = Writer::spawn();
    for i in 0..20_u8 {
        writer.write(a.clone(), vec![i]);
        writer.write(b.clone(), vec![i]);
    }
    writer.write(c.clone(), vec![1]);
    writer.remove(c.clone());
    writer.remove(dir.path().join("never"));
    // Dropping finishes what is queued.
    drop(writer);
    assert_eq!((std::fs::read(a).unwrap(), std::fs::read(b).unwrap(), c.exists()), (vec![19], vec![19], false));
}

#[test]
fn failures_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("file");
    std::fs::write(&blocker, b"x").unwrap();
    let writer = Writer::spawn();
    writer.autosave(blocker.join("sub/a.autosave"), file());
    writer.sync();
    assert!(writer.try_recv_error().is_some_and(|e| e.contains("a.autosave")));
}

#[test]
fn writes_wait_a_second_and_the_last_change_is_never_lost() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut t = Throttle::new(0_u8);
    let wrote = |bytes: &str| Ok(Some(bytes.as_bytes().to_vec()));
    assert_eq!(t.due(&0, at(0), false), Ok(None));
    assert_eq!(t.due(&1, at(0), false), wrote("1"));
    assert_eq!(t.due(&2, at(100), false), Err(Duration::from_millis(900)));
    assert_eq!(t.due(&3, at(600), false), Err(Duration::from_millis(400)));
    assert_eq!(t.due(&3, at(1000), false), wrote("3"));
    assert_eq!(t.due(&3, at(5000), false), Ok(None));
    // A change undone before its turn writes nothing.
    assert_eq!(t.due(&4, at(5000), false), wrote("4"));
    assert!(t.due(&5, at(5100), false).is_err());
    assert_eq!(t.due(&4, at(6000), false), Ok(None));
    assert_eq!(t.due(&6, at(6000), false), wrote("6"));
    assert_eq!(t.due(&7, at(6001), true), wrote("7"));
    assert_eq!(t.due(&7, at(6002), true), Ok(None));
    t.invalidate();
    assert_eq!(t.due(&7, at(6003), false), wrote("7"));
}
