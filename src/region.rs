//! The world's own region files (Anvil), only ever read.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const SIDE: i32 = 32;
/// More than this no chunk takes, whatever its length field says.
const LARGEST: usize = 64 << 20;

pub struct Region {
    file: File,
    folder: PathBuf,
    pub x: i32,
    pub z: i32,
    places: Vec<u32>,
    /// When each chunk was saved last, in seconds. 0: there is none.
    pub times: Vec<u32>,
}

/// `r.3.-2.mca` is 3, -2.
pub fn name(file: &str) -> Option<(i32, i32)> {
    let mut p = file.split('.');
    let (r, x, z, end) = (p.next()?, p.next()?, p.next()?, p.next()?);
    (r == "r" && end == "mca" && p.next().is_none()).then_some(())?;
    Some((x.parse().ok()?, z.parse().ok()?))
}

impl Region {
    pub fn open(folder: &Path, x: i32, z: i32) -> Option<Region> {
        let mut file = File::open(folder.join(format!("r.{x}.{z}.mca"))).ok()?;
        let mut head = [0u8; 8192];
        file.read_exact(&mut head).ok()?;
        let words = |b: &[u8]| b.chunks_exact(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect::<Vec<_>>();
        let places = words(&head[..4096]);
        let mut times = words(&head[4096..]);
        for (t, p) in times.iter_mut().zip(&places) {
            // Some tools leave the time out. 0 stands for no chunk, 1 for one that is to be read again.
            *t = if *p == 0 { 0 } else { (*t).max(2) };
        }
        Some(Region { file, folder: folder.to_path_buf(), x, z, places, times })
    }

    /// Unpacks the chunk at this place of the region into `out`.
    pub fn read(&mut self, i: usize, packed: &mut Vec<u8>, out: &mut Vec<u8>) -> Option<()> {
        let place = self.places[i];
        if place == 0 {
            return None;
        }
        self.file.seek(SeekFrom::Start((place >> 8) as u64 * 4096)).ok()?;
        let mut head = [0u8; 5];
        self.file.read_exact(&mut head).ok()?;
        let length = u32::from_be_bytes(head[..4].try_into().unwrap()) as usize;
        let kind = head[4];
        if length == 0 || length > LARGEST {
            return None;
        }
        packed.clear();
        if kind & 128 != 0 {
            // Too large for its place in the region: a file of its own.
            let (cx, cz) = (self.x * SIDE + i as i32 % SIDE, self.z * SIDE + i as i32 / SIDE);
            File::open(self.folder.join(format!("c.{cx}.{cz}.mcc"))).ok()?.take(LARGEST as u64).read_to_end(packed).ok()?;
        } else {
            packed.resize(length - 1, 0);
            self.file.read_exact(packed).ok()?;
        }
        out.clear();
        unpack(kind & 127, packed, out)
    }
}

fn unpack(kind: u8, from: &[u8], out: &mut Vec<u8>) -> Option<()> {
    match kind {
        1 => flate2::read::GzDecoder::new(from).take(LARGEST as u64).read_to_end(out).ok().map(drop),
        2 => flate2::read::ZlibDecoder::new(from).take(LARGEST as u64).read_to_end(out).ok().map(drop),
        3 => {
            out.extend_from_slice(from);
            Some(())
        }
        4 => lz4(from, out),
        _ => None,
    }
}

/// The blocks of LZ4 the game writes when a server asks for it: a head of 21 bytes each, the lengths with the lowest byte first.
fn lz4(mut from: &[u8], out: &mut Vec<u8>) -> Option<()> {
    while !from.is_empty() {
        let head = from.get(..21)?;
        if &head[..8] != b"LZ4Block" {
            return None;
        }
        let number = |a: usize| u32::from_le_bytes(head[a..a + 4].try_into().unwrap()) as usize;
        let (way, packed, full) = (head[8] & 0xF0, number(9), number(13));
        if full > LARGEST || out.len() + full > LARGEST {
            return None;
        }
        let body = from.get(21..21 + packed)?;
        match way {
            0x10 => out.extend_from_slice(body),
            0x20 => out.extend_from_slice(&lz4_flex::block::decompress(body, full).ok()?),
            _ => return None,
        }
        from = &from[21 + packed..];
        if full == 0 {
            break;
        }
    }
    Some(())
}
