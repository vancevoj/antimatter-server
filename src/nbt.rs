//! Reads the parts of a saved chunk that a view from above needs, without copying them. Any damage in the data ends in `None`.

pub struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8]) -> Self {
        Reader { b, at: 0 }
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let s = self.b.get(self.at..end)?;
        self.at = end;
        Some(s)
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.take(2)?.try_into().ok()?))
    }

    pub fn i32(&mut self) -> Option<i32> {
        Some(i32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    pub fn i64(&mut self) -> Option<i64> {
        Some(i64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }

    pub fn str(&mut self) -> Option<&'a str> {
        let n = self.u16()? as usize;
        std::str::from_utf8(self.take(n)?).ok()
    }

    /// The opening of a file: a compound with a name.
    pub fn root(&mut self) -> Option<()> {
        if self.u8()? != 10 {
            return None;
        }
        self.str().map(|_| ())
    }

    /// The next entry of a compound, or type 0 at its end.
    pub fn entry(&mut self) -> Option<(u8, &'a str)> {
        let t = self.u8()?;
        if t == 0 {
            return Some((0, ""));
        }
        Some((t, self.str()?))
    }

    fn count(&mut self) -> Option<usize> {
        usize::try_from(self.i32()?).ok()
    }

    /// The type and length of a list.
    pub fn list(&mut self) -> Option<(u8, usize)> {
        Some((self.u8()?, self.count()?))
    }

    pub fn longs(&mut self) -> Option<Longs<'a>> {
        let n = self.count()?;
        Some(Longs(self.take(n.checked_mul(8)?)?))
    }

    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.count()?;
        self.take(n)
    }

    pub fn skip(&mut self, t: u8) -> Option<()> {
        self.skip_at(t, 0)
    }

    fn skip_at(&mut self, t: u8, depth: u32) -> Option<()> {
        if depth > 512 {
            return None;
        }
        match t {
            1 => self.take(1).map(drop),
            2 => self.take(2).map(drop),
            3 | 5 => self.take(4).map(drop),
            4 | 6 => self.take(8).map(drop),
            7 => self.bytes().map(drop),
            8 => {
                let n = self.u16()? as usize;
                self.take(n).map(drop)
            }
            9 => {
                let (t, n) = self.list()?;
                if t == 0 && n > 0 {
                    return None;
                }
                for _ in 0..n {
                    self.skip_at(t, depth + 1)?;
                }
                Some(())
            }
            10 => loop {
                let (t, _) = self.entry()?;
                if t == 0 {
                    return Some(());
                }
                self.skip_at(t, depth + 1)?;
            },
            11 => {
                let n = self.count()?;
                self.take(n.checked_mul(4)?).map(drop)
            }
            12 => self.longs().map(drop),
            _ => None,
        }
    }
}

/// A packed array of whole numbers as it lies in the file.
#[derive(Clone, Copy)]
pub struct Longs<'a>(&'a [u8]);

impl Longs<'_> {
    pub fn len(&self) -> usize {
        self.0.len() / 8
    }

    /// Entry `i` of an array with `bits` bits for each; no entry goes over the end of a long.
    #[inline]
    pub fn packed(&self, i: usize, bits: usize) -> usize {
        let per = 64 / bits;
        let at = i / per * 8;
        let Some(b) = self.0.get(at..at + 8) else { return 0 };
        let v = u64::from_be_bytes(b.try_into().unwrap());
        (v >> (i % per * bits)) as usize & ((1usize << bits) - 1)
    }
}

/// A block of a section's palette: its name, and whether water stands in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Named<'a> {
    pub name: &'a str,
    pub wet: bool,
}

pub struct Section<'a> {
    pub y: i32,
    pub blocks: Vec<Named<'a>>,
    pub states: Option<Longs<'a>>,
    bits: usize,
    pub biomes: Vec<&'a str>,
    biome_data: Option<Longs<'a>>,
    biome_bits: usize,
    light: Option<&'a [u8]>,
}

