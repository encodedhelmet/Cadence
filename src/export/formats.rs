// SPDX-License-Identifier: GPL-3.0-only

//! The playlist file formats. The writers only turn entries into bytes; they touch no files.

use crate::model::{Playlist, Track, TrackId};
use std::collections::HashMap;
use std::fmt::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Format {
    /// Extended M3U, in UTF-8 by definition.
    #[default]
    M3u8,
    /// Extended M3U, in no particular encoding by definition. See `m3u`.
    M3u,
    Pls,
    Xspf,
    /// Windows Media Player's format.
    Wpl,
}

impl Format {
    pub const ALL: [Self; 5] = [Self::M3u8, Self::M3u, Self::Pls, Self::Xspf, Self::Wpl];
    /// What the formats are called in every language, in the order of `ALL`.
    pub const NAMES: [&'static str; 5] = ["M3U8", "M3U", "PLS", "XSPF", "WPL"];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        Self::NAMES[self.index()]
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::M3u8 => "m3u8",
            Self::M3u => "m3u",
            Self::Pls => "pls",
            Self::Xspf => "xspf",
            Self::Wpl => "wpl",
        }
    }

    /// The format that a file's extension stands for.
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?;
        Self::ALL
            .into_iter()
            .find(|format| extension.eq_ignore_ascii_case(format.extension()))
    }
}

/// One entry of an exported playlist.
#[derive(Debug, Clone)]
pub struct Entry {
    pub track: Arc<Track>,
    /// The way to the file from the playlist's directory. `None` to write the absolute path.
    pub relative: Option<PathBuf>,
}

/// The entries of a playlist, with absolute paths. Files that are not in the library are kept.
pub fn entries(playlist: &Playlist, library: &HashMap<TrackId, Arc<Track>>) -> Vec<Entry> {
    let tracks = playlist.tracks.iter();
    tracks
        .map(|path| Entry {
            track: match library.get(path.as_path()) {
                Some(track) => track.clone(),
                None => Arc::new(Track::untagged(path)),
            },
            relative: None,
        })
        .collect()
}

pub fn write(format: Format, name: &str, entries: &[Entry]) -> Vec<u8> {
    match format {
        Format::M3u8 | Format::M3u => m3u(entries),
        Format::Pls => pls(entries),
        Format::Xspf => xspf(name, entries),
        Format::Wpl => wpl(name, entries),
    }
    .into_bytes()
}

/// Both kinds of M3U.
///
/// Nothing says how a `.m3u` file is encoded. Old players for Windows take it for the code page of
/// the computer, which cannot be known here and could not hold every name. Current players accept
/// UTF-8, either always or whenever the text is valid UTF-8, and file names on Linux are UTF-8
/// too. So `.m3u` gets the same content as `.m3u8`. It has no byte order mark, because readers
/// that do not expect one would miss the `#EXTM3U` behind it.
fn m3u(entries: &[Entry]) -> String {
    let mut out = String::from("#EXTM3U\n");
    for entry in entries {
        let (seconds, label) = (seconds(&entry.track), label(&entry.track));
        _ = writeln!(out, "#EXTINF:{seconds},{label}\n{}", location(entry));
    }
    out
}

fn pls(entries: &[Entry]) -> String {
    let mut out = String::from("[playlist]\n");
    for (i, entry) in entries.iter().enumerate() {
        let n = i + 1;
        _ = writeln!(out, "File{n}={}", location(entry));
        _ = writeln!(out, "Title{n}={}", label(&entry.track));
        _ = writeln!(out, "Length{n}={}", seconds(&entry.track));
    }
    _ = writeln!(out, "NumberOfEntries={}\nVersion=2", entries.len());
    out
}

