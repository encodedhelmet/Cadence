// SPDX-License-Identifier: GPL-3.0-only

//! The small covers in the lists.
//!
//! The application asks for the covers of the rows in view after every message, and only as many
//! jobs start as may run at once. Whatever is still missing is asked for again when a job is done,
//! so no work queues up for rows that have been scrolled past. A job reads the files of one album,
//! and scales down the pictures that are not known yet, as the tracks of an album usually share one.

use crate::metadata;
use crate::model::TrackId;
use cosmic::widget::image::Handle;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::thread;

/// Width and height of a cover in a list, at a scale of 1.
pub const SIZE: f32 = 38.0;
/// Scales beyond this one get slightly blurred covers.
const MAX_SCALE: f32 = 4.0;
/// Bytes of pixels to keep. Always enough for `MAX_WANTED` covers.
const CAPACITY: usize = 16 * 1024 * 1024;
/// Rows to serve at once, which is more than fit on a screen.
const MAX_WANTED: usize = 128;
/// Tracks to read in one job. Fewer keep up better with scrolling.
const MAX_TRACKS: usize = 8;
/// Pictures with more pixels, or more bytes of them, are ignored.
const MAX_PIXELS: u64 = 40_000_000;
const MAX_DECODED: u64 = 160 * 1024 * 1024;

/// A picture is told apart by its content, before decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    hash: u64,
    len: usize,
    /// Pixels along each side after scaling.
    edge: u32,
}

impl Key {
    fn new(bytes: &[u8], edge: u32) -> Self {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        Self {
            hash: hasher.finish(),
            len: bytes.len(),
            edge,
        }
    }
}

/// What a file turned out to have for a cover.
#[derive(Debug)]
struct Entry {
    key: Option<Key>,
    /// `Covers::revision` when it was read.
    revision: u64,
}

#[derive(Debug)]
struct Picture {
    handle: Handle,
    size: usize,
    /// `Covers::clock` when it was last in view.
    used: u64,
}

/// An album in one directory, or a single file if it is not tagged with an album.
type Group = (PathBuf, Option<String>);

#[derive(Debug)]
pub struct Covers {
    edge: u32,
    /// Counts what makes everything out of date. Old covers stay until their files are read again.
    revision: u64,
    clock: u64,
    tracks: HashMap<TrackId, Entry>,
    pictures: HashMap<Key, Picture>,
    /// Bytes in `pictures`.
    size: usize,
    capacity: usize,
    /// What the running jobs are reading.
    running: HashSet<Group>,
    max_jobs: usize,
}

impl Default for Covers {
    fn default() -> Self {
        Self {
            edge: edge(SIZE, 1.0),
            revision: 0,
            clock: 0,
            tracks: HashMap::new(),
            pictures: HashMap::new(),
            size: 0,
            capacity: CAPACITY,
            running: HashSet::new(),
            // Leave the interface and the decoding of audio some room.
            max_jobs: thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4)),
        }
    }
}

impl Covers {
    pub fn get(&self, id: &TrackId) -> Option<&Handle> {
        let key = self.tracks.get(id)?.key?;
        self.pictures.get(&key).map(|picture| &picture.handle)
    }

    /// The files may have changed, so read them again.
    pub fn refresh(&mut self) {
        // Tracks that nobody has looked at since the last time may be gone.
        self.tracks
            .retain(|_, entry| entry.revision == self.revision);
        self.revision += 1;
    }

    pub fn set_scale(&mut self, scale: f32) {
        let edge = edge(SIZE, scale);
        if edge != self.edge {
            self.edge = edge;
            self.revision += 1;
        }
    }

