// SPDX-License-Identifier: GPL-3.0-only

use super::parse::{Entry, Parsed, parse};
use super::*;
use crate::export;
use crate::model::Track;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::sync::Arc;

/// A music folder with these files, and the library that a scan of it gives.
struct Fixture {
    dir: tempfile::TempDir,
    files: Files,
}

impl Fixture {
    fn new(names: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in names {
            let path = dir.path().join("music").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let files = Files::new(
            names
                .iter()
                .map(|name| dir.path().join("music").join(name).into())
                .collect(),
        );
        Self { dir, files }
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn import(&self, name: &str, content: &[u8]) -> Result<Imported, String> {
        let path = self.root().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        read(&path, path.parent(), &self.files)
    }

    /// The tracks found, below the music folder, with a `?` before those that were not.
    fn tracks(&self, name: &str, content: &[u8]) -> Vec<String> {
        self.shown(&self.import(name, content).unwrap())
    }

    fn shown(&self, imported: &Imported) -> Vec<String> {
        let music = self.root().join("music");
        let shown = imported
            .tracks
            .iter()
            .map(|path| match path.strip_prefix(&music) {
                Ok(path) if music.join(path).exists() => path.display().to_string(),
                _ => format!("?{}", path.display()),
            });
        shown.collect()
    }
}

/// The most likely meaning of each entry.
fn first_paths(name: &str, content: &[u8]) -> Vec<String> {
    let parsed = parse(Path::new(name), content).unwrap();
    let paths = parsed.entries.iter().map(|entry| match entry {
        Entry::File { meanings, .. } => {
            let mark = if meanings[0].foreign { "!" } else { "" };
            format!("{mark}{}", meanings[0].path.display())
        }
        Entry::Stream => "stream".into(),
    });
    paths.collect()
}

#[test]
fn every_format_survives_a_round_trip() {
    let names: [&[u8]; 9] = [
        b"plain.mp3",
        "é ü 日本.mp3".as_bytes(),
        b"#1 50% of?%41.mp3",
        b" lead",
        b"trail ",
        b"a\nb.mp3",
        b"bad\xff.mp3",
        b"R&B <\"x\">'.mp3",
        b"c:d\\e.mp3",
    ];
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    let mut paths: Vec<PathBuf> = names
        .iter()
        .map(|name| music.join(OsStr::from_bytes(name)))
        .collect();
    for path in &paths {
        fs::write(path, "").unwrap();
    }
    let files = Files::new(paths.iter().map(|path| path.as_path().into()).collect());
    // Duplicates and missing files are kept too.
    paths.push(paths[0].clone());
    paths.push(music.join("gone.mp3"));

    for format in Format::ALL {
        for relative in [false, true] {
            let mut entries: Vec<export::Entry> = paths
                .iter()
                .map(|path| export::Entry {
                    track: Arc::new(Track::untagged(path)),
                    relative: None,
                })
                .collect();
            if relative {
                export::make_relative(&mut entries, &music);
            }
            let file = music.join(format!("List.{}", format.extension()));
            fs::write(&file, export::write(format, "Q&A <1>", &entries)).unwrap();
            let imported = read(&file, file.parent(), &files).unwrap();
            assert_eq!(imported.tracks, paths, "{format:?} {relative}");
            assert_eq!((imported.found, imported.missing), (10, 1));
            let title = match format {
                Format::Xspf | Format::Wpl => "Q&A <1>",
                _ => "List",
            };
            assert_eq!(imported.name, title);
        }
    }
}

#[test]
fn vlc() {
    let xspf = br#"<?xml version="1.0" encoding="UTF-8"?>
<playlist xmlns="http://xspf.org/ns/0/" xmlns:vlc="http://www.videolan.org/vlc/playlist/ns/0/" version="1">
	<title>Playlist</title>
	<trackList>
		<track>
			<location>file:///home/ann/Music/A%20%26%20B/One.mp3</location>
			<title>One</title>
			<duration>1000</duration>
			<extension application="http://www.videolan.org/vlc/playlist/0">
				<vlc:id>0</vlc:id>
			</extension>
		</track>
		<track><location>https://radio.example/live</location></track>
	</trackList>
	<extension application="http://www.videolan.org/vlc/playlist/0">
		<vlc:item tid="0"/>
	</extension>
</playlist>"#;
    let expected = ["/home/ann/Music/A & B/One.mp3", "stream"];
    assert_eq!(first_paths("a.xspf", xspf), expected);
    let m3u = b"#EXTM3U\n#EXTINF:1,Ann - One\n#EXTVLCOPT:network-caching=1000\n\
        file:///C:/Music/One%20more.mp3\n";
    assert_eq!(first_paths("a.m3u", m3u), ["!/Music/One more.mp3"]);
}

#[test]
fn rhythmbox() {
    let pls = b"[playlist]\nX-GNOME-Title=Evening\nNumberOfEntries=2\n\
        File1=file:///home/ann/Music/One%20more.ogg\nTitle1=One\n\
        File2=../Two.ogg\nTitle2=Two\n";
    let parsed = parse(Path::new("a.pls"), pls).unwrap();
    assert_eq!(parsed.title.as_deref(), Some("Evening"));
    let expected = ["/home/ann/Music/One more.ogg", "../Two.ogg"];
    assert_eq!(first_paths("a.pls", pls), expected);
}

#[test]
fn foobar2000() {
    let m3u8 = b"\xEF\xBB\xBF#EXTM3U\r\n#EXTINF:215,Bj\xC3\xB6rk - J\xC3\xB3ga\r\n\
        D:\\Music\\Bj\xC3\xB6rk\\J\xC3\xB3ga.flac\r\nBj\xC3\xB6rk\\Hunter.flac\r\n\
        \\\\nas\\share\\x.flac\r\n";
    let expected = [
        "!/Music/Björk/Jóga.flac",
        "Björk/Hunter.flac",
        "!//nas/share/x.flac",
    ];
    assert_eq!(first_paths("a.m3u8", m3u8), expected);
}

#[test]
fn windows_media_player() {
    let wpl = br#"<?wpl version="1.0"?>
<smil>
    <head>
        <meta name="Generator" content="Microsoft Windows Media Player -- 12.0.7601.18526"/>
        <meta name="ItemCount" content="2"/>
        <author/>
        <title>Road &amp; trip</title>
    </head>
    <body>
        <seq>
            <media src="..\Artist\Album\01 It&apos;s.wma" albumTitle="Album" tid="{0-0}"/>
            <media src="C:\Users\Ann\Music\02.mp3"/>
        </seq>
    </body>
</smil>"#;
    let parsed = parse(Path::new("a.wpl"), wpl).unwrap();
    assert_eq!(parsed.title.as_deref(), Some("Road & trip"));
    let expected = ["../Artist/Album/01 It's.wma", "!/Users/Ann/Music/02.mp3"];
    assert_eq!(first_paths("a.wpl", wpl), expected);
}

#[test]
fn old_encodings() {
    // Winamp's lists are in the code page of the computer.
    assert_eq!(
        first_paths("a.m3u", b"Bj\xF6rk \x80.mp3\r\n"),
        ["Björk €.mp3"]
    );
    let utf16 = |bytes: fn(u16) -> [u8; 2]| -> Vec<u8> {
        "\u{FEFF}#EXTM3U\r\nBjörk\\𝄞.mp3\r\n"
            .encode_utf16()
            .flat_map(bytes)
            .collect()
    };
    for content in [utf16(u16::to_le_bytes), utf16(u16::to_be_bytes)] {
        assert_eq!(first_paths("a.m3u", &content), ["Björk/𝄞.mp3"]);
    }
    let latin = b"<?xml version='1.0' encoding='ISO-8859-1'?><playlist version='1'>\
        <title>\xC9t\xE9</title><trackList/></playlist>";
    let parsed = parse(Path::new("a.xspf"), latin).unwrap();
    assert_eq!(parsed.title.as_deref(), Some("Été"));
}

#[test]
fn legacy_names_on_disk_are_found() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(OsStr::from_bytes(b"\xE9t\xE9.mp3"));
    fs::write(&path, "").unwrap();
    let files = Files::new(vec![path.as_path().into()]);
    let list = dir.path().join("a.m3u");
    fs::write(&list, b"\xE9t\xE9.mp3\n").unwrap();
    let imported = read(&list, list.parent(), &files).unwrap();
    assert_eq!((imported.tracks, imported.found), (vec![path], 1));
}

#[test]
fn content_goes_before_the_extension() {
    let titled = |name: &str, content: &[u8]| parse(Path::new(name), content);
    let m3u = b"  #extm3u\n#PLAYLIST: Mix \na.mp3";
    let expected = titled("a.m3u", m3u).unwrap();
    assert_eq!(expected.title.as_deref(), Some("Mix"));
    for name in ["a.pls", "a.wpl", "a.txt", "a"] {
        assert_eq!(titled(name, m3u).unwrap(), expected);
    }
    assert_eq!(
        first_paths("a.m3u", b"[Playlist]\nfile1 = b.mp3"),
        ["b.mp3"]
    );
    let wpl = b"<smil><body><seq><media src='c.mp3'/></seq></body></smil>";
    assert_eq!(first_paths("a.xspf", wpl), ["c.mp3"]);
    // Without a mark, the extension has to do.
    assert_eq!(first_paths("a.M3U", b"d.mp3"), ["d.mp3"]);
    for name in ["a.txt", "a", "a.xspf", "a.wpl"] {
        assert_eq!(titled(name, b"d.mp3"), None);
    }
}

#[test]
fn addresses_are_told_from_files() {
    let m3u = b"http://a.example/x.mp3\nHTTPS://a.example\nmms://b\n\
        file://localhost/x/1.mp3\nfile:/x/2.mp3\nFILE:///x/3%zz.mp3\n\
        file://nas/share/4.mp3\n/x/a://b\n";
    let expected = [
        "stream",
        "stream",
        "stream",
        "/x/1.mp3",
        "/x/2.mp3",
        "/x/3%zz.mp3",
        "!/share/4.mp3",
        "/x/a://b",
    ];
    assert_eq!(first_paths("a.m3u", m3u), expected);
    // `cdda:1` is no file, unless there is one of that name.
    let f = Fixture::new(&["a.mp3", "Take: 2.mp3"]);
    let imported = f
        .import("music/a.m3u", b"a.mp3\ncdda:1\nTake: 2.mp3\nhttp://x/y")
        .unwrap();
    assert_eq!(f.shown(&imported), ["a.mp3", "Take: 2.mp3"]);
    assert_eq!((imported.missing, imported.streams), (0, 2));
}

#[test]
fn malformed_files_do_no_harm() {
    let xspf = export::write(Format::Xspf, "x", &[]);
    let nested = "<a>".repeat(200_000);
    let samples: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"\0\x01\x02".to_vec(),
        b"\xFF\xFE\x00".to_vec(),
        b"\xFF\xFE\x00\xD8\x41".to_vec(),
        b"\x89PNG\r\n\x1A\n\0\0\0\rIHDR".to_vec(),
        b"<".to_vec(),
        b"<html><body/></html>".to_vec(),
        nested.clone().into_bytes(),
        format!("<playlist>{nested}").into_bytes(),
        xspf[..xspf.len() - 20].to_vec(),
        b"[playlist]\nFile=\nFile99999999999999999999999=a\nFilex=b\nFile1\nFile2=\n".to_vec(),
        b"#EXTM3U\nfile:\nfile://\nfile:///\n:\n//\n..\n.\n%\n%4\nC:\\\n\\\\\n\\\n".to_vec(),
        b"#EXTM3U\nfile:///a%00b\n%00\n".to_vec(),
        b"<smil><media/><media src=''/><media src='%'/></smil>".to_vec(),
        b"<playlist><track/><track><location/></track></playlist>".to_vec(),
    ];
    let f = Fixture::new(&["a.mp3"]);
    for (i, sample) in samples.iter().enumerate() {
        for name in ["x", "x.m3u", "x.pls", "x.xspf", "x.wpl"] {
            _ = f.import(name, sample);
            // Cut off anywhere, it is still harmless.
            for end in 0..sample.len().min(100) {
                _ = parse(Path::new(name), &sample[..end]);
            }
        }
        if i < 10 {
            assert_eq!(parse(Path::new("x.xspf"), sample), None, "sample {i}");
        }
    }
}