impl Section<'_> {
    /// Place in the palette of the block at a place in the section.
    #[inline]
    pub fn block(&self, x: usize, y: usize, z: usize) -> usize {
        match &self.states {
            Some(d) => d.packed((y * 16 + z) * 16 + x, self.bits).min(self.blocks.len() - 1),
            None => 0,
        }
    }

    pub fn biome(&self, x: usize, y: usize, z: usize) -> usize {
        match &self.biome_data {
            Some(d) => d.packed((y / 4 * 4 + z / 4) * 4 + x / 4, self.biome_bits).min(self.biomes.len() - 1),
            None => 0,
        }
    }

    pub fn light(&self, x: usize, y: usize, z: usize) -> u8 {
        let i = (y * 16 + z) * 16 + x;
        match self.light {
            Some(l) if l.len() == 2048 => l[i / 2] >> (i % 2 * 4) & 15,
            _ => 0,
        }
    }
}

pub struct Chunk<'a> {
    pub x: i32,
    pub z: i32,
    /// From the lowest to the highest.
    pub sections: Vec<Section<'a>>,
    /// Ticks that players have spent near it.
    pub inhabited: i64,
    /// Kinds of structures that reach into it.
    pub structures: Vec<&'a str>,
}

/// So many bits an entry of a palette of this size takes, at least `least`.
fn bits(size: usize, least: usize) -> usize {
    let need = usize::BITS as usize - (size.max(1) - 1).leading_zeros() as usize;
    need.max(least)
}

/// `None` for a chunk that is not finished, or that cannot be read.
pub fn chunk(raw: &[u8]) -> Option<Chunk<'_>> {
    let mut r = Reader::new(raw);
    r.root()?;
    let (mut x, mut z, mut full, mut sections) = (None, None, false, Vec::new());
    let (mut inhabited, mut structures) = (0, Vec::new());
    loop {
        let (t, name) = r.entry()?;
        match (t, name) {
            (0, _) => break,
            (3, "xPos") => x = Some(r.i32()?),
            (3, "zPos") => z = Some(r.i32()?),
            (8, "status" | "Status") => full = r.str()?.trim_start_matches("minecraft:") == "full",
            (4, "InhabitedTime") => inhabited = r.i64()?,
            (10, "structures") => loop {
                match r.entry()? {
                    (0, _) => break,
                    (10, "References") => loop {
                        match r.entry()? {
                            (0, _) => break,
                            (12, name) => {
                                if r.longs()?.len() > 0 {
                                    structures.push(name);
                                }
                            }
                            (t, _) => r.skip(t)?,
                        }
                    },
                    (t, _) => r.skip(t)?,
                }
            },
            (9, "sections") => {
                let (t, n) = r.list()?;
                if t != 10 && n > 0 {
                    return None;
                }
                for _ in 0..n {
                    if let Some(s) = section(&mut r)? {
                        sections.push(s);
                    }
                }
            }
            _ => r.skip(t)?,
        }
    }
    if !full {
        return None;
    }
    sections.sort_by_key(|s| s.y);
    Some(Chunk { x: x?, z: z?, sections, inhabited, structures })
}

/// The data is whole, whatever it says.
pub fn readable(raw: &[u8]) -> bool {
    let mut r = Reader::new(raw);
    r.root().is_some() && r.skip(10).is_some()
}

/// `Some(None)`: a section that only holds light.
fn section<'a>(r: &mut Reader<'a>) -> Option<Option<Section<'a>>> {
    let mut s = Section { y: 0, blocks: Vec::new(), states: None, bits: 4, biomes: Vec::new(), biome_data: None, biome_bits: 1, light: None };
    loop {
        let (t, name) = r.entry()?;
        match (t, name) {
            (0, _) => break,
            (1, "Y") => s.y = r.u8()? as i8 as i32,
            (3, "Y") => s.y = r.i32()?,
            (7, "BlockLight") => s.light = Some(r.bytes()?),
            (10, "block_states") => loop {
                let (t, name) = r.entry()?;
                match (t, name) {
                    (0, _) => break,
                    (9, "palette") => {
                        let (t, n) = r.list()?;
                        if n > 4096 {
                            return None;
                        }
                        for _ in 0..n {
                            s.blocks.push(match t {
                                8 => Named { name: r.str()?, wet: false },
                                10 => state(r)?,
                                _ => return None,
                            });
                        }
                    }
                    (12, "data") => s.states = Some(r.longs()?),
                    _ => r.skip(t)?,
                }
            },
            (10, "biomes") => loop {
                let (t, name) = r.entry()?;
                match (t, name) {
                    (0, _) => break,
                    (9, "palette") => {
                        let (t, n) = r.list()?;
                        if t != 8 || n > 64 {
                            return None;
                        }
                        for _ in 0..n {
                            s.biomes.push(r.str()?);
                        }
                    }
                    (12, "data") => s.biome_data = Some(r.longs()?),
                    _ => r.skip(t)?,
                }
            },
            _ => r.skip(t)?,
        }
    }
    if s.blocks.is_empty() {
        return Some(None);
    }
    if s.biomes.is_empty() {
        s.biomes.push("minecraft:plains");
    }
    s.bits = bits(s.blocks.len(), 4);
    s.biome_bits = bits(s.biomes.len(), 1);
    // An array of another length than the palette asks for cannot be read.
    if s.states.is_some_and(|d| d.len() < 4096usize.div_ceil(64 / s.bits)) {
        return None;
    }
    Some(Some(s))
}

