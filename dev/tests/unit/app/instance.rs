use super::*;

#[test]
fn requests_round_trip_as_one_line() {
    assert_eq!(decode(&encode(Some(Path::new("/music/a b.fretscribe")))), Some(PathBuf::from("/music/a b.fretscribe")));
    assert_eq!(decode(&encode(None)), None);
    assert_eq!(decode("x.fretscribe\r\n"), Some(PathBuf::from("x.fretscribe")));
}

fn wait(server: &Server) -> Open {
    let start = Instant::now();
    loop {
        if let Some(open) = server.next() {
            return open;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "no request arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(unix)]
#[test]
fn a_second_launch_hands_its_file_to_the_first_and_leaves() {
    let dir = tempfile::tempdir().unwrap();
    let Ok(Launch::First(first)) = launch_in(dir.path(), None) else { panic!("first") };
    assert!(matches!(launch_in(dir.path(), Some(Path::new("/x/a.fretscribe"))), Ok(Launch::Handed)));
    assert!(matches!(launch_in(dir.path(), None), Ok(Launch::Handed)));
    assert_eq!(wait(&first), Some(PathBuf::from("/x/a.fretscribe")));
    assert_eq!(wait(&first), None);
}

#[cfg(unix)]
#[test]
fn a_socket_left_by_a_crashed_app_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    drop(std::os::unix::net::UnixListener::bind(dir.path().join("instance.sock")).unwrap());
    let Ok(Launch::First(first)) = launch_in(dir.path(), None) else { panic!("stale socket not replaced") };
    assert!(matches!(launch_in(dir.path(), Some(Path::new("/x/b.fretscribe"))), Ok(Launch::Handed)));
    assert_eq!(wait(&first), Some(PathBuf::from("/x/b.fretscribe")));
}

#[cfg(unix)]
#[test]
fn simultaneous_launches_end_with_exactly_one_app() {
    let dir = tempfile::tempdir().unwrap();
    let launches: Vec<Launch> = (0..8)
        .map(|_| {
            let path = dir.path().to_owned();
            std::thread::spawn(move || launch_in(&path, None).unwrap())
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|h| h.join().unwrap())
        .collect();
    assert_eq!(launches.iter().filter(|l| matches!(l, Launch::First(_))).count(), 1);
}

#[cfg(unix)]
#[test]
fn a_first_app_that_never_listens_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    // Something holds the lock but there is no socket.
    let held = platform::claim(dir.path()).unwrap().unwrap();
    std::fs::remove_file(dir.path().join("instance.sock")).unwrap();
    let start = Instant::now();
    let result = hand_over(dir.path(), None, Duration::from_millis(300));
    assert!(result.is_err() && start.elapsed() < Duration::from_secs(3));
    drop(held);
}
