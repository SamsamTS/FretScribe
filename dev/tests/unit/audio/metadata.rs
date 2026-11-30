use super::*;

#[test]
fn untagged_or_unreadable_files_give_empty_tags() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("a.wav");
    std::fs::write(&wav, crate::wav::encode(44_100, 1, &[0; 100])).unwrap();
    assert_eq!(read_tags(&wav), Tags::default());
    assert_eq!(read_tags(&dir.path().join("missing.mp3")), Tags::default());
    let junk = dir.path().join("junk.mp3");
    std::fs::write(&junk, b"not audio").unwrap();
    assert_eq!(read_tags(&junk), Tags::default());
}

fn tags(title: &str, album: &str, artist: &str) -> Tags {
    Tags {
        title: Some(title.to_owned()),
        album: Some(album.to_owned()),
        artist: Some(artist.to_owned()),
    }
}

fn read_bytes(name: &str, bytes: &[u8]) -> Tags {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    read_tags(&path)
}

#[test]
fn reads_wav_info_tags() {
    let mut list = b"INFO".to_vec();
    for (key, value) in [("INAM", "Song\0"), ("IPRD", "Record\0"), ("IART", "Band\0")] {
        list.extend([key.as_bytes(), &(value.len() as u32).to_le_bytes(), value.as_bytes()].concat());
        list.resize(list.len() + value.len() % 2, 0);
    }
    let mut wav = crate::wav::encode(44_100, 1, &[0; 100]);
    // Between the `fmt ` and `data` chunks.
    let chunk = [&b"LIST"[..], &(list.len() as u32).to_le_bytes(), &list].concat();
    wav.splice(36..36, chunk);
    let size = (wav.len() - 8) as u32;
    wav[4..8].copy_from_slice(&size.to_le_bytes());
    assert_eq!(read_bytes("a.wav", &wav), tags("Song", "Record", "Band"));
}

#[test]
fn id3v2_wins_over_id3v1() {
    let mp3 = std::fs::read(crate::decode::tests::align_fixture("lame.mp3")).unwrap();
    let mut frames = Vec::new();
    for (key, value) in [("TIT2", "Two"), ("TALB", "Two A"), ("TPE1", "Two B")] {
        frames.extend([key.as_bytes(), &(value.len() as u32 + 1).to_be_bytes(), &[0, 0, 0]].concat());
        frames.extend(value.as_bytes());
    }
    let v2 = [&b"ID3\x03\0\0\0\0\0"[..], &[frames.len() as u8], &frames].concat();
    let mut v1 = b"TAG".to_vec();
    // ID3v1 order: title, artist, album.
    for value in ["One", "One B", "One A"] {
        v1.extend(value.bytes().chain(std::iter::repeat(0)).take(30));
    }
    v1.resize(128, 0);

    let old_only = [&mp3[..], &v1].concat();
    assert_eq!(read_bytes("v1.mp3", &old_only), tags("One", "One A", "One B"));
    let both = [&v2[..], &mp3, &v1].concat();
    assert_eq!(read_bytes("both.mp3", &both), tags("Two", "Two A", "Two B"));
}