#[test]
fn entities_are_not_expanded() {
    let secret = tempfile::NamedTempFile::new().unwrap();
    fs::write(secret.path(), "secret").unwrap();
    for definition in [
        format!("<!ENTITY e SYSTEM \"file://{}\">", secret.path().display()),
        "<!ENTITY a \"aaaaaaaaaa\"><!ENTITY e \"&a;&a;&a;&a;&a;&a;\">".into(),
    ] {
        let xml = format!(
            "<!DOCTYPE playlist [{definition}]><playlist><title>&e;</title><trackList>\
             <track><location>a.mp3</location></track></trackList></playlist>"
        );
        assert_eq!(parse(Path::new("a.xspf"), xml.as_bytes()), None);
    }
}

/// The parser compares each attribute of an element with all others, and copies the namespaces of
/// an element to those inside it.
#[test]
fn xml_that_is_slow_to_parse_is_refused() {
    let track = "<track><location>a.mp3</location></track>";
    let attributes: String = (0..2_000).map(|i| format!(" a{i}=''")).collect();
    let prefixes: String = (0..200).map(|i| format!(" xmlns:a{i}='u'")).collect();
    let nested: String = (0..200).map(|i| format!("<a xmlns:a{i}='u'>")).collect();
    for text in [
        format!("<playlist{attributes}>{track}</playlist>"),
        format!("<playlist{prefixes}>{track}</playlist>"),
        format!("<playlist>{track}{nested}{}</playlist>", "</a>".repeat(200)),
    ] {
        assert_eq!(parse(Path::new("a.xspf"), text.as_bytes()), None);
    }
    // The same prefix for each track is common.
    let text = "<track xmlns:vlc='u' vlc:id='1'><location>a.mp3</location></track>".repeat(5_000);
    let text = format!("<playlist>{text}</playlist>");
    let parsed = parse(Path::new("a.xspf"), text.as_bytes()).unwrap();
    assert_eq!(parsed.entries.len(), 5_000);
}

