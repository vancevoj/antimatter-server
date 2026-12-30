//! crowd SERVER WORLD KEEP PLAYERS APART: so many players join at once, APART blocks from each other, and ask for everything a client asks for. How long it takes and what it costs.
use antimatter_server::{config::Config, engine::Engine, pack::{self, Bytes}, sight::Somebody};
use std::{path::Path, time::{Duration, Instant}};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (n, apart): (i32, i32) = (a[4].parse().unwrap(), a[5].parse().unwrap());
    let e = Engine::new(Config { speed: 8 << 20, ..Config::default() }, Path::new(&a[1]), Path::new(&a[2]), Path::new(&a[3]), &[("minecraft:overworld".to_string(), -64)]);
    let threads = e.start();
    while !e.status().contains(" 0 region files to go") || e.status().contains(" 0 chunks read") && e.up() < 3000 {
        std::thread::sleep(Duration::from_millis(100));
    }
    let place = |p: i32| ((p % 10) * apart, (p / 10) * apart);
    let here: Vec<_> = (0..n).map(|p| Somebody { id: p as u64, world: "minecraft:overworld", x: place(p).0, z: place(p).1, spectator: false }).collect();
    let mut open: Vec<Vec<(u8, i32, i32)>> = Vec::new();
    for p in 0..n {
        let (x, z) = place(p);
        let mut w = Vec::new();
        // Around the player fine, further away coarser, as a client chooses.
        for level in 0..=4u8 {
            let (wide, far) = (32 << level, 256 << level);
            for pz in (z - far) / wide..=(z + far) / wide {
                for px in (x - far) / wide..=(x + far) / wide {
                    let d = ((px * wide + wide / 2 - x).abs()).max((pz * wide + wide / 2 - z).abs());
                    if level == 0 || d >= far / 2 {
                        w.push((level, px, pz));
                    }
                }
            }
        }
        open.push(w);
        e.packet(p as u64, p as u64, &[1, 2]);
    }
    let all: usize = open.iter().map(Vec::len).sum();
    e.places(&here);
    let (t, mut got, mut bytes, mut last) = (Instant::now(), 0, 0, Instant::now());
    for (p, w) in open.iter().enumerate() {
        let mut m = vec![2, 0];
        pack::varint(&mut m, w.len() as u32);
        for &(l, x, z) in w {
            m.push(l);
            pack::signed(&mut m, x);
            pack::signed(&mut m, z);
            m.extend([0; 4]);
        }
        e.packet(p as u64, p as u64, &m);
    }
    // The corners are too far away and get no answer.
    while last.elapsed() < Duration::from_secs(2) {
        for (_, _, messages) in e.outgoing(0.05) {
            for m in messages {
                bytes += m.len();
                let mut b = Bytes(&m);
                if b.u8() != Some(3) {
                    continue;
                }
                while !b.0.is_empty() {
                    (b.varint(), b.u8(), b.signed(), b.signed(), b.u32());
                    let parts = b.u8().unwrap();
                    for bit in [1, 2] {
                        if parts & bit != 0 {
                            let l = b.varint().unwrap() as usize;
                            b.take(l);
                        }
                    }
                    got += 1;
                    last = Instant::now();
                }
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let rss = std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().find(|l| l.starts_with("VmHWM")).unwrap_or("").to_string();
    println!("{n} players, {apart} blocks apart: {got} of {all} pieces in {:.1} s, {:.1} MB, {rss}", (last - t).as_secs_f64(), bytes as f64 / 1e6);
    e.stop();
    threads.into_iter().for_each(|t| t.join().unwrap());
}
