//! How many chunks a client has to ask for so that its player sees every other player who would be in sight at the server's full distance.
//!
//! A client on a slow computer asks for fewer chunks than its player has set (docs/PROTOCOL.md, NEAR). But the game sends other players only as
//! far as chunks are asked for, and nobody may see less of the others because their computer is slow. So the client is told the fewest chunks it
//! may ask for. It is one number in steps of four, rounded up, and it only speaks of players the client would be told about anyway at the full
//! distance.
//!
//! Only players are seen from further than twelve chunks, and what they ride with them; boats, other mounts, the dragon and everything that is
//! shot ten chunks at most. End crystals and lightning reach sixteen: in the End nothing is reduced at all.

use std::time::{Duration, Instant};

/// The client never asks for fewer by itself.
pub const LEAST: i32 = 12;
/// Chunks to spare: two players who fly towards each other need a second for them, and by then the chunks are there.
const ROOM: i32 = 4;
const STEP: i32 = 4;
/// The number falls only after so long, so nobody at the edge makes chunks come and go.
const CALM: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sight {
    /// The server's view distance, in chunks.
    pub chunks: i32,
    /// How far players are sent at most, in blocks.
    blocks: i32,
}

/// Somebody on the server.
#[derive(Clone, Copy, Debug)]
pub struct Somebody<'a> {
    pub id: u64,
    pub world: &'a str,
    pub x: i32,
    pub z: i32,
    /// Only other spectators are told about them.
    pub spectator: bool,
}

impl Sight {
    /// From the text of server.properties. What is not in it is as the game has it.
    pub fn read(text: &str) -> Sight {
        let get = |key: &str| text.lines().filter_map(|l| l.trim().split_once('=')).find(|(k, _)| k.trim() == key).and_then(|(_, v)| v.trim().parse::<i32>().ok());
        let chunks = get("view-distance").unwrap_or(10).clamp(2, 32);
        let part = get("entity-broadcast-range-percentage").unwrap_or(100).clamp(10, 1000);
        Sight { chunks, blocks: (chunks * 16).min(512 * part / 100) }
    }

    pub fn least(&self, me: &Somebody, all: &[Somebody]) -> i32 {
        if self.chunks <= LEAST || me.world == "minecraft:the_end" {
            return self.chunks;
        }
        let far = (self.blocks + ROOM * 16) as i64;
        let furthest = all.iter().filter(|o| o.id != me.id && o.world == me.world && (me.spectator || !o.spectator)).map(|o| (o.x as i64 - me.x as i64).pow(2) + (o.z as i64 - me.z as i64).pow(2)).filter(|d| *d <= far * far).max();
        let Some(d) = furthest else { return LEAST };
        let chunks = ((d as f64).sqrt() / 16.0).ceil() as i32 + ROOM;
        ((chunks + STEP - 1) / STEP * STEP).clamp(LEAST, self.chunks)
    }
}

/// What a client was told, and since when it could be less.
#[derive(Default, Debug)]
pub struct Told {
    chunks: i32,
    less: Option<Instant>,
}

impl Told {
    /// The number to tell the client now, if it is another one. More at once, less after a while.
    pub fn next(&mut self, least: i32, now: Instant) -> Option<i32> {
        if least >= self.chunks {
            self.less = None;
            if least == self.chunks {
                return None;
            }
        } else if now.duration_since(*self.less.get_or_insert(now)) < CALM {
            return None;
        }
        self.less = None;
        self.chunks = least;
        Some(least)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OVER: &str = "minecraft:overworld";

    fn at(id: u64, chunks: f64) -> Somebody<'static> {
        Somebody { id, world: OVER, x: (chunks * 16.0) as i32, z: 0, spectator: false }
    }

    #[test]
    fn everybody_in_sight_stays_in_sight() {
        let s = Sight::read("view-distance=24\n");
        let me = at(1, 0.0);
        for (far, least) in [(3.0, 12), (8.0, 12), (9.0, 16), (14.0, 20), (16.0, 20), (17.0, 24), (20.0, 24), (24.0, 24), (27.9, 24), (28.5, 12), (400.0, 12)] {
            assert_eq!(s.least(&me, &[me, at(2, far)]), least, "{far} chunks away");
            // Whoever is in sight is within what the client asks for, with room to run.
            assert!(far > 24.0 || least as f64 >= (far + 3.0).min(24.0));
        }
        assert_eq!(s.least(&me, &[me]), 12, "alone");
        assert_eq!(s.least(&me, &[at(3, 2.0), at(2, 15.0), at(4, 5.0)]), 20, "the one furthest away counts");
        // In every direction the same.
        for i in 0..360 {
            let a = (i as f64).to_radians();
            let o = Somebody { x: (a.cos() * 240.0) as i32, z: (a.sin() * 240.0) as i32, ..at(2, 0.0) };
            assert_eq!(s.least(&me, &[o]), 20);
        }
    }

    #[test]
    fn it_says_nothing_the_client_would_not_be_told_anyway() {
        let s = Sight::read("view-distance=24");
        let (me, hidden) = (at(1, 0.0), Somebody { spectator: true, ..at(2, 18.0) });
        assert_eq!(s.least(&me, &[hidden]), 12, "spectators are not sent to players");
        assert_eq!(s.least(&Somebody { spectator: true, ..me }, &[hidden]), 24, "but to each other");
        assert_eq!(s.least(&me, &[Somebody { world: "minecraft:the_nether", ..at(2, 18.0) }]), 12);
        assert_eq!(s.least(&Somebody { world: "minecraft:the_end", ..me }, &[]), 24, "end crystals");
        // The owner lets players be seen only for 256 blocks.
        assert_eq!(Sight::read("entity-broadcast-range-percentage=50\nview-distance=24").least(&me, &[at(2, 21.0)]), 12);
    }

    #[test]
    fn small_servers_and_strange_files() {
        assert_eq!((Sight::read("").chunks, Sight::read(" view-distance = 13 ").chunks), (10, 13));
        assert_eq!(Sight::read("view-distance=10").least(&at(1, 0.0), &[]), 10);
        assert_eq!(Sight::read("view-distance=999").chunks, 32);
    }

    #[test]
    fn more_at_once_less_after_a_while() {
        let (mut t, a) = (Told::default(), Instant::now());
        let s = |n| a + Duration::from_secs(n);
        assert_eq!(t.next(12, s(0)), Some(12));
        assert_eq!(t.next(12, s(1)), None);
        assert_eq!(t.next(24, s(2)), Some(24));
        assert_eq!(t.next(16, s(3)), None);
        assert_eq!(t.next(24, s(9)), None, "back again, the time starts anew");
        assert_eq!(t.next(16, s(10)), None);
        assert_eq!(t.next(12, s(19)), None);
        assert_eq!(t.next(12, s(20)), Some(12));
    }
}
