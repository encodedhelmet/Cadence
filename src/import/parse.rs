// SPDX-License-Identifier: GPL-3.0-only

//! Reading playlist files, without looking at the files they name.
//!
//! The content comes from anywhere, so nothing here may panic or take more than a little memory.

use crate::export::Format;
use std::collections::HashSet;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

/// More entries than this are not a playlist that anyone made.
const MAX_ENTRIES: usize = 50_000;
/// Enough for that many entries with all that players write about them.
const MAX_NODES: u32 = 2_000_000;
/// For one XML element, and for the whole document. The parser compares all attributes of an
/// element with each other, and copies the namespaces of an element to those inside it.
const MAX_ATTRIBUTES: usize = 1_000;
const MAX_PREFIXES: usize = 64;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    pub title: Option<String>,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// What the entry may mean, most likely first. Never empty.
    File {
        meanings: Vec<Location>,
        /// It may just as well be the address of something that is not a file.
        doubtful: bool,
    },
    /// A web radio station or anything else that is not a file.
    Stream,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// Absolute, or relative to the playlist.
    pub path: PathBuf,
    /// From a drive or a share, as Windows names them. No such path exists here.
    pub foreign: bool,
}

/// Returns `None` if the content is no playlist in a known format.
pub fn parse(file: &Path, bytes: &[u8]) -> Option<Parsed> {
    let decoded = decode_utf16(bytes);
    let bytes = match &decoded {
        Some(text) => text.as_bytes(),
        None => bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes),
    };
    // No text has these, and no file name either.
    if bytes.contains(&0) {
        return None;
    }
    let start = bytes.trim_ascii_start();
    let starts_with = |mark: &[u8]| {
        start
            .get(..mark.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(mark))
    };
    // The content knows better than the name.
    let parsed = if starts_with(b"<") {
        xml(&text(start))?
    } else if starts_with(b"[playlist]") {
        pls(bytes)
    } else if starts_with(b"#EXTM3U") {
        m3u(bytes)
    } else {
        match Format::of(file)? {
            Format::M3u8 | Format::M3u => m3u(bytes),
            Format::Pls => pls(bytes),
            Format::Xspf | Format::Wpl => return None,
        }
    };
    (parsed.entries.len() <= MAX_ENTRIES).then_some(parsed)
}

/// Text that starts with the mark of UTF-16.
pub fn decode_utf16(bytes: &[u8]) -> Option<String> {
    let (rest, unit): (_, fn([u8; 2]) -> u16) = match bytes {
        [0xFF, 0xFE, rest @ ..] => (rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => (rest, u16::from_be_bytes),
        _ => return None,
    };
    let units = rest.as_chunks().0.iter().map(|&pair| unit(pair));
    let chars = char::decode_utf16(units);
    Some(
        chars
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect(),
    )
}

/// UTF-8, or else the code page of old players for Windows, which contains Latin-1.
pub fn text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&byte| windows_1252(byte)).collect(),
    }
}

fn windows_1252(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž',
        '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
        'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// Lines without white space around them, whichever system they are from.
fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes
        .split(|byte| matches!(byte, b'\n' | b'\r'))
        .map(<[u8]>::trim_ascii)
        .filter(|line| !line.is_empty())
}

/// The value behind a key, which may be written in any case.
fn value<'a>(line: &'a [u8], key: &str) -> Option<&'a [u8]> {
    let (start, value) = line.split_at_checked(key.len())?;
    start
        .eq_ignore_ascii_case(key.as_bytes())
        .then(|| value.trim_ascii())
}

fn m3u(bytes: &[u8]) -> Parsed {
    let mut parsed = Parsed::default();
    for line in lines(bytes) {
        if let Some(title) = value(line, "#PLAYLIST:") {
            parsed.title = Some(text(title));
        } else if !line.starts_with(b"#") {
            parsed.entries.push(path_or_uri(line));
        }
        if parsed.entries.len() > MAX_ENTRIES {
            break;
        }
    }
    parsed
}

