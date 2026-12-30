//! Land nobody has been to: how high it is and what grows there, straight from the formulas and the seed. No chunk is made for it. It is only
//! ever asked for a coarse grid, and heights leave here in steps of two blocks: enough to see hills, too little to look into the seed.

pub mod climate;
pub mod data;
pub mod density;
pub mod json;
pub mod noise;

use climate::Climate;
use data::Data;
use density::{Asker, Functions, Reader};
use json::Json;
use std::sync::Arc;

/// In the rough formula the game counts on its bumps and caves. Without them this much is missing at the surface.
const BUMPS: f32 = 1.09375;

/// The formulas of one dimension.
pub struct Generator {
    functions: Arc<Functions>,
    density: u32,
    upper: u32,
    lower: i32,
    climate: [u32; 5],
    pub sea: i32,
}

/// One of these for every thread.
pub struct Ground {
    g: Arc<Generator>,
    ask: Asker,
}

impl Generator {
    /// `settings`: the name of the noise settings in the world's own file. `None` when something in the files is not known here.
    pub fn new(data: &Data, seed: i64, settings: &str) -> Option<Generator> {
        let s = data.get("noise_settings", settings)?;
        if s.get("legacy_random_source") == Some(&Json::Bool(true)) {
            return None; // Nether and End: other random numbers, and no such formula
        }
        let router = s.get("noise_router")?;
        let mut r = Reader::new(data, noise::Random::seeded(seed).fork());
        let mut top = router.get("chunk_surface_level")?.clone();
        // It is packed into helpers that make it coarser.
        for _ in 0..16 {
            match top.get("type").and_then(Json::text).map(|t| t.trim_start_matches("minecraft:").to_string()).as_deref() {
                Some("find_top_surface") => break,
                Some(_) => top = top.get("input")?.clone(),
                None => top = data.get("density_function", top.text()?)?,
            }
        }
        let density = r.read(top.get("density")?)?;
        let upper = r.read(top.get("upper_bound")?)?;
        let mut climate = [0; 5];
        for (c, k) in climate.iter_mut().zip(["temperature", "vegetation", "continents", "erosion", "ridges"]) {
            *c = r.read(router.get(k)?)?;
        }
        Some(Generator { functions: r.done(), density, upper, lower: top.get("lower_bound")?.number()? as i32, climate, sea: s.get("sea_level")?.number()? as i32 })
    }
}

impl Ground {
    pub fn new(g: Arc<Generator>) -> Ground {
        Ground { ask: Asker::new(g.functions.clone()), g }
    }

    pub fn sea(&self) -> i32 {
        self.g.sea
    }

    /// The first height above the ground. `None`: there is none.
    pub fn height(&mut self, x: i32, z: i32) -> Option<i32> {
        let g = self.g.clone();
        let mut y = (self.ask.get(g.upper, x, 0, z) as i32 + 40).div_euclid(8) * 8;
        let mut above = self.ask.get(g.density, x, y, z) + BUMPS;
        if above > 0.0 {
            return Some(y);
        }
        while y > g.lower {
            y -= 8;
            let here = self.ask.get(g.density, x, y, z) + BUMPS;
            if here > 0.0 {
                return Some(y + (8.0 * here / (here - above)).ceil() as i32);
            }
            above = here;
        }
        None
    }

    pub fn biome(&mut self, x: i32, z: i32) -> &'static str {
        climate::biome(&self.climate(x, z))
    }

    pub fn climate(&mut self, x: i32, z: i32) -> Climate {
        // The game asks for biomes in cells of four blocks.
        let (x, z) = (x >> 2 << 2, z >> 2 << 2);
        let g = self.g.clone();
        let [warm, wet, inland, erosion, ridges] = g.climate.map(|c| self.ask.get(c, x, 0, z));
        Climate { warm, wet, inland, erosion, ridges }
    }
}
