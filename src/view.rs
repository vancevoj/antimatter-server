//! Looks at a chunk from above, by the same rules as the client does for chunks it has itself (LandReader): what is thin and hangs in the
//! air is not the ground, a trunk below its leaves is not either, and water is looked through for a while.

use crate::names::{Class, Names};
use crate::nbt::{Chunk, Section};
use crate::piece::{Column, GROUND, TREE, WATER};

const DEEPEST: i32 = 24;
const THIN: i32 = 4;
const HIGH: i32 = 9;

struct Looked<'a> {
    section: &'a Section<'a>,
    ids: Vec<u16>,
    classes: Vec<Class>,
    biomes: Vec<u16>,
    /// Nothing but air.
    empty: bool,
}

struct View<'a> {
    sections: Vec<Looked<'a>>,
    /// Number of the lowest section.
    low: i32,
}

impl View<'_> {
    #[inline]
    fn at(&self, x: usize, y: i32, z: usize) -> (Class, u16) {
        match self.sections.get(((y >> 4) - self.low) as usize) {
            Some(s) if !s.empty => {
                let i = s.section.block(x, (y & 15) as usize, z);
                (s.classes[i], s.ids[i])
            }
            _ => (Class::Air, 0),
        }
    }

    fn air(&self, x: usize, y: i32, z: usize) -> bool {
        self.at(x, y, z).0 == Class::Air
    }

    fn biome(&self, x: usize, y: i32, z: usize) -> u16 {
        let i = ((y >> 4) - self.low).clamp(0, self.sections.len() as i32 - 1) as usize;
        let s = &self.sections[i];
        s.biomes[s.section.biome(x, (y & 15) as usize, z)]
    }

    fn light(&self, x: usize, y: i32, z: usize) -> u8 {
        self.sections.get(((y >> 4) - self.low) as usize).map_or(0, |s| s.section.light(x, (y & 15) as usize, z))
    }

    /// A thin thing in the air: at most [`THIN`] blocks, and nothing for [`HIGH`] blocks below.
    fn hangs(&self, x: usize, z: usize, y: i32, low: i32) -> bool {
        let (mut from, thin) = (y - 1, y - THIN);
        while from >= thin && from > low && !self.air(x, from, z) {
            from -= 1;
        }
        from >= thin && from - HIGH >= low && (from - HIGH + 1..=from).all(|k| self.air(x, k, z))
    }

    fn column(&self, x: usize, z: usize, low: i32, high: i32) -> Column {
        let mut c = Column::default();
        let (mut water, mut crown, mut leaves) = (None, None, 0u16);
        let (mut light, mut leaf_end, mut started) = (None, 0, false);
        let mut y = high;
        while y > low {
            y -= 1;
            // Whole sections of nothing at once.
            if self.sections.get(((y >> 4) - self.low) as usize).is_none_or(|s| s.empty) {
                y &= !15;
                continue;
            }
            let (class, id) = self.at(x, y, z);
            if class == Class::Air {
                continue;
            }
            if !started {
                started = true;
                c.biome = self.biome(x, y, z);
                leaf_end = y;
            }
            if light.is_none() && class != Class::Small {
                light = Some(self.light(x, y + 1, z));
            }
            match class {
                Class::Air | Class::Small => {}
                Class::Water => {
                    let w = *water.get_or_insert(y + 1);
                    if w - y >= DEEPEST {
                        return wet(c, crown, leaves, w, y, 0, light);
                    }
                }
                Class::Leaves => {
                    leaf_end = y;
                    if crown.is_none() && water.is_none() {
                        crown = Some(y + 1);
                        leaves = id;
                    }
                }
                Class::Trunk | Class::Solid => {
                    if self.hangs(x, z, y, low) {
                        crown = None;
                        light = None;
                        continue;
                    }
                    if crown.is_some() && class == Class::Trunk {
                        continue;
                    }
                    if let Some(w) = water {
                        return wet(c, crown, leaves, w, y + 1, id, light);
                    }
                    c.light = light.unwrap_or(0);
                    c.ground = (y + 1) as i16;
                    if let Some(top) = crown.filter(|_| leaf_end - y <= HIGH) {
                        return Column { kind: TREE, top: top as i16, block: leaves, ..c };
                    }
                    return Column { kind: GROUND, top: c.ground, block: id, ..c };
                }
            }
        }
        if let Some(top) = crown {
            return Column { kind: TREE, light: light.unwrap_or(0), top: top as i16, ground: (top - 4) as i16, block: leaves, ..c };
        }
        Column::NOTHING
    }
}

fn wet(c: Column, crown: Option<i32>, leaves: u16, water: i32, floor: i32, bed: u16, light: Option<u8>) -> Column {
    let light = light.unwrap_or(0);
    match crown {
        Some(top) => Column { kind: TREE, light, top: top as i16, ground: water as i16, block: leaves, ..c },
        None => Column { kind: WATER, light, top: water as i16, ground: floor as i16, block: bed, ..c },
    }
}

/// The 16 by 16 columns of a chunk, x running fastest.
pub fn columns(chunk: &Chunk, names: &Names) -> Box<[Column; 256]> {
    let mut out = Box::new([Column::NOTHING; 256]);
    let Some(first) = chunk.sections.first() else { return out };
    let low = first.y;
    let mut sections = Vec::with_capacity(chunk.sections.len());
    for s in &chunk.sections {
        // A gap between two sections: nothing in it.
        while sections.len() < (s.y - low) as usize {
            sections.push(Looked { section: s, ids: vec![0], classes: vec![Class::Air], biomes: vec![0], empty: true });
        }
        let ids: Vec<u16> = s.blocks.iter().map(|b| names.id(b.name)).collect();
        let classes: Vec<_> = ids.iter().zip(&s.blocks).map(|(&i, b)| names.class(i, b.wet)).collect();
        let empty = classes.iter().all(|c| *c == Class::Air);
        sections.push(Looked { section: s, ids, classes, biomes: s.biomes.iter().map(|b| names.id(b)).collect(), empty });
    }
    let high = (low + sections.len() as i32) * 16;
    let v = View { sections, low };
    for z in 0..16 {
        for x in 0..16 {
            out[z * 16 + x] = v.column(x, z, low * 16, high);
        }
    }
    out
}
