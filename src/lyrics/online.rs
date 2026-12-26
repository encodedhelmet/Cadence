// SPDX-License-Identifier: GPL-3.0-only

//! Looking up lyrics at LRCLIB, see <https://lrclib.net/docs>.
//!
//! Anyone may use it without a key, and it has times for the words of some songs. It learns the
//! title, artist, album and duration of a track, and nothing else.

use super::saved::{Content, Format};
use super::{Timing, timing};
use crate::model::Track;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use ureq::Agent;
use ureq::http::StatusCode;
use ureq::http::header::RETRY_AFTER;

const SERVICE: &str = "LRCLIB";
const ADDRESS: &str = "https://lrclib.net/api";
/// The service wants to know the name, version and address of its clients.
const USER_AGENT: &str = concat!(
    "Cadence/",
    env!("CARGO_PKG_VERSION"),
    " (",
    env!("CARGO_PKG_REPOSITORY"),
    ")"
);
/// For one request, from start to end.
const TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Between two requests, as the service asks for.
const PAUSE: Duration = Duration::from_millis(300);
/// When the service has too much to do and does not say for how long.
const BUSY: Duration = Duration::from_secs(60);
const MAX_BUSY: Duration = Duration::from_secs(60 * 60);
/// A search returns up to 20 songs with their lyrics, each in three formats.
const MAX_RESPONSE: u64 = 8 * 1024 * 1024;
/// Seconds by which the durations of the same recording may differ. The service allows 2.
const TOLERANCE: f64 = 2.5;

/// What identifies a song.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Query {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    /// Seconds
    pub duration: Option<u64>,
}

impl Query {
    /// `None` if the tags say too little to find the right song.
    pub fn new(track: &Track) -> Option<Self> {
        let text = |text: &Option<String>| {
            let text = text.as_deref()?.trim();
            (!text.is_empty()).then(|| text.to_owned())
        };
        let query = Self {
            title: text(&track.title)?,
            artist: text(&track.artist)?,
            album: text(&track.album),
            duration: track.duration.map(|d| d.as_secs_f64().round() as u64),
        };
        match query.duration {
            // The service knows no others.
            Some(duration) => (1..=3600).contains(&duration),
            None => query.album.is_some(),
        }
        .then_some(query)
    }

    /// FNV-1a, which stays the same, unlike the hashes of the standard library.
    pub fn hash(&self) -> u64 {
        let duration = self.duration.map(|duration| duration.to_string());
        let parts = [
            Some(self.title.as_str()),
            Some(&self.artist),
            self.album.as_deref(),
            duration.as_deref(),
        ];
        let bytes = parts
            .into_iter()
            .flat_map(|part| part.unwrap_or_default().bytes().chain([0]));
        bytes.fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
    }
}

/// A path below `ADDRESS` with its parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub path: &'static str,
    pub parameters: Vec<(&'static str, String)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    track_name: Option<String>,
    artist_name: Option<String>,
    album_name: Option<String>,
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    has_word_sync: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
    lyricsfile: Option<String>,
}