#[test]
fn sizes_are_limited() {
    let many = "a\n".repeat(60_000);
    assert_eq!(parse(Path::new("a.m3u"), many.as_bytes()), None);
    let f = Fixture::new(&["a.mp3"]);
    let path = f.root().join("big.m3u");
    fs::File::create(&path)
        .unwrap()
        .set_len(MAX_SIZE + 1)
        .unwrap();
    assert!(matches!(read_file(&path), Ok(None)));
    // Neither a directory nor a pipe is waited for.
    assert!(read_file(f.root()).is_err());
    assert!(read_file(&f.root().join("gone.m3u")).is_err());
}

#[test]
fn paths_are_found_from_the_playlist() {
    let f = Fixture::new(&["A/1.mp3", "B/2.mp3"]);
    let content = b"A/1.mp3\n./A/../B/2.mp3\nB\\2.mp3\nA/gone.mp3\n";
    let gone = format!("?{}/music/A/gone.mp3", f.root().display());
    let expected = ["A/1.mp3", "B/2.mp3", "B/2.mp3", &gone];
    assert_eq!(f.tracks("music/a.m3u", content), expected);
    let absolute = format!("{}/music/A/1.mp3", f.root().display());
    assert_eq!(f.tracks("a.m3u", absolute.as_bytes()), ["A/1.mp3"]);
}

