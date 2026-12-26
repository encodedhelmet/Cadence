// SPDX-License-Identifier: GPL-3.0-only

//! Reading tags, audio properties and cover art from files.

use crate::model::Track;
use gstreamer as gst;
use gstreamer::glib;
use gstreamer_pbutils as pbutils;
use gstreamer_pbutils::prelude::*;
use lofty::config::ParseOptions;
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag};
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Cover files larger than this are ignored.
const MAX_ART_SIZE: u64 = 32 * 1024 * 1024;

/// Reads everything known about a file. Whatever cannot be read is left out.
pub fn read(path: &Path) -> Track {
    let mut track = Track::untagged(path);
    track.file_size = fs::metadata(path).map_or(0, |m| m.len());
    match parse(path, false) {
        Ok(file) => apply_lofty(&mut track, &file),
        Err(why) => {
            tracing::debug!(?path, %why, "trying GStreamer for metadata");
            if let Err(why) = apply_discoverer(&mut track) {
                tracing::warn!(?path, %why, "no metadata");
            }
        }
    }
    track
}

fn parse(path: &Path, art: bool) -> anyhow::Result<TaggedFile> {
    // A malformed file must not take the scan down, even if it trips the parser.
    catch_unwind(AssertUnwindSafe(|| {
        let options = ParseOptions::new().read_cover_art(art);
        Ok(Probe::open(path)?
            .options(options)
            .guess_file_type()?
            .read()?)
    }))
    .unwrap_or_else(|_| anyhow::bail!("the parser panicked"))
}

fn apply_lofty(track: &mut Track, file: &TaggedFile) {
    // The primary tag wins, and others fill the gaps.
    let primary = file.primary_tag_type();
    let mut tags: Vec<&Tag> = file.tags().iter().collect();
    tags.sort_by_key(|tag| tag.tag_type() != primary);

    let text = |key: ItemKey| tags.iter().find_map(|tag| joined(tag, &key));
    let number = |get: fn(&Tag) -> Option<u32>| {
        tags.iter()
            .find_map(|tag| get(tag))
            .filter(|number| *number > 0)
    };
    track.title = text(ItemKey::TrackTitle);
    track.artist = text(ItemKey::TrackArtist);
    track.album = text(ItemKey::AlbumTitle);
    track.album_artist = text(ItemKey::AlbumArtist);
    track.composer = text(ItemKey::Composer);
    track.genre = text(ItemKey::Genre);
    track.comment = text(ItemKey::Comment)
        // ffmpeg's name for it in Vorbis comments.
        .or_else(|| text(ItemKey::Unknown("DESCRIPTION".into())));
    track.year = number(|tag| tag.year());
    // Not every format splits up a value such as "3/12".
    let part = |key: ItemKey, index: usize| {
        let value = text(key)?;
        let part = value.split('/').nth(index)?.trim().parse().ok();
        part.filter(|number| *number > 0)
    };
    track.track_number = number(|tag| tag.track()).or_else(|| part(ItemKey::TrackNumber, 0));
    track.track_total = number(|tag| tag.track_total()).or_else(|| part(ItemKey::TrackNumber, 1));
    track.disc_number = number(|tag| tag.disk()).or_else(|| part(ItemKey::DiscNumber, 0));
    track.disc_total = number(|tag| tag.disk_total()).or_else(|| part(ItemKey::DiscNumber, 1));

    let properties = file.properties();
    let positive = |n: &u32| *n > 0;
    track.duration = Some(properties.duration()).filter(|d| !d.is_zero());
    track.bitrate = properties
        .audio_bitrate()
        .filter(positive)
        .or(properties.overall_bitrate())
        .filter(positive);
    track.sample_rate = properties.sample_rate().filter(positive);
    track.bit_depth = properties.bit_depth().filter(|n| *n > 0);
    track.channels = properties.channels().filter(|n| *n > 0);
    track.codec = codec(&track.id, file).map(str::to_owned);
}

