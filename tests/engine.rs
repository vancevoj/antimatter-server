//! The engine with a small world of its own and a player who speaks the protocol of docs/PROTOCOL.md.
use antimatter_server::{config::{Config, Show}, engine::Engine, pack::{self, Bytes}, piece::*, sight::Somebody};
use std::{fs, io::Write, path::{Path, PathBuf}, sync::{atomic::{AtomicU32, Ordering}, Arc}, thread::JoinHandle, time::{Duration, Instant, SystemTime}};

const OVER: &str = "minecraft:overworld";
const STONE: Made = ("minecraft:stone", 0, "");

fn text(o: &mut Vec<u8>, s: &str) {
    o.extend((s.len() as u16).to_be_bytes());
    o.extend(s.as_bytes());
}

fn tag(o: &mut Vec<u8>, kind: u8, name: &str) {
    o.push(kind);
    text(o, name);
}

fn strings(o: &mut Vec<u8>, name: &str, all: &[&str]) {
    tag(o, 9, name);
    o.push(8);
    o.extend((all.len() as i32).to_be_bytes());
    all.iter().for_each(|s| text(o, s));
}

/// What a chunk is made of, how long players were near it, and a structure in it.
type Made<'a> = (&'a str, i64, &'a str);

/// A finished chunk: one section full of a block, its top at y = 80, below open sky.
fn chunk(x: i32, z: i32, (block, inhabited, structure): Made) -> Vec<u8> {
    let mut o = Vec::new();
    tag(&mut o, 10, "");
    for (n, v) in [("xPos", x), ("zPos", z)] {
        tag(&mut o, 3, n);
        o.extend(v.to_be_bytes());
    }
    tag(&mut o, 8, "status");
    text(&mut o, "minecraft:full");
    tag(&mut o, 4, "InhabitedTime");
    o.extend(inhabited.to_be_bytes());
    tag(&mut o, 10, "structures");
    tag(&mut o, 10, "References");
    if !structure.is_empty() {
        tag(&mut o, 12, structure);
        o.extend(1i32.to_be_bytes());
        o.extend(0i64.to_be_bytes());
    }
    o.extend([0, 0]);
    tag(&mut o, 9, "sections");
    o.push(10);
    o.extend(2i32.to_be_bytes());
    for (y, b) in [(4i8, block), (5, "minecraft:air")] {
        tag(&mut o, 1, "Y");
        o.push(y as u8);
        tag(&mut o, 10, "block_states");
        strings(&mut o, "palette", &[b]);
        o.push(0);
        tag(&mut o, 10, "biomes");
        strings(&mut o, "palette", &["minecraft:plains"]);
        o.push(0);
        o.push(0);
    }
    o.push(0);
    o
}

/// The 32 by 32 chunks of region 0 0, the file written a minute ago.
fn region<'a>(world: &Path, when: u32, made: impl Fn(i32, i32) -> Made<'a>) {
    let mut head = vec![0u8; 8192];
    let mut body = Vec::new();
    for i in 0..1024usize {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(&chunk(i as i32 % 32, i as i32 / 32, made(i as i32 % 32, i as i32 / 32))).unwrap();
        let packed = z.finish().unwrap();
        head[i * 4..i * 4 + 4].copy_from_slice(&((2 + i as u32) << 8 | 1).to_be_bytes());
        head[4096 + i * 4..4100 + i * 4].copy_from_slice(&when.to_be_bytes());
        body.extend((packed.len() as u32 + 1).to_be_bytes());
        body.push(2);
        body.extend(&packed);
        body.resize((i + 1) * 4096, 0);
    }
    let folder = world.join("dimensions/minecraft/overworld/region");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("r.0.0.mca");
    fs::write(&file, [head, body].concat()).unwrap();
    fs::File::options().write(true).open(&file).unwrap().set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();
}

fn world(folder: &Path, seed: i64) {
    let mut o = Vec::new();
    tag(&mut o, 10, "");
    tag(&mut o, 10, "data");
    tag(&mut o, 4, "seed");
    o.extend(seed.to_be_bytes());
    tag(&mut o, 10, "dimensions");
    o.extend([0, 0, 0]);
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(&o).unwrap();
    fs::create_dir_all(folder.join("data/minecraft")).unwrap();
    fs::write(folder.join("data/minecraft/world_gen_settings.dat"), z.finish().unwrap()).unwrap();
}

