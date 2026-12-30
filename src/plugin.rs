//! The border to Calcite: its host table, and the three functions it calls. Nothing here takes long: packets are put on a list, and once a
//! tick what is ready goes out.
//!
//! Calcite ends a call that takes too long in the middle of a host function, and whatever was locked then stays locked for good. So no host
//! function is ever called while something is locked, and a tick ends by itself long before the server would end it.

use crate::config::{Config, Show, DEFAULT};
use crate::engine::Engine;
use crate::sight::Somebody;
use crate::table as f;
use std::ffi::c_void;
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

const CHANNEL: &str = "antimatter:land";
const PLAY: u32 = 1 << 4;
const COMMAND: u32 = 1;
const TASK: u32 = 2;
const MESSAGE: u32 = 3;
/// In a network call: the connection it is for.
const CURRENT: u64 = 0x0900_0000_0000_0000;
const TICK: u32 = 1;
const FAILED: i32 = -1;

#[repr(C)]
struct Table {
    major: u32,
    minor: u32,
    size: u32,
    count: u32,
    features: u64,
    host: *mut c_void,
}

static TABLE: AtomicPtr<Table> = AtomicPtr::new(std::ptr::null_mut());
/// Set once the world's files are read. Only locked to copy the pointer.
static ENGINE: Mutex<Option<Arc<Engine>>> = Mutex::new(None);
static THREADS: Mutex<Vec<std::thread::JoinHandle<()>>> = Mutex::new(Vec::new());
static CONFIG: Mutex<Option<Config>> = Mutex::new(None);
static COMMAND_HANDLE: AtomicU64 = AtomicU64::new(0);
static TICKS: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);