#[test]
fn symbolic_links_are_seen_through() {
    let f = Fixture::new(&["A/1.mp3"]);
    symlink(f.root().join("music"), f.root().join("link")).unwrap();
    symlink("1.mp3", f.root().join("music/A/other.mp3")).unwrap();
    let content = format!("{}/link/A/other.mp3", f.root().display());
    assert_eq!(f.tracks("a.m3u", content.as_bytes()), ["A/1.mp3"]);
}

#[test]
fn files_outside_the_library_are_kept_as_they_are() {
    let f = Fixture::new(&["A/1.mp3"]);
    fs::create_dir_all(f.root().join("other/A")).unwrap();
    let other = f.root().join("other/A/1.mp3");
    fs::write(&other, "").unwrap();
    let other = fs::canonicalize(other).unwrap();
    // Something like it is in the library, but this one is here.
    let imported = f.import("other/a.m3u", b"A/1.mp3").unwrap();
    assert_eq!((imported.found, imported.missing), (0, 1));
    assert_eq!(imported.tracks, [other]);
}

#[test]
fn paths_from_elsewhere_are_matched_by_their_end() {
    let f = Fixture::new(&["X/A/1.mp3", "Y/A/1.mp3", "X/B/2.mp3", "X/C/Song.mp3"]);
    let import = |line: &str| {
        let imported = f.import("lists/a.m3u", line.as_bytes()).ok()?;
        (imported.found == 1).then(|| f.shown(&imported).remove(0))
    };
    let some = |path: &str| Some(path.to_owned());
    assert_eq!(import("/home/ann/B/2.mp3"), some("X/B/2.mp3"));
    assert_eq!(import("C:\\Music\\b\\2.MP3"), some("X/B/2.mp3"));
    // The longest match decides, if there is just one.
    assert_eq!(import("/mnt/y/A/1.mp3"), some("Y/A/1.mp3"));
    assert_eq!(import("/mnt/z/A/1.mp3"), None);
    // Another directory means another file.
    assert_eq!(import("/home/ann/D/2.mp3"), None);
    assert_eq!(import("C:\\2.mp3"), None);
    // The playlist does not say which directory it means.
    assert_eq!(import("Song.mp3"), some("X/C/Song.mp3"));
    assert_eq!(import("1.mp3"), None);
}