/// Finds the best lyrics of a song. `get` returns the body of a response, or `None` for a 404.
pub fn find(
    query: &Query,
    get: impl Fn(Request) -> Result<Option<Vec<u8>>, String>,
) -> Result<Option<Content>, String> {
    let malformed = |why: serde_json::Error| format!("{SERVICE}: {why}");
    let mut parameters = vec![
        ("track_name", query.title.clone()),
        ("artist_name", query.artist.clone()),
    ];
    parameters.extend(query.album.clone().map(|album| ("album_name", album)));
    let duration = query.duration.map(|duration| duration.to_string());
    parameters.extend(duration.map(|duration| ("duration", duration)));
    let exact = get(Request {
        path: "get",
        parameters,
    })?;
    let exact: Option<Record> = exact
        .map(|body| serde_json::from_slice(&body))
        .transpose()
        .map_err(malformed)?;
    let exact = exact.filter(|record| matches(query, record));
    if exact.as_ref().is_some_and(|record| record.instrumental) {
        return Ok(None);
    }
    let exact = exact.and_then(|record| content(&record));
    if exact
        .as_ref()
        .is_some_and(|(timing, _)| *timing == Timing::Words)
    {
        return Ok(exact.map(|(_, content)| content));
    }

    // The same recording is often there several times, and maybe with times for words.
    let search = get(Request {
        path: "search",
        parameters: vec![
            ("track_name", without_notes(&query.title)),
            ("artist_name", main_artist(&query.artist).to_owned()),
        ],
    });
    let records: Vec<Record> = match search {
        Ok(Some(body)) => serde_json::from_slice(&body).map_err(malformed)?,
        Ok(None) => Vec::new(),
        Err(why) if exact.is_some() => {
            tracing::warn!(%why, "searching for better lyrics");
            Vec::new()
        }
        Err(why) => return Err(why),
    };
    let found = records
        .iter()
        .filter(|record| matches(query, record) && !record.instrumental)
        .filter_map(|record| {
            let (timing, content) = content(record)?;
            let difference = match (record.duration, query.duration) {
                (Some(a), Some(b)) => (a - b as f64).abs().round() as u64,
                _ => 0,
            };
            let key = (timing, Reverse(difference), same_album(query, record));
            Some((key, content))
        })
        // The first of equals, as the service puts the best first.
        .rev()
        .max_by_key(|(key, _)| *key)
        .map(|((timing, ..), content)| (timing, content));
    Ok(match (exact, found) {
        (Some(exact), Some(found)) if found.0 > exact.0 => Some(found),
        (exact, found) => exact.or(found),
    }
    .map(|(_, content)| content))
}

/// The lyrics of a record in the format with the finest times.
fn content(record: &Record) -> Option<(Timing, Content)> {
    let read = |format, text: &Option<String>| {
        let content = Content {
            service: SERVICE.to_owned(),
            format,
            text: text.clone()?,
        };
        let timing = timing(&content.parse(None)?);
        Some((timing, content))
    };
    let words = record
        .has_word_sync
        .then(|| read(Format::Lyricsfile, &record.lyricsfile))
        .flatten()
        .filter(|(timing, _)| *timing == Timing::Words);
    words
        .or_else(|| read(Format::Lrc, &record.synced_lyrics))
        .or_else(|| read(Format::Lrc, &record.plain_lyrics))
}

fn matches(query: &Query, record: &Record) -> bool {
    let (Some(title), Some(artist)) = (&record.track_name, &record.artist_name) else {
        return false;
    };
    let duration = match (query.duration, record.duration) {
        (Some(a), Some(b)) => (a as f64 - b).abs() <= TOLERANCE,
        // Other versions tend to be on other albums.
        _ => same_album(query, record),
    };
    duration && same(&without_notes(&query.title), &without_notes(title)) && {
        let other = main_artist(artist);
        let ours = main_artist(&query.artist);
        same(&query.artist, artist)
            || artists(artist).any(|artist| same(ours, artist))
            || artists(&query.artist).any(|artist| same(other, artist))
    }
}

fn same_album(query: &Query, record: &Record) -> bool {
    match (&query.album, &record.album_name) {
        (Some(a), Some(b)) => same(&without_notes(a), &without_notes(b)),
        _ => false,
    }
}

/// Whether two names are equal but for case, punctuation and spaces.
fn same(a: &str, b: &str) -> bool {
    let words = |text: &str| -> String {
        let text = text.to_lowercase().replace('&', " and ");
        let text = text.strip_prefix("the ").unwrap_or(&text);
        text.chars().filter(|c| c.is_alphanumeric()).collect()
    };
    match (words(a), words(b)) {
        // Nothing but punctuation.
        (a_words, b_words) if a_words.is_empty() || b_words.is_empty() => a.trim() == b.trim(),
        (a, b) => a == b,
    }
}