    /// Takes the tracks in view with their albums, and returns the jobs to start for them.
    pub fn request<'a>(
        &mut self,
        wanted: impl Iterator<Item = (&'a TrackId, Option<&'a str>)>,
    ) -> Vec<Job> {
        self.clock += 1;
        let mut jobs: Vec<Job> = Vec::new();
        for (id, album) in wanted.take(MAX_WANTED) {
            if let Some(entry) = self.tracks.get(id) {
                let picture = entry.key.and_then(|key| self.pictures.get_mut(&key));
                let complete = picture.is_some() || entry.key.is_none();
                if let Some(picture) = picture {
                    picture.used = self.clock;
                }
                if complete && entry.revision == self.revision {
                    continue;
                }
            }
            let group = match (album, id.parent()) {
                (Some(album), Some(dir)) => (dir.to_owned(), Some(album.to_owned())),
                _ => (id.to_path_buf(), None),
            };
            if let Some(job) = jobs.iter_mut().find(|job| job.group == group) {
                if job.tracks.len() < MAX_TRACKS && !job.tracks.contains(id) {
                    job.tracks.push(id.clone());
                }
            } else if self.running.len() < self.max_jobs && self.running.insert(group.clone()) {
                jobs.push(Job {
                    group,
                    tracks: vec![id.clone()],
                    known: self.pictures.keys().copied().collect(),
                    edge: self.edge,
                    revision: self.revision,
                });
            }
        }
        jobs
    }

    /// Takes in what a job found.
    pub fn finish(&mut self, loaded: Loaded) {
        self.running.remove(&loaded.group);
        for (key, handle) in loaded.pictures {
            let size = match &handle {
                Handle::Rgba { pixels, .. } => pixels.len(),
                _ => 0,
            };
            let used = self.clock;
            self.pictures.entry(key).or_insert_with(|| {
                self.size += size;
                Picture { handle, size, used }
            });
        }
        for (id, key) in loaded.tracks {
            let revision = loaded.revision;
            let newer = |entry: &Entry| entry.revision > revision;
            if !self.tracks.get(&id).is_some_and(newer) {
                self.tracks.insert(id, Entry { key, revision });
            }
        }
        while self.size > self.capacity {
            let oldest = self.pictures.iter().min_by_key(|(_, picture)| picture.used);
            let Some(key) = oldest.map(|(key, _)| *key) else {
                break;
            };
            if let Some(picture) = self.pictures.remove(&key) {
                self.size -= picture.size;
            }
        }
    }
}

/// The covers of a few tracks to find. Takes a while, so run it on another thread.
#[derive(Debug, Clone)]
pub struct Job {
    group: Group,
    tracks: Vec<TrackId>,
    /// Pictures that need no decoding.
    known: HashSet<Key>,
    edge: u32,
    revision: u64,
}

/// What a `Job` found.
#[derive(Debug, Clone)]
pub struct Loaded {
    group: Group,
    tracks: Vec<(TrackId, Option<Key>)>,
    /// Without those that were known.
    pictures: Vec<(Key, Handle)>,
    revision: u64,
}

impl Job {
    pub fn run(self) -> Loaded {
        let mut found = Found {
            known: self.known,
            edge: self.edge,
            ..Found::default()
        };
        // All tracks of a job are in the same directory.
        let mut folder = None;
        let tracks = self
            .tracks
            .into_iter()
            .map(|id| {
                let key = found.first(metadata::embedded_art(&id)).or_else(|| {
                    *folder.get_or_insert_with(|| {
                        id.parent()
                            .and_then(|dir| found.first(metadata::folder_art(dir)))
                    })
                });
                (id, key)
            })
            .collect();
        Loaded {
            group: self.group,
            tracks,
            pictures: found.pictures,
            revision: self.revision,
        }
    }

    /// The result if the job could not be carried out.
    pub fn nothing(&self) -> Loaded {
        Loaded {
            group: self.group.clone(),
            tracks: self.tracks.iter().map(|id| (id.clone(), None)).collect(),
            pictures: Vec::new(),
            revision: self.revision,
        }
    }
}

/// The cover of one track, in another size than those in the lists.
pub fn load(id: TrackId, size: f32, scale: f32) -> Option<Handle> {
    let job = Job {
        group: (id.to_path_buf(), None),
        tracks: vec![id],
        known: HashSet::new(),
        edge: edge(size, scale),
        revision: 0,
    };
    job.run().pictures.pop().map(|(_, handle)| handle)
}

/// The cover of the current track, in the forms that the interface shows.
#[derive(Debug, Clone)]
pub struct Art {
    pub cover: Handle,
    /// The middle of the cover, `BANNER_RATIO` times as wide as high, fading out downwards.
    pub banner: Handle,
}

pub const BANNER_RATIO: f32 = 1.5;

impl Art {
    pub fn new(cover: Handle) -> Self {
        let banner = banner(&cover).unwrap_or_else(|| cover.clone());
        Self { cover, banner }
    }
}

