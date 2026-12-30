//! `plugins/antimatter-server/config.toml`.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    All,
    Generated,
    Computed,
    Off,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub show: Show,
    /// What players have built is seen by everybody. Otherwise only by those who have been there.
    pub buildings: bool,
    /// Blocks around a player.
    pub distance: i32,
    /// Bytes a second for one player.
    pub speed: usize,
    /// Processor cores, also parts of one.
    pub cores: f64,
}

pub const DEFAULT: &str = r#"# Antimatter Server. Players who use Antimatter see the land far beyond the view distance. Players without it notice nothing.

# Which land they see:
#   "all"        land that was generated, and where nobody has been yet, land computed from the world's formulas.
#   "generated"  only land that was generated.
#   "computed"   only computed land. Says nothing about players at all.
#   "off"        none.
# With "all" and "computed", somebody with much effort can learn something about the seed.
land = "all"

# Who sees from far away what players have built:
#   "visited"  only who has been there, as they saw it last. Everybody else sees the land there as nature made it.
#   "all"      everybody, as it is now. For lobbies and creative servers: on a survival server this shows everybody's base.
# With "visited", land comes half an hour after the last player has left it. Somebody with a changed game can still find out which land was
# generated, and where something is left out. If that matters, take land = "computed".
buildings = "visited"

# How far they can see it, in blocks.
distance = 4096

# How many kilobytes a second one player gets at most.
speed = 512

# How many processor cores may be busy with it at most. 0.5 is half of one. The thread of the server is never used.
cores = 1.0
"#;

impl Default for Config {
    fn default() -> Self {
        Config { show: Show::All, buildings: false, distance: 4096, speed: 512 << 10, cores: 1.0 }
    }
}

impl Config {
    /// The second value says in words what could not be used.
    pub fn parse(text: &str) -> (Config, Vec<String>) {
        let (mut c, mut wrong) = (Config::default(), Vec::new());
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(['#', '[']) {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value) = (key.trim(), value.split('#').next().unwrap_or("").trim().trim_matches(['"', '\'']));
            let number = value.replace('_', "").parse::<f64>().ok().filter(|n| n.is_finite());
            let ok = match (key, number) {
                ("land", _) => match value.to_ascii_lowercase().as_str() {
                    "all" => Some(c.show = Show::All),
                    "generated" => Some(c.show = Show::Generated),
                    "computed" => Some(c.show = Show::Computed),
                    "off" | "false" => Some(c.show = Show::Off),
                    _ => None,
                },
                ("buildings", _) => match value.to_ascii_lowercase().as_str() {
                    "all" => Some(c.buildings = true),
                    "visited" => Some(c.buildings = false),
                    _ => None,
                },
                ("distance", Some(n)) => Some(c.distance = n.clamp(256.0, 65536.0) as i32),
                ("speed", Some(n)) => Some(c.speed = (n.clamp(16.0, 65536.0) * 1024.0) as usize),
                ("cores", Some(n)) => Some(c.cores = n.clamp(0.05, 16.0)),
                _ => None,
            };
            if ok.is_none() {
                wrong.push(format!("config.toml: \"{line}\" is not understood, the usual value counts instead"));
            }
        }
        (c, wrong)
    }

    /// So many threads, and the part of the time each may work.
    pub fn threads(&self) -> (usize, f64) {
        let n = self.cores.ceil().max(1.0);
        (n as usize, self.cores / n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_as_it_comes_and_as_people_change_it() {
        let (c, wrong) = Config::parse(DEFAULT);
        assert!(wrong.is_empty() && c.show == Show::All && !c.buildings && c.distance == 4096 && c.speed == 512 << 10 && c.cores == 1.0);
        let (c, wrong) = Config::parse("land = 'generated' # ours\nbuildings = \"all\"\ndistance=99999999\nspeed = x\ncores = 2.5\n");
        assert!(c.show == Show::Generated && c.buildings && c.distance == 65536 && c.speed == 512 << 10 && wrong.len() == 1);
        assert_eq!(c.threads(), (3, 2.5 / 3.0));
        assert!(!DEFAULT.contains(['\u{2013}', '\u{2014}']));
    }
}