/// All values of a tag field, trimmed and without repeats.
fn joined(tag: &Tag, key: &ItemKey) -> Option<String> {
    let mut values: Vec<&str> = Vec::new();
    for value in tag.get_strings(key) {
        let value = value.trim_matches(|c: char| c.is_whitespace() || c == '\0');
        if !value.is_empty() && !values.contains(&value) {
            values.push(value);
        }
    }
    (!values.is_empty()).then(|| values.join(", "))
}

fn codec(path: &Path, file: &TaggedFile) -> Option<&'static str> {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    Some(match file.file_type() {
        FileType::Aac => "AAC",
        FileType::Aiff => "AIFF",
        FileType::Ape => "Monkey’s Audio",
        FileType::Flac => "FLAC",
        FileType::Mpeg => match extension.as_str() {
            "mp1" => "MP1",
            "mp2" => "MP2",
            _ => "MP3",
        },
        FileType::Mp4 => mp4_codec(path)?,
        FileType::Mpc => "Musepack",
        FileType::Opus => "Opus",
        FileType::Vorbis => "Vorbis",
        FileType::Speex => "Speex",
        FileType::Wav => "WAV",
        FileType::WavPack => "WavPack",
        _ => return None,
    })
}

fn mp4_codec(path: &Path) -> Option<&'static str> {
    use lofty::mp4::{Mp4Codec, Mp4File};
    let mut file = fs::File::open(path).ok()?;
    let options = ParseOptions::new().read_tags(false).read_cover_art(false);
    match Mp4File::read_from(&mut file, options)
        .ok()?
        .properties()
        .codec()
    {
        Mp4Codec::AAC => Some("AAC"),
        Mp4Codec::ALAC => Some("ALAC"),
        Mp4Codec::MP3 => Some("MP3"),
        Mp4Codec::FLAC => Some("FLAC"),
        _ => None,
    }
}

/// Asks GStreamer about formats that lofty does not know, such as WMA.
fn apply_discoverer(track: &mut Track) -> anyhow::Result<()> {
    gst::init()?;
    let uri = glib::filename_to_uri(&track.id, None)?;
    let discoverer = pbutils::Discoverer::new(gst::ClockTime::from_seconds(5))?;
    let info = discoverer.discover_uri(&uri)?;
    track.duration = info
        .duration()
        .map(Duration::from)
        .filter(|duration| !duration.is_zero());

    let streams = info.audio_streams();
    let stream = streams.first();
    if let Some(stream) = stream {
        let positive = |n: u32| (n > 0).then_some(n);
        track.bitrate = positive(stream.bitrate())
            .or(positive(stream.max_bitrate()))
            .map(|bits| bits.div_ceil(1000));
        track.sample_rate = positive(stream.sample_rate());
        track.channels = positive(stream.channels()).and_then(|n| n.try_into().ok());
        track.codec = stream
            .caps()
            .filter(|caps| caps.is_fixed())
            .map(|caps| pbutils::functions::pb_utils_get_codec_description(&caps).to_string());
    }

    // Deprecated in favour of the tags of each stream, but those leave out what demuxers report
    // for the file as a whole.
    #[allow(deprecated)]
    let Some(tags) = info.tags() else {
        return Ok(());
    };
    fn text<'a, T: gst::Tag<'a, TagType = &'a str>>(tags: &'a gst::TagList) -> Option<String> {
        let value = tags.get::<T>()?;
        let value = value.get().trim();
        (!value.is_empty()).then(|| value.to_owned())
    }
    fn number<'a, T: gst::Tag<'a, TagType = u32>>(tags: &'a gst::TagList) -> Option<u32> {
        let value = tags.get::<T>()?.get();
        (value > 0).then_some(value)
    }
    track.title = text::<gst::tags::Title>(&tags);
    track.artist = text::<gst::tags::Artist>(&tags);
    track.album = text::<gst::tags::Album>(&tags);
    track.album_artist = text::<gst::tags::AlbumArtist>(&tags);
    track.composer = text::<gst::tags::Composer>(&tags);
    track.genre = text::<gst::tags::Genre>(&tags);
    track.comment = text::<gst::tags::Comment>(&tags);
    track.track_number = number::<gst::tags::TrackNumber>(&tags);
    track.track_total = number::<gst::tags::TrackCount>(&tags);
    track.disc_number = number::<gst::tags::AlbumVolumeNumber>(&tags);
    track.disc_total = number::<gst::tags::AlbumVolumeCount>(&tags);
    track.year = tags
        .get::<gst::tags::DateTime>()
        .map(|date| date.get().year())
        .or_else(|| Some(tags.get::<gst::tags::Date>()?.get().year().into()))
        .and_then(|year| u32::try_from(year).ok())
        .filter(|year| *year > 0);
    Ok(())
}

