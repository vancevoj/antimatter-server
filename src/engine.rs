//! Everything that happens away from the server's thread: making land, keeping it up to date, answering players.

use crate::config::{Config, Show};
use crate::gen::{Generator, Ground};
use crate::names::Names;
use crate::pack::{self, signed, varint, Bytes};
use crate::piece::{Piece, UNKNOWN};
use crate::sight::{Sight, Somebody, Told};
use crate::world::World;
use crate::{people, region, tile};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// The form of the packets. Clients before 0.5.9 say 1: they know no NEAR, and one of them would lose sight of players without it.
pub const VERSION: u8 = 2;
/// The coarsest level there is: a piece of it is 32768 blocks wide.
pub const TOP: u8 = 10;
const HELLO: u8 = 1;
const WANT: u8 = 2;
const STOP: u8 = 3;
const NAMES: u8 = 2;
const PIECES: u8 = 3;
const NEAR: u8 = 4;
/// Parts of an answer.
const COLUMNS: u8 = 1;
const GRID: u8 = 2;
const SAME: u8 = 4;
/// A packet is closed at this size. Small ones keep the game's own packets flowing in between.
const FULL: usize = 24 << 10;
const MOST_WANTS: usize = 4096;
const MOST_GIVEN: usize = 40_000;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub dim: u16,
    pub level: u8,
    pub x: i32,
    pub z: i32,
}

pub struct Dimension {
    pub name: String,
    pub low: i32,
    regions: PathBuf,
    files: PathBuf,
    generator: Option<Arc<Generator>>,
    /// Packed pieces of the levels above a region's.
    tops: Mutex<Tops>,
    /// When each region file was changed, as of the last look.
    known: Mutex<HashMap<(i32, i32), (SystemTime, Option<Instant>)>>,
}

#[derive(Default)]
struct Tops {
    pieces: HashMap<(u8, i32, i32), Vec<u8>>,
}

struct Player {
    /// The fewest chunks to ask for, as it was told.
    told: Told,
    /// What the server calls the way to them. Only a call about one of their packets may ask for it.
    connection: u64,
    since: Instant,
    /// Block coordinates and dimension, as of the last look.
    place: Option<(u16, i32, i32)>,
    /// Nobody has looked since the client asked last. After a jump the place is still the old one.
    stale: bool,
    wants: VecDeque<(Key, u32)>,
    out: VecDeque<Vec<u8>>,
    waiting: usize,
    /// Names the client knows.
    names: usize,
    /// What the client has or is about to have: the stamp, and when it was handed over.
    given: HashMap<Key, (u32, u64)>,
    /// Bytes that may go out now.
    may: f64,
}

#[derive(Default)]
pub struct Stats {
    pub chunks: AtomicU64,
    pub answers: AtomicU64,
    pub bytes: AtomicU64,
    /// Nanoseconds the threads have worked.
    pub busy: AtomicU64,
    pub left: AtomicUsize,
}

/// The grids that were asked for lately. When there are too many, those nobody has asked for since the last time go.
#[derive(Default)]
struct Grids {
    new: HashMap<Key, Box<[u8]>>,
    old: HashMap<Key, Box<[u8]>>,
}

/// Twice as many at most, about 200 bytes each.
const GRIDS: usize = 40_000;

impl Grids {
    fn get(&mut self, k: &Key) -> Option<Vec<u8>> {
        if let Some(g) = self.new.get(k) {
            return Some(g.to_vec());
        }
        let g = self.old.remove(k)?;
        self.put(*k, &g);
        Some(g.into_vec())
    }

    fn put(&mut self, k: Key, g: &[u8]) {
        if self.new.len() >= GRIDS {
            self.old = std::mem::take(&mut self.new);
        }
        self.new.insert(k, g.into());
    }
}

pub struct Engine {
    sight: Sight,
    /// Somebody with a client that is too old has been here.
    old: AtomicBool,
    grids: Mutex<Grids>,
    pub config: Config,
    pub names: Names,
    pub dimensions: Vec<Dimension>,
    pub stats: Stats,
    id: u64,
    players: Mutex<HashMap<u64, Player>>,
    /// Regions whose files are to be read, the front one first.
    regions: Mutex<VecDeque<(u16, i32, i32)>>,
    working: Mutex<HashSet<(u16, i32, i32)>>,
    wake: Condvar,
    stop: AtomicBool,
    log: Mutex<Vec<(u32, String)>>,
    started: Instant,
}