fn pls(bytes: &[u8]) -> Parsed {
    let mut title = None;
    let mut files = Vec::new();
    for line in lines(bytes) {
        // Written by GNOME's players.
        if let Some(name) = value(line, "X-GNOME-Title=") {
            title = Some(text(name));
        } else if let Some(rest) = value(line, "File")
            && let Some(equals) = rest.iter().position(|&byte| byte == b'=')
            && let Ok(number) = std::str::from_utf8(&rest[..equals])
            && let Ok(number) = number.trim().parse::<u64>()
        {
            let location = rest[equals + 1..].trim_ascii();
            if !location.is_empty() {
                files.push((number, path_or_uri(location)));
            }
        }
        if files.len() > MAX_ENTRIES {
            break;
        }
    }
    files.sort_by_key(|(number, _)| *number);
    Parsed {
        title,
        entries: files.into_iter().map(|(_, entry)| entry).collect(),
    }
}

/// XSPF or WPL.
///
/// The parser has no access to anything but this text. It refuses document type definitions, and
/// so has no entities to expand.
fn xml(text: &str) -> Option<Parsed> {
    if is_slow(text) {
        tracing::warn!("refused a playlist that would take too long to read");
        return None;
    }
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_NODES,
        ..Default::default()
    };
    let document = roxmltree::Document::parse_with_options(text, options)
        .inspect_err(|why| tracing::warn!(%why, "malformed playlist"))
        .ok()?;
    let root = document.root_element();
    let is = |node: &roxmltree::Node, name: &str| node.tag_name().name().eq_ignore_ascii_case(name);
    let child = |node: roxmltree::Node<'_, '_>, name: &str| {
        let child = node.children().find(|node| is(node, name))?;
        Some(child.text().unwrap_or_default().trim().to_owned())
    };
    if is(&root, "playlist") {
        let tracks = root.descendants().filter(|node| is(node, "track"));
        let entries = tracks.map(|track| {
            // A track may have several locations, any of which will do.
            let locations = track.children().filter(|node| is(node, "location"));
            let entries: Vec<Entry> = locations
                .filter_map(|node| node.text())
                .map(|text| uri_or_path(text.trim().as_bytes()))
                .collect();
            let files = |entry| match entry {
                Entry::File { meanings, .. } => meanings,
                Entry::Stream => Vec::new(),
            };
            let meanings: Vec<Location> = entries.into_iter().flat_map(files).collect();
            if meanings.is_empty() {
                Entry::Stream
            } else {
                Entry::File {
                    meanings,
                    doubtful: false,
                }
            }
        });
        Some(Parsed {
            title: child(root, "title"),
            entries: entries.take(MAX_ENTRIES + 1).collect(),
        })
    } else if is(&root, "smil") {
        let head = root.children().find(|node| is(node, "head"));
        let media = root.descendants().filter(|node| is(node, "media"));
        let entries = media
            .filter_map(|node| node.attribute("src"))
            .map(|source| path_or_uri(source.trim().as_bytes()));
        Some(Parsed {
            title: head.and_then(|head| child(head, "title")),
            entries: entries.take(MAX_ENTRIES + 1).collect(),
        })
    } else {
        None
    }
}

/// Whether XML has more attributes or namespaces than any playlist needs. Counts too many rather
/// than too few, as some of what looks like them may be text.
fn is_slow(text: &str) -> bool {
    let attributes = |element: &str| element.bytes().filter(|&byte| byte == b'=').count();
    let prefixes: HashSet<&str> = text
        .split("xmlns:")
        .skip(1)
        .filter_map(|rest| rest.split(|c: char| c == '=' || c.is_whitespace()).next())
        .collect();
    prefixes.len() > MAX_PREFIXES
        || text
            .split('<')
            .any(|element| attributes(element) > MAX_ATTRIBUTES)
}

/// An entry of a format that holds paths, and URIs in their place.
fn path_or_uri(text: &[u8]) -> Entry {
    match scheme(text) {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case(b"file") => file_uri(rest),
        Some((_, rest)) if rest.starts_with(b"//") => Entry::Stream,
        // Such as `cdda:1`. It may also be a file with a colon in its name.
        Some(_) => file(meanings(text, false), true),
        None => file(meanings(text, false), false),
    }
}

/// An entry of a format that holds URIs, which may be relative.
fn uri_or_path(text: &[u8]) -> Entry {
    match scheme(text) {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case(b"file") => file_uri(rest),
        Some(_) => Entry::Stream,
        None => file(meanings(text, true), false),
    }
}

