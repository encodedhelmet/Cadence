// SPDX-License-Identifier: GPL-3.0-only

//! Reading tags, audio properties and cover art from files.

use crate::model::Track;
use gstreamer as gst;
use gstreamer::glib;
use gstreamer_pbutils as pbutils;
use gstreamer_pbutils::prelude::*;
use lofty::ape::ApeTag;
use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::id3::v2::{Frame, Id3v2Tag};
use lofty::iff::aiff::AiffTextChunks;
use lofty::iff::dff::DffTextChunks;
use lofty::ogg::tag::VorbisComments;
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag, TagType};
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
    // Not `parse_leniently`: that leaves out what it cannot read, such as the date "2004/05", which
    // GStreamer can.
    match parse(path, false, ParsingMode::BestAttempt) {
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

/// Leaves out malformed parts of the tags if the file cannot be read otherwise.
fn parse_leniently(path: &Path, art: bool) -> anyhow::Result<TaggedFile> {
    parse(path, art, ParsingMode::BestAttempt).or_else(|_| parse(path, art, ParsingMode::Relaxed))
}

fn parse(path: &Path, art: bool, mode: ParsingMode) -> anyhow::Result<TaggedFile> {
    guard(|| {
        let options = ParseOptions::new().read_cover_art(art).parsing_mode(mode);
        Ok(Probe::open(path)?
            .options(options)
            .guess_file_type()?
            .read()?)
    })
    .unwrap_or_else(|| anyhow::bail!("the parser panicked"))
}

/// Runs the parser. A malformed file must not take the scan down, even if it trips that.
fn guard<T>(parse: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(parse)).ok()
}

fn apply_lofty(track: &mut Track, file: &TaggedFile) {
    // The primary tag wins, and others fill the gaps.
    let primary = file.primary_tag_type();
    let mut tags: Vec<&Tag> = file.tags().iter().collect();
    tags.sort_by_key(|tag| tag.tag_type() != primary);

    let text = |key: ItemKey| tags.iter().find_map(|tag| join(tag.get_strings(key)));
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
    let description = |tag: &Tag| {
        let fields = own_fields(tag);
        let descriptions = fields.iter().filter(|(name, _)| name == "DESCRIPTION");
        join(descriptions.map(|(_, value)| value.as_str()))
    };
    track.comment = text(ItemKey::Comment)
        .or_else(|| {
            tags.iter()
                .find_map(|tag| join(chunk_comments(tag).iter().map(String::as_str)))
        })
        // ffmpeg's name for it in Vorbis comments.
        .or_else(|| tags.iter().find_map(|tag| description(tag)));
    track.year = number(year);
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

/// Joins texts, trimmed and without empty ones or repeats.
fn join<'a>(texts: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut values: Vec<&str> = Vec::new();
    for value in texts {
        let value = value.trim_matches(|c: char| c.is_whitespace() || c == '\0');
        if !value.is_empty() && !values.contains(&value) {
            values.push(value);
        }
    }
    (!values.is_empty()).then(|| values.join(", "))
}

/// The year at the start of a date, whatever follows it.
fn year(tag: &Tag) -> Option<u32> {
    let date = tag
        .get_string(ItemKey::Year)
        .or_else(|| tag.get_string(ItemKey::RecordingDate))?;
    let year = date.trim_start().get(..4)?;
    // `parse` alone would take a sign.
    let digits = year.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| year.parse().ok()).flatten()
}

/// The names and values of text fields as the format of the tag has them. A `Tag` keeps those that
/// lofty has no `ItemKey` for out of its items, but gives them back when it is converted.
fn own_fields(tag: &Tag) -> Vec<(String, String)> {
    let field = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    guard(|| match tag.tag_type() {
        TagType::VorbisComments => VorbisComments::from(tag.clone())
            .items()
            .map(|(name, value)| field(name, value))
            .collect(),
        TagType::Id3v2 => Id3v2Tag::from(tag.clone())
            .into_iter()
            .filter_map(|frame| match frame {
                Frame::UserText(text) => Some(text),
                _ => None,
            })
            .flat_map(|text| {
                // One frame can hold several values.
                let values = text.content.split('\0');
                values
                    .map(|value| field(&text.description, value))
                    .collect::<Vec<_>>()
            })
            .collect(),
        TagType::Ape => ApeTag::from(tag.clone())
            .into_iter()
            .filter_map(|item| Some(field(item.key(), item.value().text()?)))
            .collect(),
        _ => Vec::new(),
    })
    .unwrap_or_default()
}