/// Cropped here, as the image widget may draw what it crops beyond its bounds.
fn banner(cover: &Handle) -> Option<Handle> {
    let Handle::Rgba {
        width,
        height,
        pixels,
        ..
    } = cover
    else {
        return None;
    };
    let picture = image::RgbaImage::from_raw(*width, *height, pixels.to_vec())?;
    let (width, height) = (*width as f32, *height as f32);
    let w = width.min(height * BANNER_RATIO).round().max(1.0);
    let h = height.min(width / BANNER_RATIO).round().max(1.0);
    let (x, y) = ((width - w) / 2.0, (height - h) / 2.0);
    let view = image::imageops::crop_imm(&picture, x as u32, y as u32, w as u32, h as u32);
    let mut banner = view.to_image();
    for (_, y, pixel) in banner.enumerate_pixels_mut() {
        let visible = banner_opacity((y as f32 + 0.5) / h);
        pixel.0[3] = (f32::from(pixel.0[3]) * visible).round() as u8;
    }
    let (w, h) = banner.dimensions();
    Some(Handle::from_rgba(w, h, banner.into_raw()))
}

/// How visible the banner is this far down, from 0.0 to 1.0. Text goes on its lower part.
fn banner_opacity(y: f32) -> f32 {
    const STOPS: [(f32, f32); 5] = [
        (0.0, 1.0),
        (0.25, 1.0),
        (0.6, 0.18),
        (0.95, 0.0),
        (1.0, 0.0),
    ];
    STOPS
        .windows(2)
        .find(|stops| y <= stops[1].0)
        .map_or(0.0, |stops| {
            let [(from, a), (to, b)] = [stops[0], stops[1]];
            a + (b - a) * (y - from) / (to - from)
        })
}

/// The pictures that a job came across.
#[derive(Default)]
struct Found {
    known: HashSet<Key>,
    broken: HashSet<Key>,
    pictures: Vec<(Key, Handle)>,
    edge: u32,
}

impl Found {
    /// The first picture that can be shown.
    fn first(&mut self, candidates: impl IntoIterator<Item = Vec<u8>>) -> Option<Key> {
        candidates.into_iter().find_map(|bytes| {
            let key = Key::new(&bytes, self.edge);
            if self.known.contains(&key) {
                return Some(key);
            }
            if self.broken.contains(&key) {
                return None;
            }
            let Some(picture) = decode(&bytes, self.edge) else {
                self.broken.insert(key);
                return None;
            };
            self.known.insert(key);
            let (width, height) = picture.dimensions();
            let handle = Handle::from_rgba(width, height, picture.into_raw());
            self.pictures.push((key, handle));
            Some(key)
        })
    }
}

/// Pixels along each side of a cover.
fn edge(size: f32, scale: f32) -> u32 {
    let scale = if scale.is_finite() { scale } else { 1.0 };
    (size * scale.clamp(1.0, MAX_SCALE)).ceil() as u32
}

/// Decodes a picture and scales the square in its middle to `edge`. `None` if it is damaged, too
/// large or in an unknown format.
fn decode(bytes: &[u8], edge: u32) -> Option<RgbaImage> {
    // The files can come from anywhere, so do not rely on the decoders to never panic.
    catch_unwind(AssertUnwindSafe(|| try_decode(bytes, edge)))
        .unwrap_or_else(|_| anyhow::bail!("the decoder panicked"))
        .inspect_err(|why| tracing::debug!(%why, "unusable cover"))
        .ok()
}

fn try_decode(bytes: &[u8], edge: u32) -> anyhow::Result<RgbaImage> {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()?
        .into_decoder()?;
    let (width, height) = decoder.dimensions();
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 || pixels > MAX_PIXELS || decoder.total_bytes() > MAX_DECODED {
        anyhow::bail!("{width} × {height} pixels");
    }
    let orientation = decoder.orientation()?;
    let mut picture = shrink(DynamicImage::from_decoder(decoder)?, edge);
    picture.apply_orientation(orientation);
    Ok(picture.into_rgba8())
}

