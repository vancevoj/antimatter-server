//! Names of blocks and biomes as numbers, and what kind of block each is. Numbers stay the same while the plugin runs and in its files.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, RwLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Class {
    Air = 1,
    /// Grass, flowers, torches: not to be seen from far away.
    Small = 2,
    Water = 3,
    Leaves = 4,
    /// Logs: below leaves they are not the ground.
    Trunk = 5,
    Solid = 6,
}

impl Class {
    /// `wet`: water stands in it. A block nobody has heard of is something solid.
    fn of(name: &str, wet: bool) -> Class {
        static SMALL: LazyLock<HashSet<&str>> = LazyLock::new(|| include_str!("small.txt").lines().collect());
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        let ends = |some: &[&str]| some.iter().any(|e| short.ends_with(e));
        match short {
            "air" | "cave_air" | "void_air" => Class::Air,
            "water" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" | "bubble_column" => Class::Water,
            _ if SMALL.contains(short) => if wet { Class::Water } else { Class::Small },
            _ if ends(&["leaves"]) => Class::Leaves,
            _ if ends(&["_log", "_wood", "_stem", "_hyphae"]) && short != "mushroom_stem" => Class::Trunk,
            _ => Class::Solid,
        }
    }
}

/// Blocks that lie on top of land without anybody's doing. examples/nature.rs lists them for a generated world.
fn natural(name: &str) -> bool {
    static NATURAL: LazyLock<HashSet<&str>> = LazyLock::new(|| include_str!("natural.txt").lines().collect());
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    NATURAL.contains(short) || short.ends_with("_leaves") || short.ends_with("_ore") || short.ends_with("_coral_block") || short.starts_with("infested_") || short.ends_with("_log") && !short.starts_with("stripped_")
}

#[derive(Default)]
struct Table {
    ids: HashMap<Arc<str>, u16>,
    names: Vec<Arc<str>>,
    /// Two for each name: dry and with water in it.
    classes: Vec<[Class; 2]>,
    natural: Vec<bool>,
}

/// One table for blocks and biomes.
#[derive(Default)]
pub struct Names {
    table: RwLock<Table>,
    /// Where the names are kept, and how many of them are there already.
    kept: Mutex<(Option<PathBuf>, usize)>,
}

impl Names {
    /// Reads the names of an earlier run. False: there are none, and what was made with them cannot be read any more.
    pub fn keep(&self, file: PathBuf) -> bool {
        let old = std::fs::read_to_string(&file);
        if let Ok(t) = &old {
            t.lines().for_each(|l| {
                self.id(l);
            });
        } else {
            self.id("minecraft:air");
        }
        *self.kept.lock().unwrap() = (Some(file), if old.is_ok() { self.len() } else { 0 });
        old.is_ok()
    }

    /// Files name blocks by number, so this comes before every file that is written.
    pub fn flush(&self) -> std::io::Result<()> {
        let mut k = self.kept.lock().unwrap();
        let all = self.since(0);
        if let (Some(file), true) = (&k.0, all.len() != k.1) {
            crate::engine::put(file, all.iter().map(|n| format!("{n}\n")).collect::<String>().as_bytes())?;
            k.1 = all.len();
        }
        Ok(())
    }

    pub fn id(&self, name: &str) -> u16 {
        if let Some(&i) = self.table.read().unwrap().ids.get(name) {
            return i;
        }
        let mut t = self.table.write().unwrap();
        if let Some(&i) = t.ids.get(name) {
            return i;
        }
        // The last number stands for everything that finds no place any more.
        if t.names.len() == u16::MAX as usize {
            return u16::MAX - 1;
        }
        let (i, name) = (t.names.len() as u16, Arc::<str>::from(name));
        t.names.push(name.clone());
        t.natural.push(natural(&name));
        t.classes.push([false, true].map(|wet| Class::of(&name, wet)));
        t.ids.insert(name, i);
        i
    }

    pub fn name(&self, id: u16) -> Arc<str> {
        self.table.read().unwrap().names.get(id as usize).cloned().unwrap_or_else(|| Arc::from("minecraft:air"))
    }

    pub fn len(&self) -> usize {
        self.table.read().unwrap().names.len()
    }

    /// All names from a number on, in order.
    pub fn since(&self, from: usize) -> Vec<Arc<str>> {
        self.table.read().unwrap().names.get(from..).map(<[_]>::to_vec).unwrap_or_default()
    }

    pub fn natural(&self, id: u16) -> bool {
        self.table.read().unwrap().natural.get(id as usize).copied().unwrap_or(false)
    }

    pub fn class(&self, id: u16, wet: bool) -> Class {
        self.table.read().unwrap().classes.get(id as usize).map_or(Class::Solid, |c| c[wet as usize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_of_blocks() {
        for (n, dry, wet) in [
            ("stone", Class::Solid, Class::Solid),
            ("oak_leaves", Class::Leaves, Class::Leaves),
            ("oak_log", Class::Trunk, Class::Trunk),
            ("mushroom_stem", Class::Solid, Class::Solid),
            ("melon_stem", Class::Small, Class::Water),
            ("short_grass", Class::Small, Class::Water),
            ("snow", Class::Solid, Class::Solid),
            ("lava", Class::Solid, Class::Solid),
            ("kelp", Class::Water, Class::Water),
            ("oak_sign", Class::Small, Class::Water),
            ("oak_stairs", Class::Solid, Class::Solid),
            ("cave_air", Class::Air, Class::Air),
        ] {
            let n = format!("minecraft:{n}");
            assert_eq!((Class::of(&n, false), Class::of(&n, true)), (dry, wet), "{n}");
        }
        assert_eq!(Class::of("somebody:machine", false), Class::Solid);
    }

    #[test]
    fn numbers_stay() {
        let n = Names::default();
        let a = n.id("minecraft:stone");
        assert_eq!(a, n.id("minecraft:stone"));
        assert_ne!(a, n.id("minecraft:dirt"));
        assert_eq!(n.class(a, true), Class::Solid);
    }
}