thread_local! {
    static GROUNDS: RefCell<HashMap<u16, Ground>> = RefCell::new(HashMap::new());
}

/// Lets a thread work only a part of the time.
struct Pace {
    share: f64,
    since: Instant,
}

impl Pace {
    fn rest(&mut self, e: &Engine) {
        let busy = self.since.elapsed();
        if busy < Duration::from_millis(4) {
            return;
        }
        e.stats.busy.fetch_add(busy.as_nanos() as u64, Relaxed);
        if self.share < 0.99 {
            std::thread::sleep(busy.mul_f64(1.0 / self.share - 1.0).min(Duration::from_millis(500)));
        }
        self.since = Instant::now();
    }
}

impl Engine {
    /// `worlds`: name and lowest block of every dimension. `keep`: the plugin's folder beside the world.
    pub fn new(config: Config, server: &Path, world: &Path, keep: &Path, worlds: &[(String, i32)]) -> Arc<Engine> {
        let mut log = Vec::new();
        let opened = World::open(world);
        let folder = keep.join("land").join(world.file_name().and_then(|n| n.to_str()).unwrap_or("world"));
        let _ = fs::create_dir_all(&folder);
        let id = identity(&folder, opened.as_ref(), config.buildings);
        let names = Names::default();
        if !names.keep(folder.join("names.txt")) {
            forget(&folder);
        }
        let computed = config.show != Show::Generated || !config.buildings;
        let data = opened.as_ref().filter(|_| computed).map(|w| w.data(server));
        let mut dimensions = Vec::new();
        for (name, low) in worlds {
            // Below a ceiling there is no horizon.
            if name == "minecraft:the_nether" {
                continue;
            }
            let regions = match &opened {
                Some(w) => w.regions(name),
                None => continue,
            };
            let generator = data.as_ref().and_then(|d| opened.as_ref()?.generator(name, d)).map(Arc::new);
            if computed && generator.is_none() && name != "minecraft:the_end" {
                log.push((3, format!("The land of {name} cannot be computed here, players see only what was generated.")));
            }
            let files = folder.join(name.replace([':', '/'], "_"));
            dimensions.push(Dimension { name: name.clone(), low: *low, tops: Mutex::default(), regions, files, generator, known: Mutex::default() });
        }
        if opened.is_none() {
            log.push((3, format!("The world in {} cannot be read, so there is no Distant Land.", world.display())));
        }
        Arc::new(Engine {
            grids: Mutex::default(),
            sight: Sight::read(&fs::read_to_string(server.join("server.properties")).unwrap_or_default()),
            old: AtomicBool::new(false),
            config,
            names,
            dimensions,
            stats: Stats::default(),
            id,
            players: Mutex::default(),
            regions: Mutex::default(),
            working: Mutex::default(),
            wake: Condvar::new(),
            stop: AtomicBool::new(false),
            log: Mutex::new(log),
            started: Instant::now(),
        })
    }