/// See <https://www.xspf.org/spec>.
fn xspf(name: &str, entries: &[Entry]) -> String {
    let mut out = String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<playlist version=\"1\" xmlns=\"http://xspf.org/ns/0/\">\n",
    ));
    _ = writeln!(out, "  <title>{}</title>\n  <trackList>", xml(name));
    for entry in entries {
        let track = &entry.track;
        let tag = |tag: &Option<String>| tag.as_deref().map(xml);
        out.push_str("    <track>\n");
        for (name, text) in [
            ("location", Some(uri(entry))),
            ("title", tag(&track.title)),
            ("creator", tag(&track.artist)),
            ("album", tag(&track.album)),
            ("trackNum", track.track_number.map(|n| n.to_string())),
            (
                "duration",
                track.duration.map(|d| d.as_millis().to_string()),
            ),
        ] {
            if let Some(text) = text.filter(|text| !text.is_empty()) {
                _ = writeln!(out, "      <{name}>{text}</{name}>");
            }
        }
        out.push_str("    </track>\n");
    }
    out.push_str("  </trackList>\n</playlist>\n");
    out
}

/// There is no public specification. The structure is what Windows Media Player writes.
fn wpl(name: &str, entries: &[Entry]) -> String {
    let mut out = String::from("<?wpl version=\"1.0\"?>\n<smil>\n  <head>\n");
    for (name, content) in [
        (
            "Generator",
            concat!("Cadence -- ", env!("CARGO_PKG_VERSION")).to_owned(),
        ),
        ("ItemCount", entries.len().to_string()),
    ] {
        _ = writeln!(out, "    <meta name=\"{name}\" content=\"{content}\"/>");
    }
    _ = writeln!(out, "    <title>{}</title>", xml(name));
    out.push_str("  </head>\n  <body>\n    <seq>\n");
    for entry in entries {
        _ = writeln!(out, "      <media src=\"{}\"/>", xml(&location(entry)));
    }
    out.push_str("    </seq>\n  </body>\n</smil>\n");
    out
}

/// Whole seconds, or -1 if the length is unknown.
fn seconds(track: &Track) -> i64 {
    track.duration.map_or(-1, |length| {
        i64::try_from((length.as_millis() + 500) / 1000).unwrap_or(-1)
    })
}

/// "Artist - Title", with the file name for lack of a title.
fn label(track: &Track) -> String {
    let title = one_line(&track.display_title());
    match track.artist.as_deref().map(one_line) {
        Some(artist) if !artist.is_empty() => format!("{artist} - {title}"),
        _ => title,
    }
}

/// Control characters, and the others that XML forbids.
fn is_forbidden(c: char) -> bool {
    c.is_control() || matches!(c, '\u{FFFE}' | '\u{FFFF}')
}

/// Puts a space where there are line breaks or other forbidden characters.
fn one_line(text: &str) -> String {
    let parts = text.split(is_forbidden).filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(" ").trim().to_owned()
}

/// Text for an XML element or attribute.
fn xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if is_forbidden(c) => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// The file, for the formats that hold plain paths.
///
/// Names that would not survive as a path are written as a `file:` URI, which players understand
/// in these formats as well. It is always absolute: they would take a relative one for a path.
fn location(entry: &Entry) -> String {
    let path = entry.relative.as_deref().unwrap_or(&entry.track.id);
    match path.to_str() {
        Some(text) if is_plain(text, entry.relative.is_some()) => {
            let first = text.split('/').next().unwrap_or_default();
            // Would be read as a comment, an indentation or the scheme of a URL.
            if first.starts_with(|c: char| c == '#' || c.is_whitespace()) || first.contains(':') {
                format!("./{text}")
            } else {
                text.to_owned()
            }
        }
        _ => file_uri(&entry.track.id),
    }
}

fn is_plain(path: &str, relative: bool) -> bool {
    // VLC reads paths as URLs, where these characters mean something else. Other players read
    // them literally, so in a relative path they have to stay.
    let ambiguous = |c| matches!(c, '#' | '?' | '%');
    !path.contains(is_forbidden)
        && !path.ends_with(char::is_whitespace)
        && (relative || !path.contains(ambiguous))
}

