use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use symphonia::core::meta::well_known::{METADATA_ID_APEV1, METADATA_ID_APEV2, METADATA_ID_ID3V1};
use symphonia::core::meta::{MetadataRevision, StandardTag};

use crate::decode::open_format;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: Option<String>,
    pub album: Option<String>,
    pub artist: Option<String>,
}

/// The first value found wins.
fn fill(slot: &mut Option<String>, value: &str) {
    let value = value.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    if !value.is_empty() {
        slot.get_or_insert_with(|| value.to_owned());
    }
}

impl Tags {
    fn absorb(&mut self, revision: &MetadataRevision) {
        let per_track = revision.per_track.iter().flat_map(|t| &t.metadata.tags);
        for tag in revision.media.tags.iter().chain(per_track) {
            let (slot, value) = match &tag.std {
                Some(StandardTag::TrackTitle(v)) => (&mut self.title, v),
                Some(StandardTag::Album(v)) => (&mut self.album, v),
                Some(StandardTag::Artist(v)) => (&mut self.artist, v),
                _ => continue,
            };
            fill(slot, value);
        }
    }
}

/// The readers for trailing tags are queued first, but must not override the others.
fn trailing_rank(revision: &MetadataRevision) -> u8 {
    match revision.info.metadata {
        METADATA_ID_APEV1 | METADATA_ID_APEV2 => 1,
        METADATA_ID_ID3V1 => 2,
        _ => 0,
    }
}

/// The INFO list ahead of a WAV file's audio. `symphonia-format-riff` 0.6.1 parses it, then
/// drops it.
fn wav_info(path: &Path) -> Option<Tags> {
    let mut file = File::open(path).ok()?;
    let mut header = [0; 12];
    file.read_exact(&mut header).ok()?;
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return None;
    }
    let mut tags = Tags::default();
    loop {
        let mut chunk = [0; 8];
        file.read_exact(&mut chunk).ok()?;
        let size = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        let padded = u64::from(size) + u64::from(size % 2);
        match &chunk[..4] {
            b"data" => return Some(tags),
            b"LIST" => {
                let mut list = Vec::new();
                (&mut file).take(padded).read_to_end(&mut list).ok()?;
                if let Some(mut entries) = list.strip_prefix(b"INFO") {
                    while let Some((entry, rest)) = entries.split_first_chunk::<8>() {
                        let size = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
                        let size = (size as usize).min(rest.len());
                        let slot = match &entry[..4].to_ascii_uppercase()[..] {
                            b"INAM" | b"TITL" => Some(&mut tags.title),
                            b"IPRD" => Some(&mut tags.album),
                            b"IART" => Some(&mut tags.artist),
                            _ => None,
                        };
                        if let Some(slot) = slot {
                            fill(slot, &String::from_utf8_lossy(&rest[..size]));
                        }
                        entries = rest.get(size + size % 2..).unwrap_or_default();
                    }
                }
            }
            _ => {
                file.seek(SeekFrom::Current(padded as i64)).ok()?;
            }
        }
    }
}

/// Never fails: an unreadable or untagged file yields empty tags.
pub fn read_tags(path: &Path) -> Tags {
    let mut tags = Tags::default();
    let Ok(mut format) = open_format(path) else {
        return tags;
    };
    let mut log = format.metadata();
    let mut revisions: Vec<MetadataRevision> = std::iter::from_fn(|| log.pop()).collect();
    revisions.extend(log.current().cloned());
    revisions.sort_by_key(trailing_rank);
    let (leading, trailing) =
        revisions.split_at(revisions.partition_point(|r| trailing_rank(r) == 0));
    leading.iter().for_each(|r| tags.absorb(r));
    if let Some(info) = wav_info(path) {
        tags.title = tags.title.or(info.title);
        tags.album = tags.album.or(info.album);
        tags.artist = tags.artist.or(info.artist);
    }
    trailing.iter().for_each(|r| tags.absorb(r));
    tags
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/audio/metadata.rs"]
mod tests;