/// A title without mentions of guests and remasters, which not everyone writes. Others stay, as a
/// live version or a remix has other times.
fn without_notes(title: &str) -> String {
    let is_note = |text: &str| {
        let text = text.trim().to_ascii_lowercase();
        let guest = ["feat.", "feat ", "ft.", "ft ", "featuring "];
        guest.iter().any(|mark| text.starts_with(mark)) || text.contains("remaster")
    };
    let mut rest = title;
    let mut kept = String::new();
    while let Some(open) = rest.find(['(', '[']) {
        let Some(length) = rest[open..].find([')', ']']) else {
            break;
        };
        let end = open + length;
        if is_note(&rest[open + 1..end]) {
            kept.push_str(&rest[..open]);
        } else {
            kept.push_str(&rest[..=end]);
        }
        rest = &rest[end + 1..];
    }
    kept.push_str(rest);
    if let Some((start, note)) = kept.rsplit_once(" - ")
        && is_note(note)
    {
        kept.truncate(start.len());
    }
    let kept = before(&kept, &GUEST_MARKS).trim();
    // A song may be called just that.
    if kept.is_empty() { title } else { kept }.to_owned()
}

const GUEST_MARKS: [&str; 4] = [" feat. ", " feat ", " ft. ", " featuring "];

/// The text before the first of the marks, which are lower case.
fn before<'a>(text: &'a str, marks: &[&str]) -> &'a str {
    let lower = text.to_ascii_lowercase();
    let end = marks.iter().filter_map(|mark| lower.find(mark)).min();
    &text[..end.unwrap_or(text.len())]
}

fn main_artist(artist: &str) -> &str {
    let name = before(artist, &GUEST_MARKS);
    let name = before(name, &[", ", ";", " / "]).trim();
    if name.is_empty() { artist } else { name }
}

/// Everyone who is named as an artist, as far as that can be told.
fn artists(artist: &str) -> impl Iterator<Item = &str> {
    let mut rest = artist;
    std::iter::from_fn(move || {
        const MARKS: [&str; 11] = [
            " feat. ",
            " feat ",
            " ft. ",
            " featuring ",
            ", ",
            ";",
            " / ",
            " & ",
            " and ",
            " x ",
            " with ",
        ];
        if rest.is_empty() {
            return None;
        }
        let name = before(rest, &MARKS);
        let after = &rest[name.len()..];
        let mark = MARKS
            .iter()
            .filter(|mark| {
                after
                    .get(..mark.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(mark))
            })
            .map(|mark| mark.len())
            .max();
        rest = &after[mark.unwrap_or(after.len())..];
        Some(name)
    })
}

/// When the service may be asked again, and why not sooner.
static NOT_BEFORE: Mutex<Option<Instant>> = Mutex::new(None);