/// The pictures in a file, the best cover first.
pub fn embedded_art(path: &Path) -> Vec<Vec<u8>> {
    let Ok(file) = parse(path, true) else {
        return Vec::new();
    };
    let mut pictures: Vec<_> = file
        .tags()
        .iter()
        .flat_map(Tag::pictures)
        .filter(|picture| !picture.data().is_empty())
        .collect();
    pictures.sort_by_key(|picture| picture.pic_type() != PictureType::CoverFront);
    pictures
        .into_iter()
        .map(|picture| picture.data().to_vec())
        .collect()
}

/// The lyrics in the tags of a file. Some programs write timed ones to a field of their own.
pub fn lyrics(path: &Path) -> Vec<String> {
    const OTHER_KEYS: [&str; 3] = ["SYNCEDLYRICS", "UNSYNCEDLYRICS", "UNSYNCED LYRICS"];
    let Ok(file) = parse(path, false) else {
        return Vec::new();
    };
    let items = file.tags().iter().flat_map(Tag::items);
    items
        .filter(|item| match item.key() {
            ItemKey::Lyrics => true,
            ItemKey::Unknown(key) => OTHER_KEYS
                .iter()
                .any(|other| key.eq_ignore_ascii_case(other)),
            _ => false,
        })
        .filter_map(|item| item.value().text())
        .map(str::to_owned)
        .collect()
}

/// The cover images in a directory, the best first. Each is only read when it is reached.
pub fn folder_art(dir: &Path) -> impl Iterator<Item = Vec<u8>> + use<> {
    const STEMS: [&str; 3] = ["cover", "folder", "front"];
    const EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
    let mut candidates: Vec<(usize, usize, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let stem = path.file_stem()?.to_str()?.to_lowercase();
            let extension = path.extension()?.to_str()?.to_lowercase();
            Some((
                STEMS.iter().position(|s| *s == stem)?,
                EXTENSIONS.iter().position(|e| *e == extension)?,
                path,
            ))
        })
        .collect();
    candidates.sort();
    candidates.into_iter().filter_map(|(_, _, path)| {
        let metadata = fs::metadata(&path).ok()?;
        if !metadata.is_file() || metadata.len() > MAX_ART_SIZE {
            return None;
        }
        fs::read(&path).ok().filter(|bytes| !bytes.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::tests::wav;

    #[test]
    fn reads_combined_track_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        let mut bytes = wav(1);
        bytes.extend(b"LIST\x20\0\0\0INFOINAM\x06\0\0\0 Name\0IPRT\x05\0\0\x003/12\0\0");
        let size = bytes.len() as u32 - 8;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());
        fs::write(&path, bytes).unwrap();
        let track = read(&path);
        assert_eq!(track.title.as_deref(), Some("Name"));
        assert_eq!((track.track_number, track.track_total), (Some(3), Some(12)));
    }

    #[test]
    fn folder_art_prefers_cover_and_ignores_case() {
        let dir = tempfile::tempdir().unwrap();
        let art = || folder_art(dir.path()).next();
        assert_eq!(art(), None);
        fs::write(dir.path().join("front.png"), "front").unwrap();
        fs::write(dir.path().join("other.jpg"), "other").unwrap();
        assert_eq!(art().as_deref(), Some(&b"front"[..]));
        fs::write(dir.path().join("Cover.JPG"), "cover").unwrap();
        assert_eq!(art().as_deref(), Some(&b"cover"[..]));
    }
}
