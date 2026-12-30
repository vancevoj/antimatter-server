//! nature SERVER WORLD: what lies on top of land nobody has touched, and how far it is from the formulas. For the rules in src/people.rs.
use antimatter_server::{gen::Ground, names::Names, nbt, people, piece::*, region, view, world::World};
use std::{collections::HashMap, path::Path, sync::{Arc, Mutex}};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let w = World::open(Path::new(&a[2])).expect("no world");
    let g = Arc::new(w.generator("minecraft:overworld", &w.data(Path::new(&a[1]))).expect("no formulas"));
    let regions = w.regions("minecraft:overworld");
    let all: Vec<_> = std::fs::read_dir(&regions).unwrap().filter_map(|e| region::name(e.unwrap().file_name().to_str()?)).collect();
    let todo = Mutex::new(all);
    // Blocks on top, by chunks: without structures, and with which structures. Then how far off the ground is, and how many chunks have been lived in.
    let sum = Mutex::new((HashMap::<String, u32>::new(), HashMap::<(String, String), u32>::new(), Vec::<(i32, i32)>::new(), [0u32; 4]));
    std::thread::scope(|s| (0..6).for_each(|_| { s.spawn(|| {
        let names = Names::default();
        let mut ground = Ground::new(g.clone());
        let (mut packed, mut raw) = (Vec::new(), Vec::new());
        loop {
            let Some((rx, rz)) = todo.lock().unwrap().pop() else { break };
            let Some(mut r) = region::Region::open(&regions, rx, rz) else { continue };
            let (mut free, mut with, mut off, mut n) = (HashMap::<u16, u32>::new(), HashMap::<(u16, String), u32>::new(), Vec::new(), [0u32; 4]);
            for i in 0..1024 {
                if r.times[i] == 0 || r.read(i, &mut packed, &mut raw).is_none() { continue }
                let Some(c) = nbt::chunk(&raw) else { continue };
                n[0] += 1;
                if c.inhabited > 200 { n[1] += 1; continue }
                let top = view::columns(&c, &names);
                let mut here: Vec<u16> = top.iter().filter(|c| c.kind != UNKNOWN && c.kind != VOID).map(|c| c.block).collect();
                here.sort();
                here.dedup();
                let above: Vec<&str> = c.structures.iter().map(|s| s.trim_start_matches("minecraft:")).filter(|s| !["mineshaft", "trial_chambers", "stronghold", "ancient_city", "buried_treasure", "mineshaft_mesa"].contains(s)).collect();
                if above.is_empty() {
                    n[2] += 1;
                    if people::been(&c, &top, &names) {
                        n[3] += 1;
                        here.iter().filter(|b| !names.natural(**b)).for_each(|b| *with.entry((*b, "LEFT OUT".into())).or_default() += 1);
                    }
                    here.iter().for_each(|b| *free.entry(*b).or_default() += 1);
                    let (mut some, mut most) = (0, 0);
                    for k in 0..16 {
                        let (x, z) = (k % 4 * 4 + 2, k / 4 * 4 + 2);
                        let t = top[z * 16 + x];
                        if t.kind == UNKNOWN || t.kind == VOID { continue }
                        let Some(h) = ground.height(c.x * 16 + x as i32, c.z * 16 + z as i32) else { continue };
                        let d = (t.ground as i32 - h).abs();
                        most = most.max(d);
                        some += (d > 12) as i32;
                    }
                    off.push((most, some));
                } else {
                    here.iter().for_each(|b| *with.entry((*b, above[0].into())).or_default() += 1);
                }
            }
            let mut s = sum.lock().unwrap();
            free.into_iter().for_each(|(b, n)| *s.0.entry(names.name(b).to_string()).or_default() += n);
            with.into_iter().for_each(|((b, w), n)| *s.1.entry((names.name(b).to_string(), w)).or_default() += n);
            s.2.extend(off);
            (0..4).for_each(|k| s.3[k] += n[k]);
        }
    }); }));
    let (free, with, mut off, n) = sum.into_inner().unwrap();
    println!("{} chunks, {} lived in, {} without structures, {} of those would be left out", n[0], n[1], n[2], n[3]);
    println!("because of {:?}", with.iter().filter(|w| w.0.1 == "LEFT OUT").map(|w| (&w.0.0, w.1)).collect::<Vec<_>>());
    let mut f: Vec<_> = free.iter().collect();
    f.sort_by_key(|(_, n)| -(**n as i64));
    println!("on top without structures: {}", f.iter().map(|(b, n)| format!("{} {n}", b.trim_start_matches("minecraft:"))).collect::<Vec<_>>().join(", "));
    let mut only: HashMap<&String, String> = HashMap::new();
    with.iter().filter(|((b, _), _)| !free.contains_key(b)).for_each(|((b, w), n)| only.entry(w).or_default().push_str(&format!(" {} {n}", b.trim_start_matches("minecraft:"))));
    only.iter().for_each(|(w, b)| println!("only with {w}:{b}"));
    let l = off.len();
    off.sort();
    println!("largest difference of a chunk: {:?}", [50, 90, 95, 98, 99].map(|p| (p, off[l * p / 100].0)));
    let mut c: Vec<_> = off.iter().map(|o| o.1).collect();
    c.sort();
    println!("places of 16 that are more than 12 off: {:?}", [50, 90, 95, 98, 99].map(|p| (p, c[l * p / 100])));
}
