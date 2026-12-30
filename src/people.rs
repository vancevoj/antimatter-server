//! Where players have lived or built. On most servers it is nobody else's business where that is, so unless the owner wants it otherwise such
//! chunks are left out, and in their place the client gets the land as the formulas say it was. What somebody has seen themselves, their own
//! client keeps.

use crate::names::Names;
use crate::nbt::Chunk;
use crate::piece::{Column, GROUND, UNKNOWN, VOID};

/// One more whenever something changes below, or in the form of the files: then all land is made again, here and in the clients.
pub const RULES: u64 = 1;

/// So many ticks near a chunk, all players and visits together, and somebody has lived there. Whoever walks past leaves less than 1000.
pub const LIVED: i64 = 3 * 60 * 20;

/// A chunk that was saved in this many last seconds is not shown yet: its coming up would say where somebody is now.
pub const QUIET: u32 = 30 * 60;

/// Structures that lie below the ground, so they do not explain anything on top of it.
const BELOW: [&str; 6] = ["mineshaft", "mineshaft_mesa", "trial_chambers", "stronghold", "ancient_city", "buried_treasure"];

/// Somebody has lived here, or something lies on top that neither nature nor a structure of the game puts there.
pub fn been(c: &Chunk, top: &[Column; 256], names: &Names) -> bool {
    if c.inhabited >= LIVED {
        return true;
    }
    if c.structures.iter().any(|s| !BELOW.contains(&s.trim_start_matches("minecraft:"))) {
        return false;
    }
    let there = || top.iter().filter(|c| c.kind != UNKNOWN && c.kind != VOID);
    let lava = names.id("minecraft:lava");
    // Torches and lanterns do not count as ground, but their light does. Lava gives as much.
    there().any(|c| !names.natural(c.block)) || there().any(|c| c.kind == GROUND && c.light >= 13) && !there().any(|c| c.block == lava)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_base_a_village_and_a_walk() {
        let n = Names::default();
        let (grass, planks) = (n.id("minecraft:grass_block"), n.id("minecraft:oak_planks"));
        let chunk = |inhabited, structures| Chunk { x: 0, z: 0, sections: Vec::new(), inhabited, structures };
        let meadow = [Column { kind: GROUND, block: grass, top: 70, ground: 70, ..Default::default() }; 256];
        let mut hut = meadow;
        hut[100].block = planks;
        let mut torch = meadow;
        torch[7].light = 14;
        assert!(!been(&chunk(900, vec![]), &meadow, &n), "somebody walked past");
        assert!(been(&chunk(5000, vec![]), &meadow, &n), "somebody waits for trees to grow");
        assert!(been(&chunk(0, vec![]), &hut, &n));
        assert!(been(&chunk(0, vec!["minecraft:mineshaft"]), &hut, &n));
        assert!(been(&chunk(0, vec![]), &torch, &n));
        assert!(!been(&chunk(900, vec!["minecraft:village_plains"]), &hut, &n), "a village shows");
        assert!(been(&chunk(5000, vec!["minecraft:village_plains"]), &hut, &n), "unless somebody lives there");
    }
}
