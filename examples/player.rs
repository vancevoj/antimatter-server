//! player SERVER WORLD KEEP X Z DISTANCE [LEVEL]: a player without a game. Starts the engine as the plugin does, asks for the land around a place and says what comes.
use antimatter_server::{config::Config, engine::Engine, pack::{self, Bytes}, piece::*, sight::Somebody};
use std::{collections::BTreeMap, path::Path, time::{Duration, Instant}};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n: Vec<i32> = a[4..].iter().map(|v| v.parse().unwrap()).collect();
    let (x, z, far) = (n[0], n[1], n[2]);
    let worlds = [("minecraft:overworld".to_string(), -64), ("minecraft:the_nether".to_string(), 0), ("minecraft:the_end".to_string(), 0)];
    let e = Engine::new(Config { cores: 2.0, speed: 8 << 20, ..Config::default() }, Path::new(&a[1]), Path::new(&a[2]), Path::new(&a[3]), &worlds);
    let threads = e.start();
    let begun = Instant::now();
    let mut names: Vec<String> = Vec::new();
    e.packet(7, 9, &[1, 2]);
    let mut want: Vec<(u8, i32, i32)> = Vec::new();
    for level in n.get(3).map_or(0..=6, |&l| l..=l) {
        let w = 32 << level;
        for pz in (z - far).div_euclid(w)..=(z + far).div_euclid(w) {
            for px in (x - far).div_euclid(w)..=(x + far).div_euclid(w) {
                want.push((level as u8, px, pz));
            }
        }
    }
    let all = want.len();
    let mut open = 0;
    // For every level: pieces, with columns, with a grid, bytes, lowest and highest ground.
    let mut found: BTreeMap<u8, (usize, usize, usize, usize, i32, i32, BTreeMap<String, usize>)> = BTreeMap::new();
    let mut got = 0;
    while got < all && begun.elapsed() < Duration::from_secs(45) {
        e.places(&[Somebody { id: 7, world: "minecraft:overworld", x, z, spectator: false }]);
        if open == 0 && !want.is_empty() {
            let some: Vec<_> = want.drain(..want.len().min(1000)).collect();
            open = some.len();
            let mut m = vec![2, 0];
            pack::varint(&mut m, some.len() as u32);
            for (l, px, pz) in some {
                m.push(l);
                pack::signed(&mut m, px);
                pack::signed(&mut m, pz);
                m.extend([0; 4]);
            }
            e.packet(7, 9, &m);
        }
        for (_, _, messages) in e.outgoing(0.05) {
            for m in messages {
                let mut b = Bytes(&m);
                match b.u8().unwrap() {
                    1 => println!("hello, version {}", b.u8().unwrap()),
                    2 => {
                        assert_eq!(b.varint().unwrap() as usize, names.len());
                        for _ in 0..b.varint().unwrap() {
                            let l = b.varint().unwrap() as usize;
                            names.push(String::from_utf8(b.take(l).unwrap().to_vec()).unwrap());
                        }
                    }
                    3 => while !b.0.is_empty() {
                        let before = b.0.len();
                        assert_eq!(b.varint(), Some(0));
                        let (level, _px, _pz, _stamp, parts) = (b.u8().unwrap(), b.signed().unwrap(), b.signed().unwrap(), b.u32().unwrap(), b.u8().unwrap());
                        let f = found.entry(level).or_insert((0, 0, 0, 0, i32::MAX, i32::MIN, BTreeMap::new()));
                        f.0 += 1;
                        if parts & 1 != 0 {
                            f.1 += 1;
                            let l = b.varint().unwrap() as usize;
                            let p = pack::unpack(b.take(l).unwrap()).unwrap();
                            for c in p.0.iter().filter(|c| c.kind != UNKNOWN && c.kind != VOID) {
                                f.4 = f.4.min(c.top as i32);
                                f.5 = f.5.max(c.top as i32);
                            }
                        }
                        if parts & 2 != 0 {
                            f.2 += 1;
                            let l = b.varint().unwrap() as usize;
                            let raw = pack::inflate(b.take(l).unwrap(), 1 << 18).unwrap();
                            let mut g = Bytes(&raw);
                            let (_step, n, mut last) = (1 << g.u8().unwrap(), g.u8().unwrap() as usize, 0);
                            for _ in 0..n * n {
                                last += g.signed().unwrap();
                                f.4 = f.4.min(last * 2);
                                f.5 = f.5.max(last * 2);
                            }
                            for _ in 0..g.u8().unwrap() {
                                *f.6.entry(names[g.varint().unwrap() as usize].clone()).or_default() += 1;
                            }
                        }
                        f.3 += before - b.0.len();
                        got += 1;
                        open -= 1;
                    }
                    k => panic!("a message of kind {k}"),
                }
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    println!("{got} of {all} pieces in {:.1} s, {} names", begun.elapsed().as_secs_f64(), names.len());
    for (l, f) in &found {
        let mut b: Vec<_> = f.6.iter().collect();
        b.sort_by_key(|(_, n)| -(**n as i64));
        println!("level {l}: {} pieces, {} with columns, {} with a grid, {} bytes each, heights {} to {}, biomes {:?}", f.0, f.1, f.2, f.3 / f.0.max(1), f.4, f.5, &b[..b.len().min(5)]);
    }
    println!("{}", e.status());
    for (_, l) in e.lines() {
        println!("log: {l}");
    }
    e.stop();
    threads.into_iter().for_each(|t| t.join().unwrap());
}