/// A block with properties. In a list where some blocks have none, those are a name under an empty key.
fn state<'a>(r: &mut Reader<'a>) -> Option<Named<'a>> {
    let mut b = Named { name: "minecraft:air", wet: false };
    loop {
        let (t, name) = r.entry()?;
        match (t, name) {
            (0, _) => return Some(b),
            (8, "id" | "" | "Name") => b.name = r.str()?,
            (10, "properties" | "Properties") => loop {
                let (t, name) = r.entry()?;
                match (t, name) {
                    (0, _) => break,
                    (8, "waterlogged") => b.wet = r.str()? == "true",
                    _ => r.skip(t)?,
                }
            },
            _ => r.skip(t)?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(out: &mut Vec<u8>, t: u8, name: &str) {
        out.push(t);
        text(out, name);
    }

    fn text(out: &mut Vec<u8>, s: &str) {
        out.extend((s.len() as u16).to_be_bytes());
        out.extend(s.as_bytes());
    }

    /// A chunk of one section: stone, but water stands in every sixteenth block, in the form of the newest version.
    fn sample(status: &str) -> Vec<u8> {
        let mut o = Vec::new();
        named(&mut o, 10, "");
        named(&mut o, 3, "xPos");
        o.extend((-3i32).to_be_bytes());
        named(&mut o, 3, "zPos");
        o.extend(7i32.to_be_bytes());
        named(&mut o, 8, "status");
        text(&mut o, status);
        named(&mut o, 9, "sections");
        o.push(10);
        o.extend(1i32.to_be_bytes());
        named(&mut o, 1, "Y");
        o.push(-2i8 as u8);
        named(&mut o, 10, "block_states");
        named(&mut o, 9, "palette");
        o.push(10);
        o.extend(2i32.to_be_bytes());
        named(&mut o, 8, "");
        text(&mut o, "minecraft:stone");
        o.push(0);
        named(&mut o, 8, "id");
        text(&mut o, "minecraft:oak_sign");
        named(&mut o, 10, "properties");
        named(&mut o, 8, "rotation");
        text(&mut o, "3");
        named(&mut o, 8, "waterlogged");
        text(&mut o, "true");
        o.push(0);
        o.push(0);
        named(&mut o, 12, "data");
        o.extend(256i32.to_be_bytes());
        (0..256).for_each(|_| o.extend(1u64.to_be_bytes()));
        o.push(0);
        named(&mut o, 10, "biomes");
        named(&mut o, 9, "palette");
        o.push(8);
        o.extend(1i32.to_be_bytes());
        text(&mut o, "minecraft:forest");
        o.push(0);
        o.push(0);
        o.push(0);
        o
    }

    #[test]
    fn a_chunk_of_the_newest_version() {
        let raw = sample("minecraft:full");
        let c = chunk(&raw).unwrap();
        assert_eq!((c.x, c.z, c.sections.len(), c.sections[0].y), (-3, 7, 1, -2));
        let s = &c.sections[0];
        assert_eq!(s.blocks, [Named { name: "minecraft:stone", wet: false }, Named { name: "minecraft:oak_sign", wet: true }]);
        assert_eq!((s.block(0, 5, 3), s.block(1, 5, 3), s.biomes[s.biome(9, 9, 9)]), (1, 0, "minecraft:forest"));
        assert!(chunk(&sample("minecraft:terrain")).is_none() && readable(&sample("minecraft:terrain")));
        for i in 0..raw.len() {
            assert!(chunk(&raw[..i]).is_none() && !readable(&raw[..i]));
        }
    }
}
