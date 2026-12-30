//! Which biome lies somewhere, from five numbers. This is my own short version of the rules everybody can read in the game's wiki: right for
//! most places, and from far away nobody sees the rest.

pub struct Climate {
    pub warm: f32,
    pub wet: f32,
    pub inland: f32,
    pub erosion: f32,
    pub ridges: f32,
}

fn step(v: f32, at: &[f32]) -> usize {
    at.iter().take_while(|a| v >= **a).count()
}

const MIDDLE: [[&str; 5]; 5] = [
    ["snowy_plains", "snowy_plains", "snowy_plains", "snowy_taiga", "taiga"],
    ["plains", "plains", "forest", "taiga", "old_growth_spruce_taiga"],
    ["flower_forest", "plains", "forest", "birch_forest", "dark_forest"],
    ["savanna", "savanna", "forest", "jungle", "jungle"],
    ["desert", "desert", "desert", "desert", "desert"],
];
/// Instead of the ones above where the ridges are positive. Empty: the same.
const OTHER: [[&str; 5]; 5] = [
    ["ice_spikes", "", "snowy_taiga", "", ""],
    ["dappled_forest", "", "", "", "old_growth_pine_taiga"],
    ["sunflower_plains", "", "", "old_growth_birch_forest", ""],
    ["", "", "plains", "sparse_jungle", "bamboo_jungle"],
    ["", "", "", "", ""],
];
const PLATEAU: [[&str; 5]; 5] = [
    ["snowy_plains", "snowy_plains", "snowy_plains", "snowy_taiga", "snowy_taiga"],
    ["meadow", "meadow", "forest", "taiga", "old_growth_spruce_taiga"],
    ["meadow", "meadow", "meadow", "meadow", "pale_garden"],
    ["savanna_plateau", "savanna_plateau", "forest", "forest", "jungle"],
    ["badlands", "badlands", "badlands", "wooded_badlands", "wooded_badlands"],
];
const OTHER_PLATEAU: [[&str; 5]; 5] = [
    ["ice_spikes", "", "", "", ""],
    ["cherry_grove", "", "meadow", "meadow", "old_growth_pine_taiga"],
    ["cherry_grove", "cherry_grove", "forest", "birch_forest", ""],
    ["", "", "", "", ""],
    ["eroded_badlands", "eroded_badlands", "", "", ""],
];

/// Which step of its scale each number is on: warm, wet, erosion, distance from the coast, height of the ridges, and their other side.
pub fn steps(c: &Climate) -> (usize, usize, usize, usize, usize, bool) {
    // Valleys, low, middle, high, peaks.
    let folded = 1.0 - 3.0 * (c.ridges.abs() - 2.0 / 3.0).abs();
    (
        step(c.warm, &[-0.45, -0.15, 0.2, 0.55]),
        step(c.wet, &[-0.35, -0.1, 0.1, 0.3]),
        step(c.erosion, &[-0.78, -0.375, -0.2225, 0.05, 0.45, 0.55]),
        step(c.inland, &[-0.11, 0.03, 0.3]),
        step(folded, &[-0.85, -0.2, 0.2, 0.7]),
        c.ridges >= 0.0,
    )
}

pub fn biome(c: &Climate) -> &'static str {
    // Near: coast, near, middle, far.
    let (t, h, e, near, pv, other) = steps(c);
    if c.inland < -1.05 {
        return "mushroom_fields";
    }
    if c.inland < -0.19 {
        let deep = c.inland < -0.455;
        return match (t, deep) {
            (0, false) => "frozen_ocean",
            (0, true) => "deep_frozen_ocean",
            (1, false) => "cold_ocean",
            (1, true) => "deep_cold_ocean",
            (2, false) => "ocean",
            (2, true) => "deep_ocean",
            (3, false) => "lukewarm_ocean",
            (3, true) => "deep_lukewarm_ocean",
            _ => "warm_ocean",
        };
    }
    let middle = || {
        let o = OTHER[t][h];
        if other && !o.is_empty() { o } else { MIDDLE[t][h] }
    };
    let badlands = || match h {
        0 | 1 => if other { "eroded_badlands" } else { "badlands" },
        2 => "badlands",
        _ => "wooded_badlands",
    };
    let hot = || if t == 4 { badlands() } else { middle() };
    let plateau = || {
        let o = OTHER_PLATEAU[t][h];
        if other && !o.is_empty() { o } else { PLATEAU[t][h] }
    };
    let slope = || match (t, h) {
        (3 | 4, _) => plateau(),
        (_, 0 | 1) => "snowy_slopes",
        _ => "grove",
    };
    let cold = || if t == 0 { slope() } else { hot() };
    let peak = || match t {
        0..=2 => if other { "frozen_peaks" } else { "jagged_peaks" },
        3 => "stony_peaks",
        _ => badlands(),
    };
    let beach = || match t {
        0 => "snowy_beach",
        4 => "desert",
        _ => "beach",
    };
    // Broken hills: savanna near the sea, bare hills inland.
    let torn = |else_: &'static str| if other && t >= 2 && h < 4 { "windswept_savanna" } else { else_ };
    let hills = || match (t, h) {
        (3 | 4, _) => middle(),
        (_, 3 | 4) => "windswept_forest",
        (0 | 1, 0 | 1) => "windswept_gravelly_hills",
        _ => "windswept_hills",
    };
    let shore = || if other { middle() } else { beach() };
    let swamp = || match t {
        0 => middle(),
        1 | 2 => "swamp",
        _ => "mangrove_swamp",
    };
    let river = || if t == 0 { "frozen_river" } else { "river" };
    match (pv, near, e) {
        (0, 0, 0 | 1) => if other { river() } else { "stony_shore" },
        (0, 2.., 0 | 1) => hot(),
        (0, 1.., 6) if t > 0 => swamp(),
        (0, ..) => river(),

        (1 | 2, 0, 0..=2) => "stony_shore",
        (1, 0, 3 | 4) => beach(),
        (2, 0, 3) => middle(),
        (2, 0, 4) => shore(),
        (1 | 2, 0, 5) => torn(shore()),
        (1, 0, _) => beach(),
        (2, 0, _) => shore(),
        (1, 1.., 0 | 1) => cold(),
        (1, 2.., 2 | 3) => hot(),
        (1, 1, 5) => torn(middle()),
        (1 | 2, 1.., 6) => swamp(),
        (1, ..) => middle(),

        (2, _, 0) => slope(),
        (2, 1 | 2, 1) => cold(),
        (2, _, 1) => if t == 0 { slope() } else { plateau() },
        (2, 3, 2) => plateau(),
        (2, 2, 2) => hot(),
        (2, 2.., 3) => hot(),

        (3, 0, 0 | 1) => middle(),
        (3, 1, 0) => slope(),
        (3, _, 0) => peak(),
        (3, 1, 1) => cold(),
        (3, _, 1) => slope(),
        (4, _, 0) => peak(),
        (4, 0 | 1, 1) => cold(),
        (4, _, 1) => peak(),
        (3 | 4, 2.., 2) => plateau(),
        (3 | 4, 2, 3) => hot(),
        (3 | 4, 3, 3) => plateau(),

        (_, 0 | 1, 5) => torn(middle()),
        (_, _, 5) => hills(),
        _ => middle(),
    }
}