struct Server {
    e: Arc<Engine>,
    threads: Vec<JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.e.stop();
        self.threads.drain(..).for_each(|t| t.join().unwrap());
    }
}

fn folder() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let f = std::env::temp_dir().join(format!("amserver-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    let _ = fs::remove_dir_all(&f);
    fs::create_dir_all(&f).unwrap();
    f
}

fn serve(at: &Path, config: Config) -> Server {
    let e = Engine::new(config, &at.join("server"), &at.join("world"), &at.join("keep"), &[(OVER.into(), -64), ("minecraft:the_nether".into(), 0)]);
    let threads = e.start();
    Server { e, threads }
}

fn until_read(s: &Server) {
    let started = Instant::now();
    while s.e.status().contains("1 region files to go") || s.e.status().contains(" 0 chunks read") {
        assert!(started.elapsed() < Duration::from_secs(20), "{}", s.e.status());
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(300));
}

#[derive(Debug)]
struct Got {
    level: u8,
    x: i32,
    z: i32,
    stamp: u32,
    parts: u8,
    piece: Option<Piece>,
}

fn somebody(id: u64, x: i32, z: i32) -> Somebody<'static> {
    Somebody { id, world: OVER, x, z, spectator: false }
}

#[derive(Default)]
struct Player {
    id: u64,
    names: Vec<String>,
    world: u64,
    got: Vec<Got>,
    bytes: usize,
    /// The fewest chunks to ask for.
    near: Option<u32>,
}

impl Player {
    fn hello(&self, s: &Server) {
        s.e.packet(self.id, 40 + self.id, &[1, 2]);
    }

    fn want(&self, s: &Server, all: &[(u8, i32, i32, u32)]) {
        let mut m = vec![2, 0];
        pack::varint(&mut m, all.len() as u32);
        for &(level, x, z, stamp) in all {
            m.push(level);
            pack::signed(&mut m, x);
            pack::signed(&mut m, z);
            m.extend(stamp.to_be_bytes());
        }
        s.e.packet(self.id, 40 + self.id, &m);
    }