fn file(meanings: Vec<Location>, doubtful: bool) -> Entry {
    if meanings.is_empty() {
        Entry::Stream
    } else {
        Entry::File { meanings, doubtful }
    }
}

/// Splits off the scheme of a URI. A single letter is a drive instead.
fn scheme(text: &[u8]) -> Option<(&[u8], &[u8])> {
    let colon = text.iter().position(|&byte| byte == b':')?;
    let (scheme, rest) = (&text[..colon], &text[colon + 1..]);
    let valid = |byte: &u8| byte.is_ascii_alphanumeric() || b"+-.".contains(byte);
    (scheme.len() > 1 && scheme[0].is_ascii_alphabetic() && scheme.iter().all(valid))
        .then_some((scheme, rest))
}

/// `rest` is what follows `file:`.
fn file_uri(rest: &[u8]) -> Entry {
    let path = match rest.strip_prefix(b"//") {
        Some(rest) => {
            let end = rest.iter().position(|byte| matches!(byte, b'/' | b'\\'));
            let (host, path) = rest.split_at(end.unwrap_or(rest.len()));
            if host.is_empty() || host.eq_ignore_ascii_case(b"localhost") {
                path
            } else {
                // A share, or a drive for lack of a third slash. Neither is here.
                let mut meanings = meanings(path, true);
                for location in &mut meanings {
                    location.foreign = true;
                }
                return file(meanings, false);
            }
        }
        None => rest,
    };
    file(meanings(path, true), false)
}

/// The paths that a text may stand for, most likely first.
fn meanings(text: &[u8], uri: bool) -> Vec<Location> {
    let mut paths = vec![text.to_vec()];
    let decoded = percent_decode(text);
    // Some players write encoded paths where others write plain ones, and the reverse.
    let at = if uri { 0 } else { 1 };
    if decoded != text {
        paths.insert(at, decoded);
    }

    let paths = paths.into_iter().flat_map(|path| {
        // The name of a file is not necessarily UTF-8. A URI says so on purpose.
        let legacy = std::str::from_utf8(&path)
            .is_err()
            .then(|| self::text(&path).into_bytes());
        match legacy {
            Some(legacy) if uri => vec![path, legacy],
            Some(legacy) => vec![legacy, path],
            None => vec![path],
        }
    });
    let paths = paths.flat_map(|path| {
        if !path.contains(&b'\\') {
            return vec![path];
        }
        let slashes: Vec<u8> = path
            .iter()
            .map(|&byte| if byte == b'\\' { b'/' } else { byte })
            .collect();
        // Linux allows backslashes in names, but then there would be a slash as well.
        if path.contains(&b'/') && !is_foreign(&path) {
            vec![path, slashes]
        } else {
            vec![slashes, path]
        }
    });

    let share = text.starts_with(br"\\");
    let mut meanings: Vec<Location> = Vec::new();
    for path in paths {
        let foreign = share || is_foreign(&path);
        let path = if is_foreign(&path) {
            without_drive(&path).to_vec()
        } else {
            path
        };
        let location = Location {
            path: OsString::from_vec(path).into(),
            foreign,
        };
        let named = location.path.file_name().is_some();
        let valid = !location.path.as_os_str().as_encoded_bytes().contains(&0);
        if named && valid && !meanings.contains(&location) {
            meanings.push(location);
        }
    }
    meanings
}

/// Whether a path starts with a drive, such as `C:\` or, in a URI, `/C:/`.
fn is_foreign(path: &[u8]) -> bool {
    without_drive(path).len() != path.len()
}

fn without_drive(path: &[u8]) -> &[u8] {
    match path {
        [b'/', drive, b':', rest @ ..] | [drive, b':', rest @ ..]
            if drive.is_ascii_alphabetic() && matches!(rest, [b'/' | b'\\', ..]) =>
        {
            rest
        }
        _ => path,
    }
}

/// Leaves alone what is not properly encoded.
pub fn percent_decode(text: &[u8]) -> Vec<u8> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while let [first, tail @ ..] = rest {
        if let [b'%', high, low, tail @ ..] = rest
            && let (Some(high), Some(low)) = (digit(*high), digit(*low))
        {
            out.push((high * 16 + low) as u8);
            rest = tail;
        } else {
            out.push(*first);
            rest = tail;
        }
    }
    out
}