    pub fn start(self: &Arc<Self>) -> Vec<std::thread::JoinHandle<()>> {
        if self.config.show == Show::Off || self.dimensions.is_empty() {
            return Vec::new();
        }
        let (threads, share) = self.config.threads();
        (0..threads)
            .map(|i| {
                let e = self.clone();
                std::thread::Builder::new().name(format!("Antimatter land {}", i + 1)).spawn(move || e.work(i, share)).expect("no thread for Distant Land")
            })
            .collect()
    }

    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
        self.wake.notify_all();
    }

    pub fn stopping(&self) -> bool {
        self.stop.load(Relaxed)
    }

    pub fn say(&self, level: u32, text: String) {
        let mut l = self.log.lock().unwrap();
        if l.len() < 50 {
            l.push((level, text));
        }
    }

    // ---- called by the server, and back again at once

    /// Lines for the server's log.
    pub fn lines(&self) -> Vec<(u32, String)> {
        self.log.try_lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default()
    }

    /// A packet of a player's client.
    pub fn packet(&self, player: u64, connection: u64, b: &[u8]) {
        if self.config.show == Show::Off {
            return;
        }
        let mut b = Bytes(b);
        let mut all = self.players.lock().unwrap();
        match b.u8() {
            Some(HELLO) => {
                if b.u8().unwrap_or(0) < VERSION {
                    if !self.old.swap(true, Relaxed) {
                        self.say(3, "A player has an Antimatter older than 0.5.9. It gets no land from this server until it is updated.".into());
                    }
                    return;
                }
                let mut p = Player { told: Told::default(), connection, since: Instant::now(), place: None, stale: true, wants: VecDeque::new(), out: VecDeque::new(), waiting: 0, names: 0, given: HashMap::new(), may: self.config.speed as f64 };
                p.send(self.hello());
                all.insert(player, p);
            }
            Some(WANT) => {
                let now = self.up();
                let Some(p) = all.get_mut(&player) else { return };
                p.wants.clear();
                p.stale = true;
                let (Some(dim), Some(n)) = (b.varint(), b.varint()) else { return };
                if dim as usize >= self.dimensions.len() {
                    return;
                }
                for _ in 0..(n as usize).min(MOST_WANTS) {
                    let (Some(level), Some(x), Some(z), Some(stamp)) = (b.u8(), b.signed(), b.signed(), b.u32()) else { break };
                    let k = Key { dim: dim as u16, level, x, z };
                    // What was just handed over is on its way.
                    if level <= TOP && p.given.get(&k).is_none_or(|g| now > g.1 + 3000) {
                        p.wants.push_back((k, stamp));
                    }
                }
                drop(all);
                self.wake.notify_one();
            }
            Some(STOP) => {
                all.remove(&player);
            }
            _ => {}
        }
    }

    fn hello(&self) -> Vec<u8> {
        let mut o = vec![HELLO, VERSION];
        o.extend(self.id.to_be_bytes());
        varint(&mut o, self.config.distance as u32);
        varint(&mut o, self.dimensions.len() as u32);
        for d in &self.dimensions {
            text(&mut o, &d.name);
            signed(&mut o, d.low);
            signed(&mut o, d.generator.as_ref().map_or(i32::MIN / 2, |g| g.sea));
        }
        o
    }

    /// Where everybody is. Who is not in the list has left.
    pub fn places(&self, now: &[Somebody]) {
        let Ok(mut all) = self.players.try_lock() else { return };
        all.retain(|id, p| match now.iter().find(|n| n.id == *id) {
            // Somebody who has just come is not in the list yet.
            None => p.since.elapsed().as_secs() < 10,
            Some(me) => {
                let dim = self.dimensions.iter().position(|d| d.name == me.world).map(|d| d as u16);
                if dim != p.place.map(|p| p.0) {
                    p.given.clear();
                }
                p.place = dim.map(|d| (d, me.x, me.z));
                // Ahead of the land: somebody may be about to come into sight.
                if let Some(least) = p.told.next(self.sight.least(me, now), Instant::now()) {
                    let mut m = vec![NEAR];
                    varint(&mut m, least as u32);
                    p.waiting += m.len();
                    p.out.push_front(m);
                }
                p.stale = false;
                true
            }
        });
    }

    /// Milliseconds since the start.
    pub fn up(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Packets that may go out in this tick, by player. `seconds`: since the last time.
    pub fn outgoing(&self, seconds: f64) -> Vec<(u64, u64, Vec<Vec<u8>>)> {
        let Ok(mut all) = self.players.try_lock() else { return Vec::new() };
        let speed = self.config.speed as f64;
        let mut out = Vec::new();
        for (id, p) in all.iter_mut() {
            p.may = (p.may + speed * seconds).min(speed / 4.0);
            let mut some = Vec::new();
            // Never more than a few at once: they share the way with the game's own packets.
            while p.may > 0.0 && some.len() < 4 {
                let Some(m) = p.out.pop_front() else { break };
                p.waiting -= m.len();
                p.may -= m.len() as f64;
                self.stats.bytes.fetch_add(m.len() as u64, Relaxed);
                some.push(m);
            }
            if !some.is_empty() {
                out.push((*id, p.connection, some));
            }
        }
        drop(all);
        if !out.is_empty() {
            self.wake.notify_one();
        }
        out
    }

    /// Something did not reach a player. The client asks again when it is there again.
    pub fn lost(&self, player: u64) {
        self.players.lock().unwrap().remove(&player);
    }

    pub fn status(&self) -> String {
        let s = &self.stats;
        let players = self.players.lock().unwrap().len();
        let up = self.started.elapsed().as_secs_f64().max(1.0);
        format!(
            "Antimatter Server {}: land \"{}\", {} blocks far. {} with Antimatter now. {} chunks read, {} region files to go, {} pieces sent, {:.1} MB. {:.1} % of one processor core on average.",
            env!("CARGO_PKG_VERSION"),
            format!("{:?}", self.config.show).to_lowercase(),
            self.config.distance,
            if players == 1 { "1 player".into() } else { format!("{players} players") },
            s.chunks.load(Relaxed),
            s.left.load(Relaxed),
            s.answers.load(Relaxed),
            s.bytes.load(Relaxed) as f64 / 1e6,
            s.busy.load(Relaxed) as f64 / 1e7 / up
        )
    }

    // ---- the threads

    fn work(&self, index: usize, share: f64) {
        calm();
        let mut pace = Pace { share, since: Instant::now() };
        let mut looked = None::<Instant>;
        if index == 0 {
            self.rise(&mut pace);
        }
        while !self.stopping() {
            if index == 0 && looked.is_none_or(|l| l.elapsed() > Duration::from_secs(10)) {
                self.look(&mut pace);
                looked = Some(Instant::now());
            }
            // One of them never reads regions while players wait.
            let did = self.answer() || self.region(&mut pace);
            pace.rest(self);
            if !did {
                let r = self.regions.lock().unwrap();
                let _ = self.wake.wait_timeout(r, Duration::from_millis(if self.players_here() { 25 } else { 250 }));
                pace.since = Instant::now();
            }
        }
    }

    fn players_here(&self) -> bool {
        self.players.try_lock().is_ok_and(|p| !p.is_empty())
    }

    /// Makes the levels above the regions from the land that was made earlier. They are kept nowhere: a file of their own could be behind the others.
    fn rise(&self, pace: &mut Pace) {
        for (i, d) in self.dimensions.iter().enumerate() {
            let Ok(all) = fs::read_dir(&d.files) else { continue };
            for (x, z) in all.flatten().filter_map(|e| tile::name(e.file_name().to_str()?)) {
                let whole = File::open(tile::path(&d.files, x, z)).ok().and_then(|mut f| tile::Head::read(&mut f)?.piece(&mut f, tile::LEVELS - 1, 0, 0));
                if let Some(whole) = whole.filter(|w| !w.is_empty()) {
                    let keys = self.lift(i as u16, x, z, &whole);
                    self.again(&keys);
                }
                pace.rest(self);
                if self.stopping() {
                    return;
                }
            }
        }
    }

    /// Finds the region files that were changed since the last look.
    fn look(&self, pace: &mut Pace) {
        if self.config.show == Show::Computed {
            return;
        }
        for (i, d) in self.dimensions.iter().enumerate() {
            let Ok(all) = fs::read_dir(&d.regions) else { continue };
            let mut found = Vec::new();
            for e in all.flatten() {
                let Some(at) = e.file_name().to_str().and_then(region::name) else { continue };
                let Some(time) = e.metadata().ok().and_then(|m| m.modified().ok()) else { continue };
                // Still being written: it is there the next time as well.
                if time.elapsed().is_ok_and(|t| t < Duration::from_secs(3)) {
                    continue;
                }
                let mut known = d.known.lock().unwrap();
                if known.get(&at).is_none_or(|k| k.0 != time || k.1.is_some_and(|due| due <= Instant::now())) {
                    known.insert(at, (time, None));
                    found.push(at);
                }
                drop(known);
                pace.rest(self);
            }
            // The middle of the world first.
            found.sort_by_key(|&(x, z)| (x as i64).pow(2) + (z as i64).pow(2));
            let mut r = self.regions.lock().unwrap();
            for (x, z) in found {
                let job = (i as u16, x, z);
                if !r.contains(&job) {
                    r.push_back(job);
                }
            }
            self.stats.left.store(r.len(), Relaxed);
        }
        self.wake.notify_all();
    }

    /// Reads what is new in one region.
    fn region(&self, pace: &mut Pace) -> bool {
        let job = {
            let mut r = self.regions.lock().unwrap();
            let mut w = self.working.lock().unwrap();
            let Some(i) = r.iter().position(|j| !w.contains(j)) else { return false };
            let job = r.remove(i).unwrap();
            w.insert(job);
            self.stats.left.store(r.len(), Relaxed);
            job
        };
        let (dim, x, z) = job;
        let d = &self.dimensions[dim as usize];
        let change = tile::refresh(&d.regions, &d.files, x, z, &self.names, self.config.buildings, || {
            // Whoever waits for an answer does not wait for a whole region.
            if self.players_here() {
                self.answer();
            }
            pace.rest(self);
            !self.stopping()
        });
        self.working.lock().unwrap().remove(&job);
        // A file that could not be read is looked at again the next time.
        if let Some(k) = d.known.lock().unwrap().get_mut(&(x, z)) {
            k.1 = change.as_ref().map_or(Some(0), |c| c.again).map(|s| Instant::now() + Duration::from_secs(s as u64));
        }
        if let Some(c) = change {
            self.stats.chunks.fetch_add(c.chunks as u64, Relaxed);
            let mut keys: Vec<Key> = c.pieces.iter().map(|&(l, px, pz)| Key { dim, level: l as u8, x: x * (16 >> l) + px as i32, z: z * (16 >> l) + pz as i32 }).collect();
            if let Some(whole) = c.whole {
                keys.extend(self.lift(dim, x, z, &whole));
            }
            self.again(&keys);
        }
        true
    }

    /// Carries a region's coarsest piece up to the levels above it.
    fn lift(&self, dim: u16, x: i32, z: i32, whole: &[u8]) -> Vec<Key> {
        let Some(mut fine) = pack::unpack(whole) else { return Vec::new() };
        let mut keys = Vec::new();
        let mut t = self.dimensions[dim as usize].tops.lock().unwrap();
        let (mut x, mut z) = (x, z);
        for level in tile::LEVELS as u8..=TOP {
            let quarter = ((z & 1) * 2 + (x & 1)) as usize;
            (x, z) = (x >> 1, z >> 1);
            let mut piece = t.pieces.get(&(level, x, z)).and_then(|b| pack::unpack(b)).unwrap_or_default();
            let before = piece.clone();
            piece.lift(quarter, &fine);
            if piece == before {
                break;
            }
            t.pieces.insert((level, x, z), pack::pack(&piece));
            keys.push(Key { dim, level, x, z });
            fine = piece;
        }
        keys
    }

    /// Whoever has one of these pieces gets the new one.
    fn again(&self, keys: &[Key]) {
        if keys.is_empty() {
            return;
        }
        let mut all = self.players.lock().unwrap();
        for p in all.values_mut() {
            let theirs: Vec<(Key, u32)> = keys.iter().filter_map(|k| Some((*k, p.given.get(k)?.0))).collect();
            if theirs.is_empty() {
                continue;
            }
            // The thread of the network waits for this lock, so nothing is searched for in the long list.
            let asked: HashSet<Key> = p.wants.iter().map(|w| w.0).collect();
            let room = MOST_WANTS.saturating_sub(p.wants.len());
            p.wants.extend(theirs.into_iter().filter(|w| !asked.contains(&w.0)).take(room));
        }
    }

    /// Answers some pieces of one player. False when nobody waits, or everybody has enough on the way.
    fn answer(&self) -> bool {
        let most = self.config.speed / 2;
        let (id, wants, place) = {
            let mut all = self.players.lock().unwrap();
            // The one who has the least on the way.
            let Some((id, p)) = all.iter_mut().filter(|(_, p)| {
                // Right after a jump the client is ahead of what is known here. Then its question waits for the next look.
                p.waiting < most && p.wants.front().is_some_and(|w| p.place.is_some_and(|at| !p.stale || at.0 == w.0.dim && self.near(&w.0, at)))
            }).min_by_key(|(_, p)| p.waiting) else { return false };
            let n = p.wants.len().min(24);
            (*id, p.wants.drain(..n).collect::<Vec<_>>(), p.place.unwrap())
        };
        let (mut message, mut given) = (vec![PIECES], Vec::new());
        for (k, has) in wants {
            if k.dim != place.0 || !self.near(&k, place) {
                continue;
            }
            let (columns, grid) = self.piece(&k);
            // Grid and columns are two halves of one answer.
            let stamp = pack::stamp(&columns) ^ pack::stamp(&grid).rotate_left(16);
            varint(&mut message, k.dim as u32);
            message.push(k.level);
            signed(&mut message, k.x);
            signed(&mut message, k.z);
            message.extend(stamp.to_be_bytes());
            if stamp == has && stamp != 0 {
                message.push(SAME);
            } else {
                message.push(if columns.is_empty() { 0 } else { COLUMNS } | if grid.is_empty() { 0 } else { GRID });
                for part in [&columns, &grid] {
                    if !part.is_empty() {
                        varint(&mut message, part.len() as u32);
                        message.extend_from_slice(part);
                    }
                }
            }
            given.push((k, stamp));
            if message.len() >= FULL {
                self.hand(id, std::mem::replace(&mut message, vec![PIECES]), std::mem::take(&mut given));
            }
        }
        if !given.is_empty() {
            self.hand(id, message, given);
        }
        true
    }

    fn hand(&self, id: u64, message: Vec<u8>, given: Vec<(Key, u32)>) {
        self.stats.answers.fetch_add(given.len() as u64, Relaxed);
        let now = self.up();
        let mut all = self.players.lock().unwrap();
        let Some(p) = all.get_mut(&id) else { return };
        // The names come before the pieces that use them.
        let new = self.names.since(p.names);
        if !new.is_empty() {
            for (i, some) in new.chunks(2000).enumerate() {
                let mut o = vec![NAMES];
                varint(&mut o, (p.names + i * 2000) as u32);
                varint(&mut o, some.len() as u32);
                some.iter().for_each(|n| text(&mut o, n));
                p.send(o);
            }
            p.names += new.len();
        }
        if p.given.len() > MOST_GIVEN {
            p.given.clear();
        }
        p.given.extend(given.into_iter().map(|(k, stamp)| (k, (stamp, now))));
        p.send(message);
    }

    /// Nobody gets land that is further away than the owner wants it to be seen.
    fn near(&self, k: &Key, (_, x, z): (u16, i32, i32)) -> bool {
        let wide = 32i64 << k.level;
        let out = |at: i32, p: i32| (p as i64 * wide - at as i64).max(at as i64 - (p as i64 + 1) * wide).max(0);
        let (dx, dz) = (out(x, k.x), out(z, k.z));
        let most = self.config.distance as i64 + 512;
        dx * dx + dz * dz <= most * most
    }

    /// Columns of what was generated, and a grid of what was not.
    fn piece(&self, k: &Key) -> (Vec<u8>, Vec<u8>) {
        let d = &self.dimensions[k.dim as usize];
        let columns = if self.config.show == Show::Computed {
            Vec::new()
        } else if (k.level as usize) < tile::LEVELS {
            let side = 16 >> k.level;
            let (rx, rz) = (k.x.div_euclid(side), k.z.div_euclid(side));
            File::open(tile::path(&d.files, rx, rz))
                .ok()
                .and_then(|mut f| tile::Head::read(&mut f)?.piece(&mut f, k.level as usize, k.x.rem_euclid(side) as usize, k.z.rem_euclid(side) as usize))
                .unwrap_or_default()
        } else {
            d.tops.lock().unwrap().pieces.get(&(k.level, k.x, k.z)).cloned().unwrap_or_default()
        };
        let whole = !columns.is_empty() && pack::unpack(&columns).is_some_and(|p: Piece| p.0.iter().all(|c| c.kind != UNKNOWN));
        // Where only generated land is shown, computed land still stands in for what is left out. It looks the same where nothing is left out: a region
        // is filled up to its edges.
        let filled = self.config.show != Show::Generated || !self.config.buildings && self.generated(k);
        (columns, if whole || !filled { Vec::new() } else { self.grid(k) })
    }

    /// Something was generated in one of the region files the piece lies in.
    fn generated(&self, k: &Key) -> bool {
        let wide = 32i64 << k.level;
        let at = |p: i32| ((p as i64 * wide).div_euclid(512) as i32, ((p as i64 + 1) * wide - 1).div_euclid(512) as i32);
        let ((x0, x1), (z0, z1)) = (at(k.x), at(k.z));
        let known = self.dimensions[k.dim as usize].known.lock().unwrap();
        if x0 == x1 && z0 == z1 { known.contains_key(&(x0, z0)) } else { known.keys().any(|&(x, z)| (x0..=x1).contains(&x) && (z0..=z1).contains(&z)) }
    }

    /// Computed land never changes, and players who stand together ask for the same.
    fn grid(&self, k: &Key) -> Vec<u8> {
        if let Some(g) = self.grids.lock().unwrap().get(k) {
            return g;
        }
        let g = self.compute(k);
        self.grids.lock().unwrap().put(*k, &g);
        g
    }

    fn compute(&self, k: &Key) -> Vec<u8> {
        let Some(g) = &self.dimensions[k.dim as usize].generator else { return Vec::new() };
        GROUNDS.with_borrow_mut(|all| {
            let ground = all.entry(k.dim).or_insert_with(|| Ground::new(g.clone()));
            let cell = 1i32 << k.level;
            // A point for every other column, and none closer than the game's own cells: the client puts slopes between them.
            let (step, n) = ((2 * cell).max(4), 32 * cell / (2 * cell).max(4) + 1);
            let (x0, z0) = (k.x * 32 * cell, k.z * 32 * cell);
            let mut raw = vec![step.trailing_zeros() as u8, n as u8];
            let (mut last, mut biomes, mut places) = (0, Vec::<u16>::new(), Vec::new());
            for z in 0..n {
                for x in 0..n {
                    let (bx, bz) = (x0 + x * step, z0 + z * step);
                    // Half the height: steps of two blocks.
                    let h = ground.height(bx, bz).map_or(-1024, |h| (h + 1).div_euclid(2));
                    signed(&mut raw, h - last);
                    last = h;
                    let b = self.names.id(&format!("minecraft:{}", ground.biome(bx, bz)));
                    places.push(biomes.iter().position(|v| *v == b).unwrap_or_else(|| {
                        biomes.push(b);
                        biomes.len() - 1
                    }) as u8);
                }
            }
            raw.push(biomes.len() as u8);
            biomes.iter().for_each(|&b| varint(&mut raw, b as u32));
            raw.extend(places);
            pack::deflate(&raw)
        })
    }
}