    /// Takes what comes until `enough` pieces are here or the time is over.
    fn take(&mut self, s: &Server, at: (i32, i32), enough: usize, most: Duration) {
        let end = Instant::now() + most;
        while self.got.len() < enough && Instant::now() < end {
            s.e.places(&[somebody(self.id, at.0, at.1)]);
            for (id, connection, messages) in s.e.outgoing(0.05) {
                assert_eq!((id, connection), (self.id, 40 + self.id));
                messages.iter().for_each(|m| self.read(m));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn read(&mut self, m: &[u8]) {
        self.bytes += m.len();
        let mut b = Bytes(m);
        match b.u8().unwrap() {
            1 => {
                assert_eq!(b.u8(), Some(2));
                self.world = u64::from_be_bytes(b.take(8).unwrap().try_into().unwrap());
                assert_eq!(b.varint(), Some(4096));
                assert_eq!(b.varint(), Some(1), "the Nether has no horizon");
                let n = b.varint().unwrap() as usize;
                assert_eq!(b.take(n).unwrap(), OVER.as_bytes());
                assert_eq!(b.signed(), Some(-64));
            }
            2 => {
                assert_eq!(b.varint().unwrap() as usize, self.names.len(), "names come in order");
                for _ in 0..b.varint().unwrap() {
                    let n = b.varint().unwrap() as usize;
                    self.names.push(String::from_utf8(b.take(n).unwrap().to_vec()).unwrap());
                }
            }
            3 => while !b.0.is_empty() {
                assert_eq!(b.varint(), Some(0));
                let mut g = Got { level: b.u8().unwrap(), x: b.signed().unwrap(), z: b.signed().unwrap(), stamp: b.u32().unwrap(), parts: b.u8().unwrap(), piece: None };
                if g.parts & 1 != 0 {
                    let n = b.varint().unwrap() as usize;
                    let p = pack::unpack(b.take(n).unwrap()).unwrap();
                    assert!(p.0.iter().all(|c| (c.block.max(c.biome) as usize) < self.names.len()), "a name comes before the piece that uses it");
                    g.piece = Some(p);
                }
                assert_eq!(g.parts & 2, 0, "this world has no formulas");
                self.got.push(g);
            },
            4 => self.near = b.varint(),
            k => panic!("a message of kind {k}"),
        }
    }

    fn block(&self, g: &Got) -> &str {
        &self.names[g.piece.as_ref().unwrap().0[0].block as usize]
    }
}

#[test]
fn land_goes_to_who_asks_and_changes_come_by_themselves() {
    let at = folder();
    world(&at.join("world"), 5);
    region(&at.join("world"), 1000, |_, _| STONE);
    let s = serve(&at, Config { buildings: true, ..Config::default() });
    let mut p = Player { id: 7, ..Default::default() };
    // Without a greeting nothing comes.
    p.want(&s, &[(0, 0, 0, 0)]);
    p.take(&s, (8, 8), 1, Duration::from_millis(200));
    assert_eq!((p.got.len(), p.bytes), (0, 0));

    until_read(&s);
    p.hello(&s);
    // One that is there, one that is coarser than a region file, one nobody has been to, one that is too far away.
    p.want(&s, &[(0, 3, 4, 0), (5, 0, 0, 0), (0, -9, 0, 0), (0, 900, 0, 0)]);
    p.take(&s, (8, 8), 4, Duration::from_millis(1500));
    assert_ne!(p.world, 0);
    let g: Vec<_> = p.got.drain(..).collect();
    assert_eq!(g.iter().map(|g| (g.level, g.x, g.z, g.parts)).collect::<Vec<_>>(), [(0, 3, 4, 1), (5, 0, 0, 1), (0, -9, 0, 0)]);
    let whole = g[0].piece.as_ref().unwrap();
    assert!(whole.0.iter().all(|c| c.kind == GROUND && c.top == 80 && c.ground == 80));
    assert_eq!(p.block(&g[0]), "minecraft:stone");
    assert_eq!(p.names[whole.0[0].biome as usize], "minecraft:plains");
    // Half of the coarse one was generated.
    assert_eq!(g[1].piece.as_ref().unwrap().0.iter().filter(|c| c.kind == GROUND).count(), 16 * 16);

    // Whoever has it already gets only the word that it is still right.
    let stamp = g[0].stamp;
    std::thread::sleep(Duration::from_millis(3100));
    p.want(&s, &[(0, 3, 4, stamp)]);
    p.take(&s, (8, 8), 1, Duration::from_secs(3));
    let same = p.got.pop().unwrap();
    assert_eq!((same.parts, same.stamp), (4, stamp));

    // Somebody builds, and the land comes again without a question.
    region(&at.join("world"), 2000, |_, _| ("minecraft:gold_block", 0, ""));
    p.take(&s, (8, 8), 2, Duration::from_secs(25));
    let g = p.got.iter().find(|g| g.level == 0).expect("the change did not come");
    assert_eq!(((g.x, g.z), p.block(g)), ((3, 4), "minecraft:gold_block"));

    // Whoever does not want it any more gets nothing.
    p.got.clear();
    s.e.packet(7, 47, &[3]);
    let before = p.bytes;
    p.want(&s, &[(0, 1, 1, 0)]);
    p.take(&s, (8, 8), 1, Duration::from_millis(300));
    assert_eq!(p.bytes, before);
    drop(s);
    fs::remove_dir_all(at).unwrap();
}

#[test]
fn after_a_jump_the_question_waits_for_the_place() {
    let at = folder();
    world(&at.join("world"), 5);
    region(&at.join("world"), 1000, |_, _| STONE);
    let s = serve(&at, Config::default());
    until_read(&s);
    let mut p = Player { id: 7, ..Default::default() };
    p.hello(&s);
    p.take(&s, (90_000, 0), 1, Duration::from_millis(100));
    // The client is there already, the server has not looked yet.
    p.want(&s, &[(0, 3, 4, 0)]);
    std::thread::sleep(Duration::from_millis(200));
    s.e.outgoing(0.05).iter().flat_map(|o| &o.2).for_each(|m| p.read(m));
    assert!(p.got.is_empty());
    p.take(&s, (8, 8), 1, Duration::from_millis(500));
    assert_eq!(p.got.len(), 1, "without another question");
    drop(s);
    fs::remove_dir_all(at).unwrap();
}

#[test]
fn what_players_have_built_stays_with_them() {
    let at = folder();
    world(&at.join("world"), 5);
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() as u32;
    // One pair of chunks for each piece in the row z = 0.
    let made = |x: i32, z: i32| match (x / 2, z / 2) {
        (0, 0) => ("minecraft:oak_planks", 90_000, ""),
        (1, 0) => ("minecraft:cobblestone", 200, ""),
        (2, 0) => ("minecraft:oak_leaves", 40_000, ""),
        (3, 0) => ("minecraft:oak_planks", 400, "minecraft:village_plains"),
        (4, 0) => ("minecraft:oak_planks", 70_000, "minecraft:village_plains"),
        (5, 0) => ("minecraft:cobblestone", 200, "minecraft:mineshaft"),
        _ => ("minecraft:grass_block", 900, ""),
    };
    region(&at.join("world"), now - 7200, made);
    let row: Vec<_> = (0..7).map(|x| (0u8, x, 0, 0u32)).collect();
    let ask = |config: Config| {
        let s = serve(&at, config);
        until_read(&s);
        let mut p = Player { id: 3, ..Default::default() };
        p.hello(&s);
        p.want(&s, &row);
        p.take(&s, (8, 8), 7, Duration::from_secs(3));
        (p.world, p.got.iter().map(|g| g.parts & 1 != 0).collect::<Vec<_>>())
    };
    let (first, seen) = ask(Config::default());
    // A base, a hut made in a hurry, a tree farm: nothing. A village shows, but not when somebody lives in it.
    assert_eq!(seen, [false, false, false, true, false, false, true]);
    let (second, seen) = ask(Config { buildings: true, ..Config::default() });
    assert_eq!(seen, [true; 7]);
    let (third, seen) = ask(Config::default());
    assert_eq!(seen, [false, false, false, true, false, false, true]);
    assert!(first != second && second != third, "clients do not keep buildings they are not to see any more");
    let land = at.join("keep/land/world/minecraft_overworld");
    fs::remove_dir_all(land).unwrap();

    // Somebody was here ten minutes ago: that is not shown yet.
    region(&at.join("world"), now - 600, made);
    let s = serve(&at, Config::default());
    std::thread::sleep(Duration::from_millis(500));
    let mut p = Player { id: 3, ..Default::default() };
    p.hello(&s);
    p.want(&s, &row);
    p.take(&s, (8, 8), 7, Duration::from_secs(3));
    assert!(p.got.len() == 7 && p.got.iter().all(|g| g.parts == 0));
    drop(s);
    fs::remove_dir_all(at).unwrap();
}

#[test]
fn the_horizon_is_there_after_a_crash() {
    let at = folder();
    world(&at.join("world"), 5);
    region(&at.join("world"), 1000, |_, _| STONE);
    drop({
        let s = serve(&at, Config::default());
        until_read(&s);
        s
    });
    // Nothing but the files of the regions is there, as when the server ended without a word.
    let land = at.join("keep/land/world/minecraft_overworld");
    assert_eq!(fs::read_dir(&land).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>(), ["0.0.land"]);
    let s = serve(&at, Config::default());
    std::thread::sleep(Duration::from_millis(500));
    let mut p = Player { id: 1, ..Default::default() };
    p.hello(&s);
    p.want(&s, &[(4, 0, 0, 0), (5, 0, 0, 0), (7, 0, 0, 0), (7, 1, 0, 0)]);
    p.take(&s, (8, 8), 4, Duration::from_secs(3));
    assert_eq!(p.got.iter().map(|g| (g.level, g.x, g.parts & 1)).collect::<Vec<_>>(), [(4, 0, 1), (5, 0, 1), (7, 0, 1), (7, 1, 0)]);
    assert!(s.e.status().contains(" 0 chunks read"), "nothing was read again: {}", s.e.status());
    drop(s);
    fs::remove_dir_all(at).unwrap();
}

#[test]
fn a_world_made_anew_is_another_world() {
    let at = folder();
    let greet = |seed: i64| {
        world(&at.join("world"), seed);
        let s = serve(&at, Config::default());
        let mut p = Player { id: 1, ..Default::default() };
        p.hello(&s);
        p.take(&s, (0, 0), 1, Duration::from_millis(100));
        p.world
    };
    let first = greet(5);
    assert_eq!(greet(5), first);
    let second = greet(6);
    assert_ne!(second, first);
    assert_ne!(greet(5), first, "its files are gone, so it has a new number");
    fs::remove_dir_all(at).unwrap();
}

#[test]
fn nobody_can_ask_for_too_much() {
    let at = folder();
    world(&at.join("world"), 5);
    region(&at.join("world"), 1000, |_, _| STONE);
    let s = serve(&at, Config { speed: 16 << 10, ..Config::default() });
    // Whatever somebody sends, nothing falls over.
    let mut r = 88172645463325252u64;
    for n in 0..20_000usize {
        let m: Vec<u8> = (0..n % 60).map(|i| {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            if i == 0 { r as u8 % 5 } else { r as u8 }
        }).collect();
        s.e.packet(r % 3, 40, &m);
    }
    (0..3).for_each(|id| s.e.packet(id, 40, &[3]));
    // All of a region over and over again: what goes out in ten seconds of the server's time stays within its speed.
    let mut p = Player { id: 9, ..Default::default() };
    p.hello(&s);
    let all: Vec<_> = (0..256).map(|i| (0u8, i % 16, i / 16, 0u32)).collect();
    for _ in 0..200 {
        p.want(&s, &all);
        p.take(&s, (8, 8), usize::MAX, Duration::from_millis(5));
    }
    assert!(p.bytes < 11 * 16384 + 65536, "{} bytes", p.bytes);
    drop(s);
    fs::remove_dir_all(at).unwrap();
}

#[test]
fn a_client_is_told_what_it_takes_to_see_the_others() {
    let at = folder();
    world(&at.join("world"), 5);
    fs::create_dir_all(at.join("server")).unwrap();
    fs::write(at.join("server/server.properties"), "view-distance=24\n").unwrap();
    let s = serve(&at, Config::default());
    let mut p = Player { id: 1, ..Default::default() };
    let look = |p: &mut Player, x: i32| {
        s.e.places(&[somebody(1, 0, 0), somebody(2, x, 0)]);
        s.e.outgoing(0.05).iter().filter(|o| o.0 == 1).flat_map(|o| &o.2).for_each(|m| p.read(m));
    };
    // Older clients do not know this, would lose sight of others and get nothing.
    s.e.packet(1, 41, &[1, 1]);
    look(&mut p, 100);
    assert_eq!((p.bytes, p.near), (0, None));
    assert!(s.e.lines().iter().any(|l| l.1.contains("older than 0.5.9")));
    p.hello(&s);
    look(&mut p, 100);
    assert_eq!(p.near, Some(12));
    assert_ne!(p.world, 0);
    look(&mut p, 17 * 16);
    assert_eq!(p.near, Some(24), "at once");
    look(&mut p, 100);
    assert_eq!(p.near, Some(24), "not down again at once");
    drop(s);
    fs::remove_dir_all(at).unwrap();
}

#[test]
fn off_means_off() {
    let at = folder();
    world(&at.join("world"), 5);
    let s = serve(&at, Config { show: Show::Off, ..Config::default() });
    assert!(s.threads.is_empty());
    let mut p = Player { id: 1, ..Default::default() };
    p.hello(&s);
    p.take(&s, (0, 0), 1, Duration::from_millis(100));
    assert_eq!(p.bytes, 0);
    drop(s);
    fs::remove_dir_all(at).unwrap();
}
