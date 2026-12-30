//! The land of one region file, 512 by 512 blocks, in levels 0 to 4, as one file of the plugin's own. Only what is asked for is read.

use crate::names::Names;
use crate::pack;
use crate::piece::{Column, Piece, N};
use crate::region::Region;
use crate::{nbt, people, view};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The one piece of this level is as wide as a region.
pub const LEVELS: usize = 5;
const PIECES: usize = 256 + 64 + 16 + 4 + 1;
const MAGIC: u32 = 0x414D_5331;
const HEAD: usize = 4 + 1024 * 4 + PIECES * 12;

/// Place of a piece in the file. `x` and `z` count from the region's corner.
fn place(level: usize, x: usize, z: usize) -> usize {
    let mut from = 0;
    for l in 0..level {
        from += (16 >> l) * (16 >> l);
    }
    from + z * (16 >> level) + x
}

pub fn path(folder: &Path, x: i32, z: i32) -> PathBuf {
    folder.join(format!("{x}.{z}.land"))
}

/// The region a file is about.
pub fn name(file: &str) -> Option<(i32, i32)> {
    let (x, z) = file.strip_suffix(".land")?.split_once('.')?;
    Some((x.parse().ok()?, z.parse().ok()?))
}

/// What the file knows about itself.
pub struct Head {
    /// When each chunk that is in here was saved. 0: it is not in here.
    pub times: Vec<u32>,
    /// Start, length and stamp of every piece.
    index: Vec<[u32; 3]>,
}

impl Head {
    pub fn read(file: &mut File) -> Option<Head> {
        let mut b = vec![0u8; HEAD];
        file.read_exact(&mut b).ok()?;
        let words: Vec<u32> = b.chunks_exact(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect();
        if words[0] != MAGIC {
            return None;
        }
        Some(Head { times: words[1..1025].to_vec(), index: words[1025..].chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect() })
    }

    pub fn stamp(&self, level: usize, x: usize, z: usize) -> u32 {
        self.index[place(level, x, z)][2]
    }

    fn bytes(&self, file: &mut File, i: usize) -> Option<Vec<u8>> {
        let [at, n, _] = self.index[i];
        if n == 0 {
            return Some(Vec::new());
        }
        file.seek(SeekFrom::Start(at as u64)).ok()?;
        let mut b = vec![0u8; (n as usize).min(1 << 20)];
        file.read_exact(&mut b).ok()?;
        Some(b)
    }

    /// The packed piece.
    pub fn piece(&self, file: &mut File, level: usize, x: usize, z: usize) -> Option<Vec<u8>> {
        self.bytes(file, place(level, x, z))
    }
}

/// What a round over one region has changed.
#[derive(Default, Debug)]
pub struct Change {
    /// Level and place in the region of every piece that is another one now.
    pub pieces: Vec<(usize, usize, usize)>,
    /// The packed piece of level 4, if it is among them.
    pub whole: Option<Vec<u8>>,
    /// Chunks that were read.
    pub chunks: usize,
    /// Some were saved a moment ago: look again after so many seconds.
    pub again: Option<u32>,
}

/// A chunk saved in this many last seconds is read, but does not count as read. The file tells time in whole seconds, so it may have been saved
/// once more since.
const FRESH: u32 = 4;
/// The time of such a chunk. No real chunk has it.
const AGAIN: u32 = 1;

fn seconds() -> u32 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)
}

