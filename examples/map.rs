//! map REGIONS OUT.ppm X Z SIZE: makes the land of a world's region files and draws it from above. Only for looking at the result.
use antimatter_server::names::Names;
use antimatter_server::{pack, piece::*, region, tile};
use std::{fs::File, io::Write, path::Path, time::Instant};

fn colour(block: &str, biome: &str, kind: u8) -> [f32; 3] {
    let s = block.trim_start_matches("minecraft:");
    if kind == WATER {
        return if biome.contains("warm") { [50., 130., 200.] } else { [45., 80., 170.] };
    }
    let t: &[(&str, [f32; 3])] = &[("leaves", [45., 85., 30.]), ("grass_block", [110., 150., 70.]), ("sand", [220., 207., 163.]), ("snow", [240., 245., 248.]), ("dirt", [134., 96., 67.]), ("podzol", [92., 64., 24.]), ("gravel", [131., 127., 126.]),
        ("ice", [145., 183., 253.]), ("terracotta", [170., 100., 65.]), ("end_stone", [219., 222., 158.]), ("mud", [60., 57., 60.]), ("moss", [89., 109., 45.])];
    t.iter().find(|(k, _)| s.contains(k)).map_or([128., 128., 128.], |(_, c)| *c)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (regions, out) = (Path::new(&a[1]), &a[2]);
    let (x0, z0, size): (i32, i32, usize) = (a[3].parse().unwrap(), a[4].parse().unwrap(), a[5].parse().unwrap());
    let level: usize = a.get(6).map_or(0, |l| l.parse().unwrap());
    let names = Names::default();
    let tiles = std::env::temp_dir().join(format!("amtiles-{}", std::process::id()));
    let mut all: Vec<_> = std::fs::read_dir(regions).unwrap().filter_map(|e| region::name(e.ok()?.file_name().to_str()?)).collect();
    all.sort();
    let (mut chunks, mut bytes, mut from) = (0, 0, 0);
    let t = Instant::now();
    for &(x, z) in &all {
        let c = tile::refresh(regions, &tiles, x, z, &names, true, || true).unwrap_or_default();
        chunks += c.chunks;
        bytes += tile::path(&tiles, x, z).metadata().map_or(0, |m| m.len());
        from += regions.join(format!("r.{x}.{z}.mca")).metadata().unwrap().len();
    }
    let s = t.elapsed().as_secs_f64();
    println!("{} regions, {chunks} chunks in {s:.2} s = {:.0} chunks/s, {:.1} MB of land from {:.1} MB of world, {} names", all.len(), chunks as f64 / s, bytes as f64 / 1e6, from as f64 / 1e6, names.len());
    let t = Instant::now();
    let again: usize = all.iter().map(|&(x, z)| tile::refresh(regions, &tiles, x, z, &names, true, || true).unwrap().chunks).sum();
    println!("again: {again} chunks, {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    let wide = 512 >> level;
    let mut map = vec![Column::default(); size * size];
    for z in 0..size {
        for x in 0..size {
            if x % 32 != 0 || z % 32 != 0 {
                continue;
            }
            let (bx, bz) = ((x0 >> level) + x as i32, (z0 >> level) + z as i32);
            let (rx, rz) = (bx.div_euclid(wide), bz.div_euclid(wide));
            let Ok(mut f) = File::open(tile::path(&tiles, rx, rz)) else { continue };
            let h = tile::Head::read(&mut f).unwrap();
            let p = pack::unpack(&h.piece(&mut f, level, bx.rem_euclid(wide) as usize / 32, bz.rem_euclid(wide) as usize / 32).unwrap()).unwrap();
            for i in 0..ALL {
                map[(z + i / N) * size + x + i % N] = p.0[i];
            }
        }
    }
    let mut img = Vec::with_capacity(size * size * 3);
    for z in 0..size {
        for x in 0..size {
            let c = map[z * size + x];
            let north = map[z.saturating_sub(1) * size + x];
            let shade = if c.kind == WATER { 1.0 - ((c.top - c.ground) as f32 / 40.).min(0.5) } else { 1.0 + ((c.top - north.top) as f32 * 0.08).clamp(-0.35, 0.25) };
            let rgb = if c.kind == UNKNOWN { [30., 0., 40.] } else if c.kind == VOID { [0.; 3] } else { colour(&names.name(c.block), &names.name(c.biome), c.kind) };
            img.extend(rgb.map(|v| (v * shade).clamp(0., 255.) as u8));
        }
    }
    let mut f = File::create(out).unwrap();
    write!(f, "P6 {size} {size} 255\n").unwrap();
    f.write_all(&img).unwrap();
    let _ = std::fs::remove_dir_all(&tiles);
}