fn shrink(mut picture: DynamicImage, edge: u32) -> DynamicImage {
    let (width, height) = (picture.width(), picture.height());
    let side = width.min(height);
    if width != height {
        picture = picture.crop_imm((width - side) / 2, (height - side) / 2, side, side);
    }
    if side <= edge {
        return picture;
    }
    // Transparent pixels have a colour too, which must not bleed into their neighbours.
    let transparent = picture.color().has_alpha();
    if transparent {
        let mut pixels = picture.into_rgba8();
        for pixel in pixels.pixels_mut() {
            let [r, g, b, a] = pixel.0.map(u32::from);
            let multiply = |c: u32| ((c * a + 127) / 255) as u8;
            pixel.0 = [multiply(r), multiply(g), multiply(b), a as u8];
        }
        picture = pixels.into();
    }
    // The better filter is slow on large pictures, and makes no difference that early.
    if side > edge * 4 {
        picture = picture.thumbnail_exact(edge * 2, edge * 2);
    }
    picture = picture.resize_exact(edge, edge, FilterType::Lanczos3);
    if transparent {
        let mut pixels = picture.into_rgba8();
        for pixel in pixels.pixels_mut() {
            let [r, g, b, a] = pixel.0.map(u32::from);
            let divide = |c: u32| (c * 255 + a / 2).checked_div(a).unwrap_or(0).min(255) as u8;
            pixel.0 = [divide(r), divide(g), divide(b), a as u8];
        }
        picture = pixels.into();
    }
    picture
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::tests::wav;
    use image::{ImageFormat, Rgba};
    use std::fs;
    use std::path::Path;

    fn encode(picture: RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        let picture = DynamicImage::from(picture).into_rgb8();
        picture.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    fn plain(shade: u8) -> Vec<u8> {
        let pixel = Rgba([shade, shade, shade, 255]);
        encode(RgbaImage::from_pixel(100, 100, pixel), ImageFormat::Png)
    }

    /// A WAV file with an ID3v2 tag that holds these pictures as front covers.
    fn song(dir: &Path, name: &str, pictures: &[&[u8]]) -> TrackId {
        let synchsafe = |n: usize| [21, 14, 7, 0].map(|shift| (n >> shift & 0x7f) as u8);
        let mut frames = Vec::new();
        for (i, picture) in pictures.iter().enumerate() {
            let mut frame = format!("\0image/png\0\x03{i}\0").into_bytes();
            frame.extend(*picture);
            frames.extend(b"APIC");
            frames.extend(synchsafe(frame.len()));
            frames.extend([0, 0]);
            frames.extend(frame);
        }
        let mut tag = b"ID3\x04\0\0".to_vec();
        tag.extend(synchsafe(frames.len()));
        tag.extend(frames);
        if tag.len() % 2 == 1 {
            tag.push(0);
        }
        let mut bytes = wav(1);
        if !pictures.is_empty() {
            bytes.extend(b"ID3 ");
            bytes.extend((tag.len() as u32).to_le_bytes());
            bytes.extend(tag);
        }
        let size = bytes.len() as u32 - 8;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        path.into()
    }

    /// Asks for the covers of these tracks of one album until all are there. Returns how many
    /// pictures were decoded.
    fn show(covers: &mut Covers, tracks: &[TrackId]) -> usize {
        let mut decoded = 0;
        loop {
            let jobs = covers.request(tracks.iter().map(|id| (id, Some("Album"))));
            if jobs.is_empty() {
                return decoded;
            }
            for job in jobs {
                let loaded = job.run();
                decoded += loaded.pictures.len();
                covers.finish(loaded);
            }
        }
    }

    fn shade(handle: Option<&Handle>) -> Option<u8> {
        match handle? {
            Handle::Rgba { pixels, .. } => Some(pixels[0]),
            _ => None,
        }
    }

    #[test]
    fn banners_are_the_middle_of_the_cover() {
        // Each pixel tells where it was.
        let cover = |width: u32, height: u32| {
            let picture = RgbaImage::from_fn(width, height, |x, y| {
                image::Rgba([x as u8, y as u8, 0, 255])
            });
            Handle::from_rgba(width, height, picture.into_raw())
        };
        for (size, expected, first) in [
            ((90, 90), (90, 60), [0, 15, 0, 255]),
            ((180, 60), (90, 60), [45, 0, 0, 255]),
            ((60, 180), (60, 40), [0, 70, 0, 255]),
        ] {
            let Some(Handle::Rgba {
                width,
                height,
                pixels,
                ..
            }) = banner(&cover(size.0, size.1))
            else {
                panic!("no banner");
            };
            assert_eq!((width, height), expected);
            assert_eq!(pixels[..4], first);
            assert_eq!(pixels[pixels.len() - 1], 0, "not faded out");
        }
        assert!(banner(&cover(1, 1)).is_some());
    }

    #[test]
    fn embedded_covers_win_and_broken_ones_do_not_count() {
        let dir = tempfile::tempdir().unwrap();
        let tracks = [
            song(dir.path(), "embedded.wav", &[&plain(10)]),
            song(dir.path(), "bare.wav", &[]),
            song(dir.path(), "broken.wav", &[b"broken"]),
            song(dir.path(), "second.wav", &[b"broken", &plain(20)]),
            dir.path().join("gone.wav").into(),
        ];
        let mut covers = Covers::default();
        show(&mut covers, &tracks);
        let shades = |covers: &Covers| tracks.each_ref().map(|id| shade(covers.get(id)));
        assert_eq!(shades(&covers), [Some(10), None, None, Some(20), None]);

        // The better name is unusable, so the next one stands in.
        fs::write(dir.path().join("cover.png"), "broken").unwrap();
        fs::write(dir.path().join("folder.png"), plain(30)).unwrap();
        covers.refresh();
        show(&mut covers, &tracks);
        let expected = [10, 30, 30, 20, 30].map(Some);
        assert_eq!(shades(&covers), expected);
        // The now-playing bar shows the same.
        let large = tracks
            .clone()
            .map(|id| shade(load(id, 160.0, 2.0).as_ref()));
        assert_eq!(large, expected);
    }

    #[test]
    fn equal_pictures_are_decoded_and_held_once() {
        let dir = tempfile::tempdir().unwrap();
        let cover = plain(10);
        let tracks: Vec<_> = (0..20)
            .map(|i| song(dir.path(), &format!("{i}.wav"), &[&cover]))
            .collect();
        let mut covers = Covers::default();
        assert_eq!(show(&mut covers, &tracks), 1);
        assert_eq!(covers.pictures.len(), 1);
        let first = covers.get(&tracks[0]).unwrap().id();
        assert!(
            tracks
                .iter()
                .all(|id| covers.get(id).unwrap().id() == first)
        );
    }

    #[test]
    fn missing_covers_are_looked_up_once_until_a_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let tracks = [song(dir.path(), "a.wav", &[])];
        let mut covers = Covers::default();
        show(&mut covers, &tracks);
        fs::write(dir.path().join("cover.png"), plain(10)).unwrap();
        show(&mut covers, &tracks);
        assert_eq!(shade(covers.get(&tracks[0])), None);
        covers.refresh();
        show(&mut covers, &tracks);
        assert_eq!(shade(covers.get(&tracks[0])), Some(10));

        // The old cover stays up until the new one is there.
        fs::write(dir.path().join("cover.png"), plain(20)).unwrap();
        covers.refresh();
        assert_eq!(shade(covers.get(&tracks[0])), Some(10));
        show(&mut covers, &tracks);
        assert_eq!(shade(covers.get(&tracks[0])), Some(20));

        // Forgotten if nobody asks for it between two scans.
        covers.refresh();
        covers.refresh();
        assert!(covers.tracks.is_empty());
    }

    #[test]
    fn results_from_before_a_refresh_are_not_final() {
        let dir = tempfile::tempdir().unwrap();
        let tracks = [song(dir.path(), "a.wav", &[&plain(10)])];
        let mut covers = Covers::default();
        let request = |covers: &mut Covers| covers.request(tracks.iter().map(|id| (id, None)));
        let early = request(&mut covers).remove(0).run();
        covers.refresh();
        song(dir.path(), "a.wav", &[&plain(20)]);
        assert!(request(&mut covers).is_empty(), "still being read");
        covers.finish(early);
        assert_eq!(shade(covers.get(&tracks[0])), Some(10));
        show(&mut covers, &tracks);
        assert_eq!(shade(covers.get(&tracks[0])), Some(20));
    }

    #[test]
    fn covers_out_of_view_the_longest_make_room() {
        let dir = tempfile::tempdir().unwrap();
        let tracks: Vec<_> = (0..4)
            .map(|i| song(dir.path(), &format!("{i}.wav"), &[&plain(i * 10)]))
            .collect();
        let mut covers = Covers::default();
        let each = (covers.edge * covers.edge * 4) as usize;
        covers.capacity = 3 * each;
        for id in &tracks[..3] {
            show(&mut covers, std::slice::from_ref(id));
        }
        assert_eq!(covers.size, 3 * each);
        // In view again, so the second is the oldest now.
        assert_eq!(show(&mut covers, &tracks[..1]), 0);
        show(&mut covers, &tracks[3..]);
        assert_eq!((covers.size, covers.pictures.len()), (3 * each, 3));
        let kept: Vec<_> = tracks.iter().map(|id| covers.get(id).is_some()).collect();
        assert_eq!(kept, [true, false, true, true]);
        // It comes back when it is needed.
        assert_eq!(show(&mut covers, &tracks[1..2]), 1);
    }

    #[test]
    fn everything_in_view_fits() {
        let largest = edge(SIZE, 100.0) as usize;
        assert!(largest * largest * 4 * MAX_WANTED <= CAPACITY);
    }

    #[test]
    fn jobs_are_few_and_small() {
        let mut covers = Covers {
            max_jobs: 2,
            ..Covers::default()
        };
        let tracks: Vec<(TrackId, String)> = (0..100)
            .map(|i| (Path::new(&format!("/{i}")).into(), format!("{}", i / 20)))
            .collect();
        let wanted = || tracks.iter().map(|(id, album)| (id, Some(album.as_str())));
        let jobs = covers.request(wanted());
        assert_eq!(jobs.len(), 2);
        assert!(jobs.iter().all(|job| job.tracks.len() == MAX_TRACKS));
        // Nothing more until one is done, whatever comes into view.
        assert!(covers.request(wanted().skip(50)).is_empty());
        covers.finish(jobs[0].nothing());
        let next = covers.request(wanted().skip(50));
        assert_eq!(next.len(), 1);
        assert_eq!(&*next[0].tracks[0], Path::new("/50"));
    }

    #[test]
    fn scale_changes_reload_covers() {
        let dir = tempfile::tempdir().unwrap();
        let tracks = [song(dir.path(), "a.wav", &[&plain(10)])];
        let mut covers = Covers::default();
        show(&mut covers, &tracks);
        covers.set_scale(2.0);
        assert!(
            covers.get(&tracks[0]).is_some(),
            "the old one stays for now"
        );
        show(&mut covers, &tracks);
        let Some(Handle::Rgba { width, .. }) = covers.get(&tracks[0]) else {
            panic!("no cover");
        };
        assert_eq!(*width, 76);
        covers.set_scale(2.0);
        assert_eq!(show(&mut covers, &tracks), 0);
    }

    #[test]
    fn decodes_and_crops_the_usual_formats() {
        // White, with a black square in the middle.
        let picture = |width: u32, height: u32| {
            RgbaImage::from_fn(width, height, |x, y| {
                let side = width.min(height);
                let inside = |n: u32, length: u32| n.abs_diff(length / 2) <= side / 2;
                let shade = u8::from(!(inside(x, width) && inside(y, height))) * 255;
                Rgba([shade, shade, shade, 255])
            })
        };
        for format in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP] {
            for (width, height) in [(900, 300), (100, 250), (400, 400)] {
                let small = decode(&encode(picture(width, height), format), 40).unwrap();
                assert_eq!(small.dimensions(), (40, 40), "{format:?}");
                assert!(small.pixels().all(|p| p[0] < 40 && p[3] == 255));
            }
        }
        // Not scaled up.
        let small = decode(&encode(picture(10, 20), ImageFormat::Png), 40).unwrap();
        assert_eq!(small.dimensions(), (10, 10));
    }

    #[test]
    fn transparent_pixels_do_not_bleed() {
        let picture = RgbaImage::from_fn(200, 200, |x, _| {
            Rgba(if x < 99 { [0, 0, 0, 0] } else { [255; 4] })
        });
        let small = shrink(picture.into(), 40).into_rgba8();
        assert!(small.pixels().all(|p| p[3] < 8 || p[0] > 240));
        assert!(small.pixels().any(|p| p[3] == 0));
    }

    #[test]
    fn unusable_pictures_are_refused() {
        let good = plain(10);
        for bytes in [&b""[..], b"garbage", &good[..good.len() / 2], &good[..20]] {
            assert!(decode(bytes, 40).is_none());
        }
        // Damaged anywhere, it may decode or not, but does no harm.
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0xff;
            _ = decode(&bad, 40);
        }
        // A small file that claims to be huge.
        let mut huge = good;
        huge[16..24].copy_from_slice(&[0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff]);
        let crc = crc32(&huge[12..29]);
        huge[29..33].copy_from_slice(&crc.to_be_bytes());
        let error = try_decode(&huge, 40).unwrap_err().to_string();
        assert_eq!(error, "65535 × 65535 pixels");
    }

    /// The checksum of a PNG chunk.
    fn crc32(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0, |crc, byte| {
            (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
                (crc >> 1) ^ (0xedb8_8320 * (crc & 1))
            })
        })
    }
}