/// Brings the file of a region up to date: reads the chunks that were saved since, and nothing else. Without `buildings`, chunks where players have
/// been are left out (people.rs). `rest` is called after every chunk and
/// may make the thread wait; when it says false, what is done so far is kept and the rest comes the next time.
pub fn refresh(regions: &Path, tiles: &Path, x: i32, z: i32, names: &Names, buildings: bool, mut rest: impl FnMut() -> bool) -> Option<Change> {
    let mut region = Region::open(regions, x, z)?;
    let file = path(tiles, x, z);
    let (mut old, mut head) = match File::open(&file).ok().and_then(|mut f| Head::read(&mut f).map(|h| (f, h))) {
        Some((f, h)) => (Some(f), h),
        None => (None, Head { times: vec![0; 1024], index: vec![[0; 3]; PIECES] }),
    };
    let mut change = Change::default();
    let mut blobs: Vec<Option<Vec<u8>>> = vec![None; PIECES];
    let mut touched = [[false; 256]; LEVELS];
    let (mut packed, mut raw) = (Vec::new(), Vec::new());
    'all: for pz in 0..16usize {
        for px in 0..16usize {
            let four = [0, 1, 2, 3].map(|q| (pz * 2 + q / 2) * 32 + px * 2 + q % 2);
            if four.iter().all(|&i| region.times[i] == head.times[i]) {
                continue;
            }
            let at = place(0, px, pz);
            let mut piece = old.as_mut().and_then(|f| head.bytes(f, at)).and_then(|b| pack::unpack(&b)).unwrap_or_default();
            for (q, &i) in four.iter().enumerate() {
                if region.times[i] == head.times[i] {
                    continue;
                }
                let (time, now) = (region.times[i], seconds());
                let ago = if time <= now + 60 { now.saturating_sub(time) } else { u32::MAX };
                if !buildings && time != 0 && ago < people::QUIET {
                    change.again = Some(change.again.unwrap_or(u32::MAX).min(people::QUIET - ago));
                    continue;
                }
                let columns = if region.times[i] == 0 {
                    Some(Box::new([Column::default(); 256])) // the chunk was taken out of the world
                } else {
                    // While the server writes it, a chunk can be half old and half new. Then it cannot be unpacked, and its time stays the old one.
                    region.read(i, &mut packed, &mut raw).and_then(|_| read(&raw, names, buildings))
                };
                if let Some(c) = columns {
                    let (x0, z0) = (q % 2 * 16, q / 2 * 16);
                    for row in 0..16 {
                        piece.0[(z0 + row) * N + x0..][..16].copy_from_slice(&c[row * 16..][..16]);
                    }
                    head.times[i] = if ago <= FRESH { AGAIN } else { time };
                    if ago <= FRESH {
                        change.again = Some(change.again.unwrap_or(u32::MAX).min(FRESH));
                    }
                    change.chunks += 1;
                }
                if !rest() {
                    set(&mut head, &mut blobs, &mut change, (0, px, pz), &piece, &mut touched);
                    break 'all;
                }
            }
            set(&mut head, &mut blobs, &mut change, (0, px, pz), &piece, &mut touched);
        }
    }
    if change.chunks == 0 {
        return Some(change);
    }
    for level in 1..LEVELS {
        for i in 0..256 {
            if !touched[level][i] {
                continue;
            }
            let (px, pz) = (i % 16, i / 16);
            let mut piece = Piece::default();
            for q in 0..4 {
                let fine = place(level - 1, px * 2 + q % 2, pz * 2 + q / 2);
                let bytes = match &blobs[fine] {
                    Some(b) => Some(b.clone()),
                    None => old.as_mut().and_then(|f| head.bytes(f, fine)),
                };
                if let Some(p) = bytes.filter(|b| !b.is_empty()).and_then(|b| pack::unpack(&b)) {
                    piece.lift(q, &p);
                }
            }
            set(&mut head, &mut blobs, &mut change, (level, px, pz), &piece, &mut touched);
        }
    }
    change.whole = blobs[PIECES - 1].clone();
    names.flush().ok()?;
    save(&file, &mut old, &mut head, blobs).ok()?;
    Some(change)
}

fn read(raw: &[u8], names: &Names, buildings: bool) -> Option<Box<[Column; 256]>> {
    match nbt::chunk(raw) {
        Some(c) => {
            let top = view::columns(&c, names);
            Some(if !buildings && people::been(&c, &top, names) { Box::new([Column::default(); 256]) } else { top })
        }
        // An unfinished chunk says nothing. Its time counts all the same: when it is finished it has another one.
        None if nbt::readable(raw) => Some(Box::new([Column::default(); 256])),
        None => None,
    }
}

fn set(head: &mut Head, blobs: &mut [Option<Vec<u8>>], change: &mut Change, (level, x, z): (usize, usize, usize), piece: &Piece, touched: &mut [[bool; 256]; LEVELS]) {
    let i = place(level, x, z);
    let bytes = pack::pack(piece);
    let stamp = pack::stamp(&bytes);
    if stamp == head.index[i][2] {
        return;
    }
    head.index[i][2] = stamp;
    blobs[i] = Some(bytes);
    change.pieces.push((level, x, z));
    if level + 1 < LEVELS {
        touched[level + 1][z / 2 * 16 + x / 2] = true;
    }
}

/// Written beside the old file and put in its place when it is complete.
fn save(file: &Path, old: &mut Option<File>, head: &mut Head, mut blobs: Vec<Option<Vec<u8>>>) -> std::io::Result<()> {
    let mut body = Vec::with_capacity(1 << 19);
    for i in 0..PIECES {
        let bytes = match blobs[i].take() {
            Some(b) => b,
            None => old.as_mut().and_then(|f| head.bytes(f, i)).unwrap_or_default(),
        };
        head.index[i][0] = (HEAD + body.len()) as u32;
        head.index[i][1] = bytes.len() as u32;
        body.extend_from_slice(&bytes);
    }
    let mut b = Vec::with_capacity(HEAD);
    b.extend(MAGIC.to_be_bytes());
    head.times.iter().for_each(|t| b.extend(t.to_be_bytes()));
    head.index.iter().flatten().for_each(|t| b.extend(t.to_be_bytes()));
    let new = file.with_extension("new");
    fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
    let mut f = File::create(&new)?;
    f.write_all(&b)?;
    f.write_all(&body)?;
    drop(f);
    *old = None; // Windows does not replace a file that is open
    fs::rename(new, file)
}