impl Player {
    fn send(&mut self, m: Vec<u8>) {
        self.waiting += m.len();
        self.out.push_back(m);
    }
}

fn text(o: &mut Vec<u8>, s: &str) {
    varint(o, s.len() as u32);
    o.extend_from_slice(s.as_bytes());
}

/// Complete, or the old one stays.
pub fn put(file: &Path, b: &[u8]) -> std::io::Result<()> {
    fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
    let new = file.with_extension("new");
    File::create(&new)?.write_all(b)?;
    fs::rename(new, file)
}

/// Throws away all land that was made.
fn forget(folder: &Path) {
    if let Ok(all) = fs::read_dir(folder) {
        all.flatten().filter(|e| e.path().is_dir()).for_each(|e| {
            let _ = fs::remove_dir_all(e.path());
        });
    }
}

/// A number that belongs to this world: clients keep its land under it. With another seed, or other rules about buildings, it is another world.
fn identity(folder: &Path, world: Option<&World>, buildings: bool) -> u64 {
    // Nobody must keep buildings that are not to be seen any more, neither the files here nor the clients.
    let mark = world.map_or(0, World::mark) ^ (people::RULES * 2 + buildings as u64) << 40;
    let file = folder.join("id.txt");
    if let Some((id, m)) = fs::read_to_string(&file).ok().and_then(|t| t.trim().split_once(' ').and_then(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?)))) {
        // The mark is mixed with the number, so it says nothing by itself.
        if m == mark ^ id.rotate_left(29).wrapping_mul(0x9E37_79B9_7F4A_7C15) {
            return id;
        }
        // The world was made anew: its old land is of no use to anybody.
        forget(folder);
    }
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    let id = h.finish();
    let _ = put(&file, format!("{id} {}\n", mark ^ id.rotate_left(29).wrapping_mul(0x9E37_79B9_7F4A_7C15)).as_bytes());
    id
}

/// The threads of the server go first.
#[cfg(unix)]
fn calm() {
    extern "C" {
        fn nice(by: i32) -> i32;
    }
    #[cfg(target_os = "linux")]
    unsafe {
        nice(10);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = nice as unsafe extern "C" fn(i32) -> i32; // there it would slow down the whole server
}

#[cfg(windows)]
fn calm() {
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn SetThreadPriority(thread: isize, priority: i32) -> i32;
    }
    unsafe {
        SetThreadPriority(GetCurrentThread(), -1);
    }
}