#[test]
fn unknown_directory() {
    // As with an old document portal, which does not tell where the playlist is.
    let f = Fixture::new(&["A/1.mp3"]);
    let path = f.root().join("a.m3u");
    fs::write(&path, "A/1.mp3\nA/gone.mp3\n/x/gone.mp3").unwrap();
    let imported = read(&path, None, &f.files).unwrap();
    assert_eq!(f.shown(&imported), ["A/1.mp3", "?/x/gone.mp3"]);
    assert_eq!((imported.found, imported.missing), (1, 2));
}

#[test]
fn nothing_is_made_of_nothing() {
    let f = Fixture::new(&["A/1.mp3"]);
    let why = |content: &[u8]| f.import("a.m3u", content).unwrap_err();
    let empty = why(b"#EXTM3U\n");
    assert_eq!(why(b"http://a.example/"), empty);
    assert_ne!(why(b"C:\\x\\y.mp3"), empty);
    assert_ne!(why(b"\0"), empty);
}

#[test]
fn playlists_are_named() {
    let path = Path::new("/a/Road trip.m3u");
    assert_eq!(name(None, path), "Road trip");
    assert_eq!(name(Some(" \n "), path), "Road trip");
    assert_eq!(name(Some(" Mix\n2 "), path), "Mix 2");
    assert_eq!(name(Some(&"é".repeat(999)), path), "é".repeat(MAX_TITLE));
    assert_eq!(Parsed::default().title, None);
}