fn engine() -> Option<Arc<Engine>> {
    ENGINE.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// A call's token. It is only good while the call runs.
#[derive(Clone, Copy)]
struct Host(u64);

type R = Result<i32, i32>;

macro_rules! call {
    ($self:ident, $slot:expr, ($($t:ty),*), $($a:expr),*) => {
        match slot($slot) {
            // SAFETY: the table is Calcite's own, `slot` has checked that the function is in it, and the types are those of calcite_v1.h.
            Some((f, host)) => status(unsafe { std::mem::transmute::<*const c_void, unsafe extern "C" fn(*mut c_void, u64, $($t),*) -> i32>(f)(host, $self.0, $($a),*) }),
            None => Err(-4),
        }
    };
}

fn status(v: i32) -> R {
    if v < 0 { Err(v) } else { Ok(v) }
}

fn slot(i: usize) -> Option<(*const c_void, *mut c_void)> {
    let t = TABLE.load(SeqCst);
    if t.is_null() {
        return None;
    }
    // SAFETY: Calcite keeps the table as long as the plugin is loaded. How far it goes is asked first.
    unsafe {
        let head = std::mem::size_of::<Table>();
        if i >= (*t).count as usize || ((*t).size as usize) < head + (i + 1) * 8 {
            return None;
        }
        let f = *(t as *const u8).add(head + i * 8).cast::<*const c_void>();
        (!f.is_null()).then_some((f, (*t).host))
    }
}

impl Host {
    /// Runs a function that writes bytes. If they are more than expected the server keeps them until they are fetched.
    fn bytes(self, first: usize, run: impl FnOnce(*mut u8, usize) -> R) -> Result<Vec<u8>, i32> {
        let mut b = vec![0u8; first];
        let n = run(b.as_mut_ptr(), b.len())? as usize;
        if n > b.len() {
            b.resize(n, 0);
            call!(self, f::TAKE_RESULT, (*mut u8, usize), b.as_mut_ptr(), b.len())?;
        }
        b.truncate(n);
        Ok(b)
    }

    fn log(self, level: u32, text: &str) {
        let _ = call!(self, f::LOG, (u32, *const u8, usize), level, text.as_ptr(), text.len());
    }

    fn input(self, len: usize) -> Result<Vec<u8>, i32> {
        self.bytes(len, |p, n| call!(self, f::INVOCATION_INPUT, (*mut u8, usize), p, n))
    }

    fn text(self, function: usize) -> Result<String, i32> {
        self.bytes(4096, |p, n| call!(self, function, (*mut u8, usize), p, n)).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    fn world_name(self, world: u64) -> Result<String, i32> {
        self.bytes(256, |p, n| call!(self, f::WORLD_NAME, (u64, *mut u8, usize), world, p, n)).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// Handle, lowest block and height of every loaded world.
    fn worlds(self) -> Result<Vec<(u64, i32, i32)>, i32> {
        let b = self.bytes(1024, |p, n| call!(self, f::SERVER_WORLDS, (*mut u8, usize), p, n))?;
        Ok(b.chunks_exact(16).map(|r| (u64_at(r, 0), i32_at(r, 8), i32_at(r, 12))).collect())
    }

    /// Handle, world and block coordinates of everybody.
    /// Everybody on the server: handle, world, place, and whether they only watch.
    fn players(self) -> Result<Vec<(u64, u64, i32, i32, bool)>, i32> {
        let b = self.bytes(88 * 64, |p, n| call!(self, f::SERVER_PLAYERS, (*mut u8, usize), p, n))?;
        Ok(b.chunks_exact(88).map(|r| (u64_at(r, 0), u64_at(r, 8), f64_at(r, 32) as i32, f64_at(r, 48) as i32, i32_at(r, 56) == 3)).collect())
    }

    fn reply(self, text: &str) {
        // A text component is a compound with the words in it.
        let mut t = vec![10, 8, 0, 4];
        t.extend(b"text");
        t.extend((text.len() as u16).to_be_bytes());
        t.extend(text.as_bytes());
        t.push(0);
        let sent = call!(self, f::COMMAND_REPLY, (*const u8, usize, u32), t.as_ptr(), t.len(), 0);
        if let Err(e) = sent {
            // Then at least the log has it.
            self.log(2, &format!("{text} (status {e})"));
        }
    }

    fn load(self) -> Result<(), String> {
        let at = |what: &'static str| move |code: i32| format!("{what} failed with status {code}");
        let _ = call!(self, f::CONFIG_WRITE_DEFAULT, (*const u8, usize), DEFAULT.as_ptr(), DEFAULT.len());
        let (config, wrong) = Config::parse(&self.text(f::CONFIG_READ).unwrap_or_default());
        wrong.iter().for_each(|w| self.log(3, w));
        call!(self, f::CHANNEL_REGISTER, (*const u8, usize, u32), CHANNEL.as_ptr(), CHANNEL.len(), PLAY).map_err(at("channel_register"))?;
        let _ = call!(self, f::PERMISSION_REGISTER, (*const u8, usize, u32), NODE.as_ptr(), NODE.len(), 2);
        let spec = command();
        let mut handle = 0u64;
        if let Err(e) = call!(self, f::COMMAND_REGISTER, (*const u8, usize, *mut u64), spec.as_ptr(), spec.len(), &mut handle) {
            self.log(3, &format!("The command /antimatter is not there: status {e}"));
        }
        let mut task = 0u64;
        call!(self, f::TASK_SCHEDULE, (u32, u64, u32, u32, u32, *const u8, usize, *mut u64), 0, 0, 1, 1, TICK, std::ptr::null(), 0, &mut task).map_err(at("task_schedule"))?;
        COMMAND_HANDLE.store(handle, SeqCst);
        *CONFIG.lock().unwrap_or_else(|p| p.into_inner()) = Some(config);
        Ok(())
    }

    /// The worlds are there from the first tick on, not while plugins load. Reading their files takes a while, so that has a thread of its own.
    fn begin(self) -> Option<()> {
        let level = self.text(f::SERVER_LEVEL_NAME).unwrap_or_else(|_| "world".into());
        let server = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let world = server.join(&level);
        let keep = world.parent().unwrap_or(Path::new(".")).join("plugins-data").join("antimatter-server");
        let worlds: Vec<(String, i32)> = self.worlds().ok()?.into_iter().filter_map(|(w, low, _)| Some((self.world_name(w).ok()?, low))).collect();
        let config = CONFIG.lock().unwrap_or_else(|p| p.into_inner()).take()?;
        let start = std::thread::Builder::new().name("Antimatter start".into()).spawn(move || {
            let old = std::env::current_exe().ok().and_then(|f| std::fs::File::open(f).ok()).and_then(|f| too_old(f).ok().flatten());
            let e = Engine::new(if old.is_some() { Config { show: Show::Off, ..config } } else { config }, &server, &world, &keep, &worlds);
            let threads = e.start();
            match old {
                Some(v) => e.say(4, format!("This is Calcite {v}, which can crash with plugins written in Rust or C, such as this one. Update to 1.0.2 or newer. Until then there is no Distant Land.")),
                None => e.say(2, format!("Distant Land for Antimatter clients: {} dimensions, {} threads of its own.", e.dimensions.len(), threads.len())),
            }
            THREADS.lock().unwrap().extend(threads);
            *ENGINE.lock().unwrap() = Some(e);
        });
        THREADS.lock().unwrap_or_else(|p| p.into_inner()).push(start.ok()?);
        Some(())
    }

    fn tick(self, e: &Engine) {
        let n = TICKS.fetch_add(1, SeqCst);
        if n % 4 == 0 {
            if let (Ok(players), Ok(worlds)) = (self.players(), self.worlds()) {
                let names: Vec<(u64, String)> = worlds.iter().filter_map(|w| Some((w.0, self.world_name(w.0).ok()?))).collect();
                let all: Vec<Somebody> = players.iter().filter_map(|&(id, w, x, z, spectator)| Some(Somebody { id, world: names.iter().find(|n| n.0 == w)?.1.as_str(), x, z, spectator })).collect();
                e.places(&all);
            }
        }
        if n % 20 == 0 {
            e.lines().iter().for_each(|(l, t)| self.log(*l, t));
        }
        let now = e.up();
        let seconds = now.saturating_sub(LAST.swap(now, SeqCst)).min(1000) as f64 / 1000.0;
        for (player, connection, messages) in e.outgoing(seconds) {
            let mut ok = true;
            for m in &messages {
                ok = ok && call!(self, f::CUSTOM_PAYLOAD_SEND, (u64, *const u8, usize, *const u8, usize), connection, CHANNEL.as_ptr(), CHANNEL.len(), m.as_ptr(), m.len()).is_ok();
            }
            if !ok {
                e.lost(player);
            }
        }
    }
}

const NODE: &str = "antimatter.status";

fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

fn i32_at(b: &[u8], i: usize) -> i32 {
    i32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

fn f64_at(b: &[u8], i: usize) -> f64 {
    f64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

/// `/antimatter status`, as the server wants commands described.
fn command() -> Vec<u8> {
    fn named(o: &mut Vec<u8>, t: u8, name: &str) {
        o.push(t);
        text(o, name);
    }
    fn text(o: &mut Vec<u8>, s: &str) {
        o.extend((s.len() as u16).to_be_bytes());
        o.extend(s.as_bytes());
    }
    let mut o = Vec::new();
    o.push(10);
    named(&mut o, 9, "path");
    o.push(8);
    o.extend(2i32.to_be_bytes());
    text(&mut o, "antimatter");
    text(&mut o, "status");
    named(&mut o, 9, "args");
    o.push(0);
    o.extend(0i32.to_be_bytes());
    named(&mut o, 3, "optional_from");
    o.extend(0i32.to_be_bytes());
    named(&mut o, 8, "permission");
    text(&mut o, NODE);
    named(&mut o, 8, "scope");
    text(&mut o, "global");
    o.push(0);
    o
}

/// A mistake in here must never take the server with it.
fn safely(ctx: u64, run: impl FnOnce(Host) -> i32 + std::panic::UnwindSafe) -> i32 {
    catch_unwind(move || run(Host(ctx))).unwrap_or_else(|_| {
        Host(ctx).log(4, "Antimatter Server had an internal error. The server goes on, this one call was lost.");
        FAILED
    })
}

/// ABI 1.20, the first with everything in table.rs.
const ABI: u32 = 1 << 16 | 20;

#[no_mangle]
pub extern "C" fn calcite_v1_plugin_abi() -> u32 {
    ABI
}

#[no_mangle]
pub extern "C" fn calcite_v1_bind(table: *const c_void) -> u32 {
    let t = table as *mut Table;
    // SAFETY: Calcite hands over its table and keeps it.
    if t.is_null() || unsafe { (*t).major } != 1 {
        return 0;
    }
    TABLE.store(t, SeqCst);
    ABI
}

#[no_mangle]
pub extern "C" fn calcite_v1_on_load(ctx: u64) -> i32 {
    safely(ctx, |h| match h.load() {
        Ok(()) => 0,
        Err(e) => {
            h.log(4, &format!("Antimatter Server cannot start: {e}"));
            FAILED
        }
    })
}

/// The first two releases of Calcite freed what was not theirs when a native plugin was loaded; 1.0.2 has mended that. All of them have the same
/// version of the plugin interface, so the release's own name in the program has to tell them apart.
fn too_old(mut program: impl std::io::Read) -> std::io::Result<Option<&'static str>> {
    let (mut part, mut kept) = (vec![0u8; 1 << 20], 0);
    loop {
        let n = program.read(&mut part[kept..])?;
        if n == 0 {
            return Ok(None);
        }
        for (name, v) in [(b"\0v1.0.0\0", "1.0.0"), (b"\0v1.0.1\0", "1.0.1")] {
            if part[..kept + n].windows(name.len()).any(|w| w == name) {
                return Ok(Some(v));
            }
        }
        // The name may lie across two parts.
        let end = kept + n;
        let rest = end.min(7);
        part.copy_within(end - rest..end, 0);
        kept = rest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_that_crash_are_known() {
        for place in [0, 5, (1 << 20) - 4, (1 << 20) + 1, 3 << 20] {
            let mut b = vec![7u8; 4 << 20];
            b[place..place + 8].copy_from_slice(b"\0v1.0.1\0");
            assert_eq!(too_old(&b[..]).unwrap(), Some("1.0.1"), "at {place}");
        }
        assert_eq!(too_old(&b"\0v1.0.2\0 \0v1.0.10\0 v1.0.0"[..]).unwrap(), None);
    }
}

#[no_mangle]
pub extern "C" fn calcite_v1_on_unload(ctx: u64) -> i32 {
    safely(ctx, |_| {
        // The library goes away after this, so no thread may be left in it. The first one makes the others.
        let mut last = false;
        loop {
            if let Some(e) = engine() {
                e.stop();
            }
            let threads = std::mem::take(&mut *THREADS.lock().unwrap_or_else(|p| p.into_inner()));
            if threads.is_empty() && std::mem::replace(&mut last, true) {
                break;
            }
            threads.into_iter().for_each(|t| {
                let _ = t.join();
            });
        }
        *ENGINE.lock().unwrap_or_else(|p| p.into_inner()) = None;
        0
    })
}

#[no_mangle]
pub extern "C" fn calcite_v1_on_call(ctx: u64, kind: u32, target: u64, len: u32) -> i32 {
    safely(ctx, move |h| {
        match kind {
            TASK if target == TICK as u64 => match engine() {
                Some(e) => h.tick(&e),
                None => {
                    h.begin();
                }
            },
            MESSAGE => {
                let Some(e) = engine() else { return 0 };
                let (mut player, mut connection) = (0u64, 0u64);
                let found = call!(h, f::CONNECTION_PLAYER, (u64, *mut u64), CURRENT, &mut player).and_then(|_| call!(h, f::PLAYER_CONNECTION, (u64, *mut u64), player, &mut connection));
                let read = if len <= 1 << 16 { h.input(len as usize) } else { Err(FAILED) };
                match (found, read) {
                    (Ok(_), Ok(b)) => e.packet(player, connection, &b),
                    (found, read) => e.say(1, format!("A packet of {len} bytes was not read: player {found:?}, content {:?}", read.map(|b| b.len()))),
                }
            }
            COMMAND if target == COMMAND_HANDLE.load(SeqCst) => h.reply(&engine().map_or("Antimatter Server is starting.".into(), |e| e.status())),
            _ => {}
        }
        0
    })
}
