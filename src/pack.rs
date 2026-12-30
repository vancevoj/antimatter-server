//! The packed form of a piece: the same bytes lie in the plugin's files and go to the clients. See docs/PROTOCOL.md.

use crate::piece::{Column, Piece, ALL, N, TREE, UNKNOWN, VOID, WATER};
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};

const LIGHT: u8 = 1;

pub fn varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 128 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}

pub fn signed(out: &mut Vec<u8>, v: i32) {
    varint(out, (v << 1 ^ v >> 31) as u32);
}

/// Reads what [`varint`] and [`signed`] have written.
pub struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub fn u8(&mut self) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }

    pub fn varint(&mut self) -> Option<u32> {
        let mut v = 0u32;
        for shift in (0..35).step_by(7) {
            let b = self.u8()?;
            v |= ((b & 127) as u32).checked_shl(shift)?;
            if b < 128 {
                return Some(v);
            }
        }
        None
    }

    pub fn signed(&mut self) -> Option<i32> {
        let v = self.varint()?;
        Some((v >> 1) as i32 ^ -((v & 1) as i32))
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.0.len() {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
}

pub fn deflate(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() / 2 + 64);
    let mut c = Compress::new(Compression::new(6), false);
    loop {
        let left = &raw[c.total_in() as usize..];
        match c.compress_vec(left, &mut out, FlushCompress::Finish) {
            Ok(Status::StreamEnd) => return out,
            _ => out.reserve(out.capacity().max(256)),
        }
    }
}

pub fn inflate(packed: &[u8], most: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((packed.len() * 4).min(most));
    let mut d = Decompress::new(false);
    loop {
        let before = (d.total_in(), out.len());
        match d.decompress_vec(&packed[d.total_in() as usize..], &mut out, FlushDecompress::Finish) {
            Ok(Status::StreamEnd) => return Some(out),
            Ok(_) if out.len() >= most => return None,
            Ok(_) | Err(_) if out.len() == out.capacity() => out.reserve((out.capacity()).max(1024)),
            Ok(_) if (d.total_in(), out.len()) != before => {}
            _ => return None,
        }
    }
}

/// The numbers of a list by their place in a short list of those that occur.
fn palette(raw: &mut Vec<u8>, all: &[u16]) {
    let mut found: Vec<u16> = Vec::new();
    let places: Vec<u32> = all
        .iter()
        .map(|v| {
            found.iter().position(|f| f == v).unwrap_or_else(|| {
                found.push(*v);
                found.len() - 1
            }) as u32
        })
        .collect();
    varint(raw, found.len() as u32);
    found.iter().for_each(|&f| varint(raw, f as u32));
    if found.len() > 1 {
        places.into_iter().for_each(|p| varint(raw, p));
    }
}

fn unpalette(b: &mut Bytes, n: usize) -> Option<Vec<u16>> {
    let size = b.varint()? as usize;
    if size > ALL {
        return None;
    }
    let found: Vec<u16> = (0..size).map(|_| b.varint().map(|v| v as u16)).collect::<Option<_>>()?;
    if n == 0 {
        return Some(Vec::new());
    }
    if size == 1 {
        return Some(vec![found[0]; n]);
    }
    (0..n).map(|_| found.get(b.varint()? as usize).copied()).collect()
}

/// Empty for a piece nobody knows anything of.
pub fn pack(p: &Piece) -> Vec<u8> {
    if p.empty() {
        return Vec::new();
    }
    let mut raw = Vec::with_capacity(4096);
    let there: Vec<&Column> = p.0.iter().filter(|c| c.kind != UNKNOWN && c.kind != VOID).collect();
    let light = there.iter().any(|c| c.light > 0);
    raw.push(if light { LIGHT } else { 0 });
    raw.extend(p.0.iter().map(|c| c.kind));
    // Heights by their difference to the one before, at the start of a row to the one above it.
    let (mut row, mut last) = (0, 0);
    for (i, c) in p.0.iter().enumerate() {
        if i % N == 0 {
            last = row;
        }
        if c.kind != UNKNOWN && c.kind != VOID {
            signed(&mut raw, c.top as i32 - last);
            last = c.top as i32;
        }
        if i % N == 0 {
            row = last;
        }
    }
    for c in &there {
        if c.kind == WATER || c.kind == TREE {
            signed(&mut raw, c.top as i32 - c.ground as i32);
        }
    }
    palette(&mut raw, &there.iter().map(|c| c.block).collect::<Vec<_>>());
    palette(&mut raw, &there.iter().map(|c| c.biome).collect::<Vec<_>>());
    if light {
        raw.extend(there.iter().map(|c| c.light));
    }
    deflate(&raw)
}

