//! spot SERVER WORLD X Z SIZE STEP: the biomes and heights the formulas say, next to what was generated.
use antimatter_server::{gen::Ground, names::Names, nbt, region::Region, view, world::World};
use std::{path::Path, sync::Arc};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n: Vec<i32> = a[3..].iter().map(|v| v.parse().unwrap()).collect();
    let w = World::open(Path::new(&a[2])).expect("no world");
    let mut g = Ground::new(Arc::new(w.generator("minecraft:overworld", &w.data(Path::new(&a[1]))).expect("no formulas")));
    let (names, regions) = (Names::default(), w.regions("minecraft:overworld"));
    let (mut packed, mut raw) = (Vec::new(), Vec::new());
    for z in (n[1] - n[2]..=n[1] + n[2]).step_by(n[3] as usize) {
        for x in (n[0] - n[2]..=n[0] + n[2]).step_by(n[3] as usize) {
            let (cx, cz) = (x >> 4, z >> 4);
            let real = Region::open(&regions, cx >> 5, cz >> 5).and_then(|mut r| r.read(((cz & 31) * 32 + (cx & 31)) as usize, &mut packed, &mut raw)).and_then(|_| nbt::chunk(&raw)).map(|c| {
                let t = view::columns(&c, &names)[((z & 15) * 16 + (x & 15)) as usize];
                format!("{} {} {} ({} ticks)", t.ground, names.name(t.block).trim_start_matches("minecraft:"), names.name(t.biome).trim_start_matches("minecraft:"), c.inhabited)
            });
            println!("{x} {z}: said {:?} {}, is {}", g.height(x, z), g.biome(x, z), real.unwrap_or_default());
        }
    }
}