/// The texts in the comment chunk of AIFF and DFF files, which lofty also keeps out of the items.
fn chunk_comments(tag: &Tag) -> Vec<String> {
    guard(|| match tag.tag_type() {
        TagType::AiffText => {
            let comments = AiffTextChunks::from(tag.clone()).comments;
            let comments = comments.into_iter().flatten();
            comments.map(|comment| comment.text).collect()
        }
        TagType::DffText => {
            let comments = DffTextChunks::from(tag.clone()).comments.into_iter();
            comments.map(|comment| comment.text).collect()
        }
        _ => Vec::new(),
    })
    .unwrap_or_default()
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
        FileType::Dff | FileType::Dsf => "DSD",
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
    let file = guard(|| Mp4File::read_from(&mut file, options))?.ok()?;
    match file.properties().codec()? {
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
    let Ok(file) = parse_leniently(path, true) else {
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
    let Ok(file) = parse_leniently(path, false) else {
        return Vec::new();
    };
    let mut found: Vec<String> = Vec::new();
    for tag in file.tags() {
        let known = [ItemKey::Lyrics, ItemKey::UnsyncLyrics]
            .into_iter()
            .flat_map(|key| tag.get_strings(key))
            .map(str::to_owned);
        let other = own_fields(tag)
            .into_iter()
            .filter(|(name, _)| OTHER_KEYS.iter().any(|key| name.eq_ignore_ascii_case(key)))
            .map(|(_, value)| value);
        for text in known.chain(other) {
            if !found.contains(&text) {
                found.push(text);
            }
        }
    }
    found
}

/// The cover images in a directory, the best first. Each is only read when it is reached.
pub fn folder_art(dir: &Path) -> impl Iterator<Item = Vec<u8>> + use<> {
    let files = folder_art_files(dir).into_iter();
    files.filter_map(|path| fs::read(&path).ok().filter(|bytes| !bytes.is_empty()))
}

/// The files of these images.
pub fn folder_art_files(dir: &Path) -> Vec<PathBuf> {
    let mut candidates: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            Some((folder_art_rank(&path)?, path))
        })
        .collect();
    candidates.sort();
    let files = candidates.into_iter().map(|(_, path)| path);
    files
        .filter(|path| fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MAX_ART_SIZE))
        .collect()
}