/// The file as an absolute URI, or as one relative to the playlist.
fn uri(entry: &Entry) -> String {
    match &entry.relative {
        // Colons are encoded, so its start cannot be taken for a scheme.
        Some(path) => percent_encode(path),
        None => file_uri(&entry.track.id),
    }
}

fn file_uri(path: &Path) -> String {
    format!("file://{}", percent_encode(path))
}

/// Encodes all bytes but slashes and those that RFC 3986 calls unreserved.
pub fn percent_encode(path: &Path) -> String {
    let mut out = String::new();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::time::Duration;

    fn path(bytes: &[u8]) -> &Path {
        Path::new(OsStr::from_bytes(bytes))
    }

    fn untagged(file: &[u8], relative: Option<&[u8]>) -> Entry {
        Entry {
            track: Arc::new(Track::untagged(path(file))),
            relative: relative.map(|bytes| path(bytes).to_owned()),
        }
    }

    fn tagged(file: &str, artist: &str, title: &str, millis: u64) -> Entry {
        let track = Track {
            title: Some(title.into()),
            artist: Some(artist.into()),
            album: Some("R&B <Hits>".into()),
            track_number: Some(3),
            duration: Some(Duration::from_millis(millis)),
            ..Track::untagged(Path::new(file))
        };
        Entry {
            track: Arc::new(track),
            relative: None,
        }
    }

    fn sample() -> Vec<Entry> {
        vec![
            tagged("/m/a b.mp3", "Ann", "One", 61_500),
            tagged("/m/é.mp3", "A&B", "\"Two\"\r\n<2>\u{1}", 400),
            untagged(b"/m/a b.mp3", None),
        ]
    }

    fn text(format: Format, name: &str, entries: &[Entry]) -> String {
        String::from_utf8(write(format, name, entries)).unwrap()
    }

    #[test]
    fn m3u() {
        let expected = "#EXTM3U\n\
            #EXTINF:62,Ann - One\n/m/a b.mp3\n\
            #EXTINF:0,A&B - \"Two\" <2>\n/m/é.mp3\n\
            #EXTINF:-1,a b\n/m/a b.mp3\n";
        assert_eq!(text(Format::M3u8, "Mix", &sample()), expected);
        assert_eq!(text(Format::M3u, "Mix", &sample()), expected);
    }

    #[test]
    fn pls() {
        let expected = "[playlist]\n\
            File1=/m/a b.mp3\nTitle1=Ann - One\nLength1=62\n\
            File2=/m/é.mp3\nTitle2=A&B - \"Two\" <2>\nLength2=0\n\
            File3=/m/a b.mp3\nTitle3=a b\nLength3=-1\n\
            NumberOfEntries=3\nVersion=2\n";
        assert_eq!(text(Format::Pls, "Mix", &sample()), expected);
    }

    #[test]
    fn xspf() {
        let expected = r#"<?xml version="1.0" encoding="UTF-8"?>
<playlist version="1" xmlns="http://xspf.org/ns/0/">
  <title>Q&amp;A &lt;1&gt;</title>
  <trackList>
    <track>
      <location>file:///m/a%20b.mp3</location>
      <title>One</title>
      <creator>Ann</creator>
      <album>R&amp;B &lt;Hits&gt;</album>
      <trackNum>3</trackNum>
      <duration>61500</duration>
    </track>
    <track>
      <location>file:///m/%C3%A9.mp3</location>
      <title>&quot;Two&quot;  &lt;2&gt; </title>
      <creator>A&amp;B</creator>
      <album>R&amp;B &lt;Hits&gt;</album>
      <trackNum>3</trackNum>
      <duration>400</duration>
    </track>
    <track>
      <location>file:///m/a%20b.mp3</location>
    </track>
  </trackList>
</playlist>
"#;
        assert_eq!(text(Format::Xspf, "Q&A <1>", &sample()), expected);
    }

    #[test]
    fn wpl() {
        let mut entries = sample();
        entries.push(untagged(b"/m/\"R&B\".mp3", None));
        let expected = format!(
            r#"<?wpl version="1.0"?>
<smil>
  <head>
    <meta name="Generator" content="Cadence -- {}"/>
    <meta name="ItemCount" content="4"/>
    <title>Q&amp;A &lt;1&gt;</title>
  </head>
  <body>
    <seq>
      <media src="/m/a b.mp3"/>
      <media src="/m/é.mp3"/>
      <media src="/m/a b.mp3"/>
      <media src="/m/&quot;R&amp;B&quot;.mp3"/>
    </seq>
  </body>
</smil>
"#,
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(text(Format::Wpl, "Q&A <1>", &entries), expected);
    }

    #[test]
    fn empty_playlists() {
        assert_eq!(text(Format::M3u, "x", &[]), "#EXTM3U\n");
        assert_eq!(
            text(Format::Pls, "x", &[]),
            "[playlist]\nNumberOfEntries=0\nVersion=2\n"
        );
        assert!(text(Format::Xspf, "x", &[]).contains("<trackList>\n  </trackList>"));
        assert!(text(Format::Wpl, "x", &[]).contains("<seq>\n    </seq>"));
    }

    #[test]
    fn awkward_file_names() {
        let plain = |file: &[u8], relative| location(&untagged(file, relative));
        assert_eq!(plain(b"/m/x.mp3", Some(b"../x.mp3")), "../x.mp3");
        // Some players take paths for URLs, but only an absolute one can be replaced by one.
        assert_eq!(plain(b"/m/100% #1?", None), "file:///m/100%25%20%231%3F");
        assert_eq!(plain(b"/m/a #1", Some(b"a #1")), "a #1");
        // Neither comments nor schemes nor indentation.
        assert_eq!(plain(b"/m/#1", Some(b"#1")), "./#1");
        assert_eq!(plain(b"/m/ 1", Some(b" 1")), "./ 1");
        assert_eq!(plain(b"/m/a:b/c", Some(b"a:b/c")), "./a:b/c");
        // These cannot be written as a path.
        for (file, expected) in [
            (&b"/m/a\nb"[..], "file:///m/a%0Ab"),
            (b"/m/\xff", "file:///m/%FF"),
            (b"/m/a ", "file:///m/a%20"),
        ] {
            assert_eq!(plain(file, None), expected);
            assert_eq!(plain(file, file.get(3..)), expected);
        }
        let relative = uri(&untagged(b"/m/x", Some(b"../a:b #1\xff")));
        assert_eq!(relative, "../a%3Ab%20%231%FF");
    }

    #[test]
    fn missing_files_and_duplicates_are_kept() {
        let known = Arc::new(Track {
            title: Some("Known".into()),
            ..Track::untagged(Path::new("/m/a"))
        });
        let library = HashMap::from([(known.id.clone(), known)]);
        let playlist = Playlist {
            id: 1,
            name: "Mix".into(),
            tracks: ["/m/a", "/m/gone", "/m/a"].map(PathBuf::from).to_vec(),
        };
        let entries = entries(&playlist, &library);
        let titles: Vec<_> = entries.iter().map(|e| e.track.display_title()).collect();
        assert_eq!(titles, ["Known", "gone", "Known"]);
        assert_eq!(&*entries[1].track.id, Path::new("/m/gone"));
    }

    #[test]
    fn formats_are_told_by_extension() {
        for (i, format) in Format::ALL.into_iter().enumerate() {
            assert_eq!(format.index(), i);
            assert_eq!(format.name().to_lowercase(), format.extension());
            let path = format!("/a.b/c.{}", format.name());
            assert_eq!(Format::of(Path::new(&path)), Some(format));
        }
        assert_eq!(Format::of(Path::new("/a.pls/c")), None);
    }
}