/// Sends a request. `None` if the service has nothing.
pub fn get(request: Request) -> Result<Option<Vec<u8>>, String> {
    static AGENT: LazyLock<Agent> = LazyLock::new(|| {
        Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            .max_redirects(3)
            .user_agent(USER_AGENT)
            .timeout_global(Some(TIMEOUT))
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .build()
            .into()
    });
    let failed = |why: ureq::Error| format!("{SERVICE}: {why}");
    let lock = || NOT_BEFORE.lock().unwrap_or_else(PoisonError::into_inner);

    if let Some(wait) = lock().and_then(|time| time.checked_duration_since(Instant::now())) {
        if wait > PAUSE {
            return Err(format!("{SERVICE} is busy"));
        }
        thread::sleep(wait);
    }
    let response = AGENT
        .get(format!("{ADDRESS}/{}", request.path))
        .query_pairs(request.parameters)
        .call();
    *lock() = Some(Instant::now() + PAUSE);
    let mut response = response.map_err(failed)?;
    match response.status() {
        StatusCode::OK => {
            let body = response.body_mut().with_config().limit(MAX_RESPONSE);
            body.read_to_vec().map(Some).map_err(failed)
        }
        StatusCode::NOT_FOUND => Ok(None),
        status @ (StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE) => {
            let wait = response.headers().get(RETRY_AFTER);
            let wait = wait.and_then(|wait| wait.to_str().ok()?.trim().parse().ok());
            let wait = wait.map_or(BUSY, Duration::from_secs).min(MAX_BUSY);
            // Not at the same moment as everyone else.
            let wait = wait.mul_f64(1.0 + rand::random::<f64>() * 0.3) + PAUSE;
            *lock() = Some(Instant::now() + wait);
            Err(format!("{SERVICE}: {status}"))
        }
        status => Err(format!("{SERVICE}: {status}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::cell::RefCell;

    fn query() -> Query {
        Query {
            title: "The Song".into(),
            artist: "Band".into(),
            album: Some("Album".into()),
            duration: Some(200),
        }
    }

    fn record(title: &str, artist: &str, duration: f64) -> Value {
        json!({
            "trackName": title, "artistName": artist, "albumName": "Other", "duration": duration,
            "instrumental": false, "hasWordSync": false, "plainLyrics": "plain",
            "syncedLyrics": format!("[00:01]{title} {duration:.1}"), "lyricsfile": "lines: []",
        })
    }

    fn with_words(mut record: Value, word: &str) -> Value {
        record["hasWordSync"] = true.into();
        let text = format!("lines: [{{start_ms: 1, words: [{{start_ms: 1, text: {word}}}]}}]");
        record["lyricsfile"] = text.into();
        record
    }

    /// Looks the song up in these answers. Returns the text of the lyrics, and the paths asked for.
    fn ask(
        query: &Query,
        exact: Option<Value>,
        search: Result<Value, String>,
    ) -> (Result<Option<String>, String>, Vec<&'static str>) {
        let paths = RefCell::new(Vec::new());
        let found = find(query, |request| {
            paths.borrow_mut().push(request.path);
            match request.path {
                "get" => Ok(exact.as_ref().map(|value| value.to_string().into_bytes())),
                _ => search.clone().map(|value| Some(value.to_string().into())),
            }
        });
        let text = |content: Content| content.parse(None).unwrap().lines[0].text.clone();
        (found.map(|found| found.map(text)), paths.into_inner())
    }

    #[test]
    fn needs_title_and_artist() {
        let mut track = Track::untagged("/a.mp3".as_ref());
        track.duration = Some(Duration::from_millis(199_600));
        assert_eq!(Query::new(&track), None);
        track.title = Some(" Title ".into());
        assert_eq!(Query::new(&track), None);
        track.artist = Some(" ".into());
        assert_eq!(Query::new(&track), None);
        track.artist = Some("Artist".into());
        let query = Query::new(&track).unwrap();
        assert_eq!((query.title.as_str(), query.duration), ("Title", Some(200)));
        // Without a duration, the album has to do.
        track.duration = None;
        assert_eq!(Query::new(&track), None);
        track.album = Some("Album".into());
        assert!(Query::new(&track).is_some());
        track.duration = Some(Duration::from_secs(4000));
        assert_eq!(Query::new(&track), None);
    }

    #[test]
    fn sends_what_identifies_the_song() {
        let requests = RefCell::new(Vec::new());
        let mut query = query();
        query.title = "Song (feat. Guest)".into();
        query.artist = "Band, Other".into();
        let found = find(&query, |request| {
            requests.borrow_mut().push(request);
            Ok(None)
        });
        assert_eq!(found, Ok(None));
        let requests = requests.into_inner();
        assert_eq!(
            requests[0].parameters,
            [
                ("track_name", "Song (feat. Guest)".into()),
                ("artist_name", "Band, Other".into()),
                ("album_name", "Album".into()),
                ("duration", "200".into()),
            ]
        );
        assert_eq!(
            requests[1].parameters,
            [
                ("track_name", "Song".into()),
                ("artist_name", "Band".into())
            ]
        );
    }

    #[test]
    fn prefers_words_then_the_closest_duration() {
        let exact = record("The Song", "Band", 200.0);
        let words = with_words(record("The Song", "Band", 201.0), "word");
        let some = |text: &str| Ok(Some(text.to_owned()));
        // Nothing better to look for.
        let direct = with_words(exact.clone(), "direct");
        let (found, paths) = ask(&query(), Some(direct), Err("unused".into()));
        assert_eq!((found, paths), (some("direct"), vec!["get"]));

        let others = json!([record("The Song", "Band", 199.0), words]);
        let (found, paths) = ask(&query(), Some(exact.clone()), Ok(others));
        assert_eq!((found, paths), (some("word"), vec!["get", "search"]));

        let others = json!([
            record("The Song", "Band", 202.0),
            record("The Song", "Band", 199.0),
            record("The Song", "Band", 190.0),
        ]);
        let (found, _) = ask(&query(), None, Ok(others.clone()));
        assert_eq!(found, some("The Song 199.0"));
        let (found, _) = ask(&query(), Some(exact.clone()), Ok(others));
        assert_eq!(found, some("The Song 200.0"));

        // A failed search is no reason to drop what was found, but it is no proof of absence.
        let (found, _) = ask(&query(), Some(exact), Err("down".into()));
        assert_eq!(found, some("The Song 200.0"));
        let (found, _) = ask(&query(), None, Err("down".into()));
        assert_eq!(found, Err("down".into()));
    }

    #[test]
    fn refuses_other_songs() {
        for (title, artist, duration, expected) in [
            ("The Song", "Band", 200.0, true),
            ("the song!", "The Band", 202.4, true),
            ("Song (2011 Remaster)", "Band feat. Guest", 198.0, true),
            ("The Song - Remastered 2009", "Guest & Band", 200.0, true),
            ("The Song", "Band", 203.0, false),
            ("The Song (Live)", "Band", 200.0, false),
            ("The Song - Remix", "Band", 200.0, false),
            ("The Songs", "Band", 200.0, false),
            ("The Song", "Bandits", 200.0, false),
            ("The Song", "", 200.0, false),
        ] {
            let record = record(title, artist, duration);
            let (exact, _) = ask(&query(), Some(record.clone()), Ok(json!([])));
            let (searched, _) = ask(&query(), None, Ok(json!([record])));
            assert_eq!(exact, searched);
            assert_eq!(exact.unwrap().is_some(), expected, "{title}, {artist}");
        }
        // Without a duration, only the album tells.
        let mut query = query();
        query.duration = None;
        let mut record = record("The Song", "Band", 100.0);
        let (found, _) = ask(&query, Some(record.clone()), Ok(json!([])));
        assert_eq!(found, Ok(None));
        record["albumName"] = "ALBUM (Remastered)".into();
        let (found, _) = ask(&query, Some(record), Ok(json!([])));
        assert!(found.unwrap().is_some());
    }

    #[test]
    fn compares_names() {
        assert!(same("Don’t Stop", "don't stop"));
        assert!(same("Simon & Garfunkel", "Simon and Garfunkel"));
        assert!(!same("???", "!!!") && same("???", "???"));
        assert!(!same("", "a"));
        assert!(same("夜に駆ける", "夜に駆ける") && !same("夜", "駆"));
        for title in [
            "(feat. Guest)",
            "Open (",
            "Closed )",
            "ÄÖ (Live) [é]",
            " - ",
        ] {
            _ = without_notes(title);
        }
        assert_eq!(without_notes("(feat. Guest)"), "(feat. Guest)");
        assert_eq!(without_notes("A (Live) [feat. B] ft. C"), "A (Live)");
        let all: Vec<_> = artists("Ä Feat. B & C, D x É").collect();
        assert_eq!(all, ["Ä", "B", "C", "D", "É"]);
        assert_eq!(main_artist("AC/DC"), "AC/DC");
    }

    #[test]
    fn unusable_answers() {
        let mut instrumental = record("The Song", "Band", 200.0);
        instrumental["instrumental"] = true.into();
        let (found, paths) = ask(&query(), Some(instrumental), Err("unused".into()));
        assert_eq!((found, paths), (Ok(None), vec!["get"]));

        // The other formats stand in for a broken one.
        let mut broken = record("The Song", "Band", 200.0);
        broken["hasWordSync"] = true.into();
        broken["lyricsfile"] = "{".into();
        let (found, _) = ask(&query(), Some(broken.clone()), Ok(json!([])));
        assert_eq!(found.unwrap().unwrap(), "The Song 200.0");
        broken["syncedLyrics"] = Value::Null;
        let (found, _) = ask(&query(), Some(broken.clone()), Ok(json!([])));
        assert_eq!(found.unwrap().unwrap(), "plain");
        broken["plainLyrics"] = " ".into();
        let (found, _) = ask(&query(), Some(broken), Ok(json!([])));
        assert_eq!(found, Ok(None));

        // Not what was asked for, so it does not count as a miss.
        for (exact, search) in [
            (Some(json!([])), json!([])),
            (None, json!({"message": "?"})),
        ] {
            assert!(ask(&query(), exact, Ok(search)).0.is_err());
        }
    }
}