/// How good a cover image is, going by its name. Lower is better, and `None` is no cover.
pub fn folder_art_rank(path: &Path) -> Option<(usize, usize)> {
    const STEMS: [&str; 3] = ["cover", "folder", "front"];
    const EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
    let stem = path.file_stem()?.to_str()?.to_lowercase();
    let extension = path.extension()?.to_str()?.to_lowercase();
    Some((
        STEMS.iter().position(|s| *s == stem)?,
        EXTENSIONS.iter().position(|e| *e == extension)?,
    ))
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

    /// A FLAC file with these Vorbis comments and no sound.
    fn flac(comments: &[(&str, &str)]) -> Vec<u8> {
        let mut block = 0u32.to_le_bytes().to_vec();
        block.extend((comments.len() as u32).to_le_bytes());
        for (name, value) in comments {
            let comment = format!("{name}={value}");
            block.extend((comment.len() as u32).to_le_bytes());
            block.extend(comment.as_bytes());
        }
        let mut bytes = b"fLaC\0\0\0\x22\x10\0\x10\0\0\0\0\0\0\0".to_vec();
        // 44100 Hz, two channels, 16 bits, one second.
        bytes.extend(b"\x0a\xc4\x42\xf0\0\0\xac\x44");
        bytes.extend([0; 16]);
        bytes.push(0x84);
        bytes.extend(&(block.len() as u32).to_be_bytes()[1..]);
        bytes.extend(block);
        bytes
    }

    /// An MP3 file with these ID3v2.4 frames and a moment of silence.
    fn mp3(frames: &[(&str, &[u8])]) -> Vec<u8> {
        let size = |len: usize| [21, 14, 7, 0].map(|shift| (len >> shift) as u8 & 0x7f);
        let mut tag = Vec::new();
        for (id, content) in frames {
            tag.extend(id.as_bytes());
            tag.extend(size(content.len()));
            tag.extend([0; 2]);
            tag.extend(*content);
        }
        let mut bytes = b"ID3\x04\0\0".to_vec();
        bytes.extend(size(tag.len()));
        bytes.extend(tag);
        for _ in 0..4 {
            // MPEG 1 layer 3, 128 kbit/s, 44100 Hz.
            bytes.extend(b"\xff\xfb\x90\0");
            bytes.extend([0; 413]);
        }
        bytes
    }

    #[test]
    fn reads_lyrics_from_id3() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.mp3");
        let frames: [(&str, &[u8]); 2] = [
            ("USLT", b"\x03eng\0Plain"),
            ("TXXX", b"\x03SYNCEDLYRICS\0[00:01.00]Timed"),
        ];
        fs::write(&path, mp3(&frames)).unwrap();
        let found = lyrics(&path);
        assert_eq!(found.len(), 2);
        assert!(found.contains(&"Plain".to_owned()));
        assert!(found.contains(&"[00:01.00]Timed".to_owned()));
    }

    #[test]
    fn reads_lyrics_from_vorbis_comments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.flac");
        for name in [
            "LYRICS",
            "SYNCEDLYRICS",
            "syncedlyrics",
            "UNSYNCEDLYRICS",
            "UNSYNCED LYRICS",
        ] {
            fs::write(&path, flac(&[(name, "Words")])).unwrap();
            assert_eq!(lyrics(&path), ["Words"], "{name}");
        }
    }

    #[test]
    fn reads_years() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.flac");
        let year = |comments: &[(&str, &str)]| {
            fs::write(&path, flac(comments)).unwrap();
            read(&path).year
        };
        assert_eq!(year(&[("DATE", "2004")]), Some(2004));
        assert_eq!(year(&[("DATE", "2004-05-06")]), Some(2004));
        assert_eq!(year(&[("DATE", "2004/05")]), Some(2004));
        assert_eq!(year(&[("DATE", " 2004")]), Some(2004));
        assert_eq!(year(&[("DATE", "98")]), None);
        assert_eq!(year(&[("DATE", "0000")]), None);
        assert_eq!(year(&[("YEAR", "1999"), ("DATE", "2004")]), Some(1999));
    }

    #[test]
    fn falls_back_to_the_description() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.flac");
        fs::write(&path, flac(&[("DESCRIPTION", "Note")])).unwrap();
        assert_eq!(read(&path).comment.as_deref(), Some("Note"));
        let comments = [" A ", "", "B", "A"].map(|value| ("DESCRIPTION", value));
        fs::write(&path, flac(&comments)).unwrap();
        assert_eq!(read(&path).comment.as_deref(), Some("A, B"));
        let comments = [("DESCRIPTION", "Note"), ("COMMENT", "Real")];
        fs::write(&path, flac(&comments)).unwrap();
        assert_eq!(read(&path).comment.as_deref(), Some("Real"));
    }

    #[test]
    fn reads_the_codec_and_comment_of_dsd() {
        let chunk = |id: &[u8], content: &[u8]| {
            let size = (content.len() as u64).to_be_bytes();
            [id, &size[..], content].concat()
        };
        let properties = [
            b"SND ".to_vec(),
            chunk(b"FS  ", &2_822_400u32.to_be_bytes()),
            chunk(b"CHNL", b"\0\x02SLFTSRGT"),
            chunk(b"CMPR", b"DSD \0\0"),
        ];
        // The date and kind of one comment, then its length and text.
        let comments = b"\0\x01\x07\xd4\x05\x06\0\0\0\0\0\0\0\0\0\x0aMy comment";
        let content = [
            b"DSD ".to_vec(),
            chunk(b"FVER", b"\x01\x05\0\0"),
            chunk(b"COMT", comments),
            chunk(b"PROP", &properties.concat()),
            chunk(b"DSD ", &[0x69; 64]),
        ];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.dff");
        fs::write(&path, chunk(b"FRM8", &content.concat())).unwrap();
        let track = read(&path);
        assert_eq!(track.codec.as_deref(), Some("DSD"));
        assert_eq!(track.comment.as_deref(), Some("My comment"));
    }

    #[test]
    fn reads_the_comment_chunk_of_aiff() {
        let chunk = |id: &[u8], content: &[u8]| {
            let size = (content.len() as u32).to_be_bytes();
            [id, &size[..], content].concat()
        };
        let content = [
            b"AIFF".to_vec(),
            // One channel, one frame, 16 bits, 44100 Hz.
            chunk(
                b"COMM",
                b"\0\x01\0\0\0\x01\0\x10\x40\x0e\xac\x44\0\0\0\0\0\0",
            ),
            // The date and marker of one comment, then its length and text.
            chunk(b"COMT", b"\0\x01\0\0\0\0\0\0\0\x04Note"),
            chunk(b"SSND", &[0; 10]),
        ];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.aiff");
        fs::write(&path, chunk(b"FORM", &content.concat())).unwrap();
        assert_eq!(read(&path).comment.as_deref(), Some("Note"));
    }

    #[test]
    fn a_bad_frame_does_not_hide_lyrics_and_art() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.mp3");
        let bad: [(&str, &[u8]); 2] = [("TDRC", "\x032004年".as_bytes()), ("TXXX", b"\x03")];
        for frame in bad {
            let frames: [(&str, &[u8]); 3] = [
                frame,
                ("USLT", b"\x03eng\0Plain"),
                ("APIC", b"\x03image/png\0\x03\0cover"),
            ];
            fs::write(&path, mp3(&frames)).unwrap();
            assert_eq!(lyrics(&path), ["Plain"], "{frame:?}");
            assert_eq!(embedded_art(&path), [b"cover"], "{frame:?}");
        }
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
