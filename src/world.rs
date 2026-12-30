//! What a saved world says about itself: its seed and how each dimension is made. The seed never leaves this process.

use crate::gen::data::Data;
use crate::nbt::Reader;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub struct World {
    pub folder: PathBuf,
    seed: i64,
    /// Dimensions the game's own generator makes, and the name of its settings.
    noise: Vec<(String, String)>,
}

impl World {
    pub fn open(folder: &Path) -> Option<World> {
        let packed = fs::read(folder.join("data/minecraft/world_gen_settings.dat")).ok()?;
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(&packed[..]).take(16 << 20).read_to_end(&mut raw).ok()?;
        let (seed, noise) = settings(&raw)?;
        Some(World { folder: folder.to_path_buf(), seed, noise })
    }

    /// The region files of a dimension.
    pub fn regions(&self, dimension: &str) -> PathBuf {
        let (space, name) = dimension.split_once(':').unwrap_or(("minecraft", dimension));
        self.folder.join("dimensions").join(space).join(name).join("region")
    }

    /// Another number for another seed. Only to notice that a world was made anew.
    pub fn mark(&self) -> u64 {
        crate::pack::stamp(&self.seed.to_be_bytes()) as u64
    }

    pub fn generator(&self, dimension: &str, data: &Data) -> Option<crate::gen::Generator> {
        let (_, settings) = self.noise.iter().find(|(d, _)| d == dimension)?;
        crate::gen::Generator::new(data, self.seed, settings)
    }

    /// The files of world generation: the game's, then what the world's data packs say differently.
    pub fn data(&self, server: &Path) -> Data {
        let mut d = Data::default();
        if let Ok(all) = fs::read_dir(server.join("cache")) {
            let mut all: Vec<_> = all.flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("vanilla-") && n.ends_with(".data"))).collect();
            all.sort_by_key(|p| p.metadata().and_then(|m| m.modified()).ok());
            // The newest one: an update leaves the older ones there.
            if let Some(p) = all.last() {
                d.add(p);
            }
        }
        if let Ok(all) = fs::read_dir(self.folder.join("datapacks")) {
            let mut all: Vec<_> = all.flatten().map(|e| e.path()).collect();
            all.sort();
            all.iter().for_each(|p| d.add(p));
        }
        d
    }
}

type Settings = (i64, Vec<(String, String)>);

fn settings(raw: &[u8]) -> Option<Settings> {
    let mut r = Reader::new(raw);
    r.root()?;
    let (mut seed, mut noise) = (None, Vec::new());
    // `data` holds everything. Older worlds have it without.
    let mut depth = 1;
    while depth > 0 {
        match r.entry()? {
            (0, _) => depth -= 1,
            (10, "data") => depth += 1,
            (4, "seed") => seed = Some(r.i64()?),
            (10, "dimensions") => loop {
                match r.entry()? {
                    (0, _) => break,
                    (10, name) => {
                        let name = name.to_string();
                        if let Some(s) = dimension(&mut r)? {
                            noise.push((name, s));
                        }
                    }
                    (t, _) => r.skip(t)?,
                }
            },
            (t, _) => r.skip(t)?,
        }
    }
    Some((seed?, noise))
}

/// The name of the settings, if the dimension is made by the game's generator.
fn dimension(r: &mut Reader) -> Option<Option<String>> {
    let mut found = None;
    loop {
        match r.entry()? {
            (0, _) => return Some(found),
            (10, "generator") => {
                let (mut settings, mut kind) = (None, None);
                loop {
                    match r.entry()? {
                        (0, _) => break,
                        (8, "settings") => settings = Some(r.str()?.to_string()),
                        (8, "type") => kind = Some(r.str()?.to_string()),
                        (t, _) => r.skip(t)?,
                    }
                }
                if kind.as_deref() == Some("minecraft:noise") {
                    found = settings;
                }
            }
            (t, _) => r.skip(t)?,
        }
    }
}