pub fn unpack(packed: &[u8]) -> Option<Piece> {
    let mut p = Piece::default();
    if packed.is_empty() {
        return Some(p);
    }
    let raw = inflate(packed, 1 << 18)?;
    let mut b = Bytes(&raw);
    let flags = b.u8()?;
    let kinds = b.take(ALL)?;
    let (mut row, mut last, mut n) = (0, 0, 0);
    for (i, c) in p.0.iter_mut().enumerate() {
        c.kind = kinds[i];
        if c.kind > VOID {
            return None;
        }
        if i % N == 0 {
            last = row;
        }
        if c.kind != UNKNOWN && c.kind != VOID {
            last += b.signed()?;
            c.top = last as i16;
            c.ground = c.top;
            n += 1;
        }
        if i % N == 0 {
            row = last;
        }
    }
    for c in p.0.iter_mut().filter(|c| c.kind == WATER || c.kind == TREE) {
        c.ground = (c.top as i32 - b.signed()?) as i16;
    }
    let (blocks, biomes) = (unpalette(&mut b, n)?, unpalette(&mut b, n)?);
    let light = if flags & LIGHT != 0 { b.take(n)? } else { &[] };
    for (i, c) in p.0.iter_mut().filter(|c| c.kind != UNKNOWN && c.kind != VOID).enumerate() {
        c.block = blocks[i];
        c.biome = biomes[i];
        c.light = light.get(i).copied().unwrap_or(0);
    }
    Some(p)
}

/// A number that is another one when the bytes are others. 0 only for none.
pub fn stamp(bytes: &[u8]) -> u32 {
    if bytes.is_empty() {
        return 0;
    }
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in bytes {
        h = (h ^ *b as u64).wrapping_mul(0x100_0000_01b3);
    }
    ((h ^ h >> 32) as u32).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Antimatter 0.5.9 and later read this. Whoever changes these bytes needs another version number in HELLO, and still has to speak this one.
    #[test]
    fn the_form_released_clients_read() {
        let mut p = Piece::default();
        p.0[0] = Column { kind: GROUND, top: 70, ground: 70, block: 3, biome: 200, light: 0 };
        p.0[1] = Column { kind: WATER, top: 63, ground: 50, block: 0, biome: 200, light: 9 };
        p.0[2] = Column { kind: VOID, ..Default::default() };
        p.0[32] = Column { kind: TREE, top: -10, ground: -20, block: 5, biome: 1, light: 0 };
        let raw = inflate(&pack(&p), 1 << 18).unwrap();
        assert_eq!((raw[0], raw[1], raw[2], raw[3], raw[33]), (1, 1, 2, 4, 3), "flag for light, then a kind for each column");
        assert_eq!(raw[1..1025].iter().filter(|k| **k != 0).count(), 4);
        // Heights: 70, 7 less, and the first of the next row 80 less than the first of this one. Then the depth of the water and of the tree.
        assert_eq!(raw[1025..1032], [140, 1, 13, 159, 1, 26, 20]);
        // Three blocks and an index for each column, two biomes in the same way, then the light.
        assert_eq!(raw[1032..], [3, 3, 0, 5, 0, 1, 2, 2, 200, 1, 1, 0, 0, 1, 0, 9, 0]);
    }
    use crate::piece::GROUND;

    fn wild(seed: u32) -> Piece {
        let mut p = Piece::default();
        let mut r = seed.wrapping_mul(2654435761) | 1;
        for c in p.0.iter_mut() {
            r ^= r << 13;
            r ^= r >> 17;
            r ^= r << 5;
            let kind = (r % 5) as u8;
            let top = (r >> 5 & 511) as i16 - 64;
            *c = match kind {
                UNKNOWN => Column::default(),
                VOID => Column::NOTHING,
                GROUND => Column { kind, light: (r >> 20 & 15) as u8, top, ground: top, block: (r >> 8 & 1023) as u16, biome: (r >> 12 & 7) as u16 },
                _ => Column { kind, light: 0, top, ground: top - (r >> 24) as i16 + 9, block: (r >> 8 & 60000) as u16, biome: 3 },
            };
        }
        p
    }

    #[test]
    fn pieces_come_back_as_they_were() {
        for seed in 0..50 {
            let p = wild(seed);
            assert!(unpack(&pack(&p)).unwrap() == p);
        }
        assert!(pack(&Piece::default()).is_empty() && unpack(&[]).unwrap().empty());
        let mut flat = Piece::default();
        flat.0.fill(Column { kind: GROUND, light: 0, top: 64, ground: 64, block: 9, biome: 2 });
        assert!(pack(&flat).len() < 40, "{}", pack(&flat).len());
        assert!(unpack(&pack(&flat)).unwrap() == flat);
        let mut void = Piece::default();
        void.0.fill(Column::NOTHING);
        assert!(unpack(&pack(&void)).unwrap() == void);
    }

    #[test]
    fn damage_is_noticed_and_does_no_harm() {
        let good = pack(&wild(7));
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0x55;
            let _ = unpack(&bad);
            let _ = unpack(&good[..i]);
        }
        assert_ne!(stamp(&good), stamp(&good[1..]));
        assert!(inflate(&deflate(&vec![0; 1 << 20]), 4096).is_none());
    }

    #[test]
    fn numbers_of_any_size() {
        let mut out = Vec::new();
        let all = [0, 1, -1, 63, -64, 64, 300, -70000, i32::MAX, i32::MIN];
        all.iter().for_each(|&v| signed(&mut out, v));
        let mut b = Bytes(&out);
        assert!(all.iter().all(|&v| b.signed() == Some(v)) && b.u8().is_none());
        assert_eq!(Bytes(&[255; 9]).varint(), None);
    }
}
