//! compare SERVER WORLD: how far the formulas are from the ground that was really made, and how often the biome is the right one.
use antimatter_server::{gen::Ground, names::Names, pack, piece::*, region, tile, world::World};
use std::{collections::HashMap, fs::File, path::Path, sync::Arc, time::Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let w = World::open(Path::new(&a[2])).expect("no world");
    let t = Instant::now();
    let data = w.data(Path::new(&a[1]));
    println!("{} files in {:.1} ms", data.len(), t.elapsed().as_secs_f64() * 1e3);
    let mut g = Ground::new(Arc::new(w.generator("minecraft:overworld", &data).expect("no formulas")));
    let names = Names::default();
    let (regions, tiles) = (w.regions("minecraft:overworld"), std::env::temp_dir().join(format!("amcmp-{}", std::process::id())));
    let (mut off, mut same, mut all, mut wrong, mut signed) = (Vec::new(), 0, 0, HashMap::<(String, String), HashMap<String, i32>>::new(), 0i64);
    let (mut asked, mut spent) = (0u32, 0f64);
    for e in std::fs::read_dir(&regions).unwrap() {
        let Some((x, z)) = region::name(e.unwrap().file_name().to_str().unwrap()) else { continue };
        if tile::refresh(&regions, &tiles, x, z, &names, true, || true).unwrap().chunks == 0 {
            continue;
        }
        let mut f = File::open(tile::path(&tiles, x, z)).unwrap();
        let h = tile::Head::read(&mut f).unwrap();
        for i in 0..256usize {
            let p = pack::unpack(&h.piece(&mut f, 0, i % 16, i / 16).unwrap()).unwrap();
            for k in (0..ALL).step_by(33) {
                let c = p.0[k];
                if c.kind == UNKNOWN || c.kind == VOID {
                    continue;
                }
                let (bx, bz) = (x * 512 + (i % 16 * 32 + k % 32) as i32, z * 512 + (i / 16 * 32 + k / 32) as i32);
                let t = Instant::now();
                let (Some(y), b) = (g.height(bx, bz), g.biome(bx, bz)) else { continue };
                spent += t.elapsed().as_secs_f64();
                asked += 1;
                let d = y - c.ground as i32;
                off.push(d.abs());
                signed += d as i64;
                all += 1;
                let real = names.name(c.biome);
                let real = real.trim_start_matches("minecraft:");
                if real == b { same += 1 } else { *wrong.entry((real.into(), b.into())).or_default().entry(format!("{:?}", antimatter_server::gen::climate::steps(&g.climate(bx, bz)))).or_default() += 1 }
            }
        }
    }
    off.sort();
    println!("{all} places: height off by {} in the middle, {} at nine of ten, mean {:.1}; biome right in {:.1} %; {:.1} us a place", off[all / 2], off[all * 9 / 10], signed as f64 / all as f64, 100. * same as f64 / all as f64, spent / asked as f64 * 1e6);
    let mut w: Vec<_> = wrong.into_iter().collect();
    let sum = |n: &HashMap<String, i32>| n.values().sum::<i32>();
    w.sort_by_key(|(_, n)| -sum(n));
    w.iter().take(26).for_each(|((r, b), n)| {
        let mut k: Vec<_> = n.iter().collect();
        k.sort_by_key(|(_, n)| -**n);
        println!("{:5.2} % is {r}, said {b}: {}", 100. * sum(n) as f64 / all as f64, k.iter().take(5).map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(" "));
    });
    let _ = std::fs::remove_dir_all(tiles);
}
