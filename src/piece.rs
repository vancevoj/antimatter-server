//! Land seen from above in columns: 32 by 32 of them make a piece. In level 0 a column is one block wide, in every level above twice as wide.

pub const N: usize = 32;
pub const ALL: usize = N * N;

pub const UNKNOWN: u8 = 0;
pub const GROUND: u8 = 1;
pub const WATER: u8 = 2;
pub const TREE: u8 = 3;
/// Known, and nothing is there: between the islands of the End.
pub const VOID: u8 = 4;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Column {
    pub kind: u8,
    /// Light of blocks on the top, 0 to 15.
    pub light: u8,
    /// The first height above the top, and above the ground below a tree or water.
    pub top: i16,
    pub ground: i16,
    /// Of a tree its leaves, of water what lies under it.
    pub block: u16,
    pub biome: u16,
}

impl Column {
    pub const NOTHING: Column = Column { kind: VOID, light: 0, top: 0, ground: 0, block: 0, biome: 0 };

    fn solid(&self) -> bool {
        matches!(self.kind, GROUND | WATER | TREE)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Piece(pub Box<[Column; ALL]>);

impl Default for Piece {
    fn default() -> Self {
        Piece(Box::new([Column::default(); ALL]))
    }
}

impl Piece {
    pub fn empty(&self) -> bool {
        self.0.iter().all(|c| c.kind == UNKNOWN)
    }

    /// Fills a quarter of this piece from one that is twice as fine. `quarter`: 0 and 1 to the north, 1 and 3 to the east.
    pub fn lift(&mut self, quarter: usize, fine: &Piece) {
        let (x0, z0) = (quarter % 2 * N / 2, quarter / 2 * N / 2);
        for z in 0..N / 2 {
            for x in 0..N / 2 {
                let f = z * 2 * N + x * 2;
                self.0[(z0 + z) * N + x0 + x] = merge([fine.0[f], fine.0[f + 1], fine.0[f + N], fine.0[f + N + 1]]);
            }
        }
    }
}

/// Four columns as one of twice the width, by the client's own rule (LandColumn.merge): the mean height of those that are there, and the
/// kind, block and biome most of them have.
pub fn merge(four: [Column; 4]) -> Column {
    if four[1..].iter().all(|c| *c == four[0]) {
        return four[0];
    }
    let known = four.iter().filter(|c| c.kind != UNKNOWN).count() as i32;
    if known == 0 {
        return Column::default();
    }
    let solid: Vec<&Column> = four.iter().filter(|c| c.solid()).collect();
    let n = solid.len() as i32;
    if n * 2 < known {
        return Column::NOTHING;
    }
    let count = |k: u8| solid.iter().filter(|c| c.kind == k).count();
    let kind = [WATER, TREE].into_iter().fold(GROUND, |best, k| if count(k) > count(best) { k } else { best });
    let of: Vec<&&Column> = solid.iter().filter(|c| c.kind == kind).collect();
    let sum = |f: fn(&Column) -> i16| solid.iter().map(|c| f(c) as i32).sum::<i32>();
    Column {
        kind,
        light: solid.iter().map(|c| c.light).max().unwrap_or(0),
        top: -(-sum(|c| c.top)).div_euclid(n) as i16,
        ground: sum(|c| c.ground).div_euclid(n) as i16,
        block: most(of.iter().map(|c| c.block)),
        biome: most(of.iter().map(|c| c.biome)),
    }
}

/// The number that comes most often, the first of them if there are several.
fn most(all: impl Iterator<Item = u16> + Clone) -> u16 {
    let mut best = (0, 0);
    for v in all.clone() {
        let n = all.clone().filter(|w| *w == v).count();
        if n > best.0 {
            best = (n, v);
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(kind: u8, top: i16, block: u16) -> Column {
        Column { kind, light: 0, top, ground: top, block, biome: 1 }
    }

    #[test]
    fn four_columns_become_one() {
        let (a, b) = (at(GROUND, 64, 5), at(GROUND, 67, 6));
        assert_eq!(merge([a; 4]), a);
        assert_eq!(merge([a, b, b, a]), Column { top: 66, ground: 65, ..a });
        // Below the sea's level as well the mean goes up for the top and down for the ground.
        let (c, d) = (at(GROUND, -5, 5), at(GROUND, -6, 5));
        assert_eq!((merge([c, d, d, d]).top, merge([c, d, d, d]).ground), (-5, -6));
        assert_eq!(merge([a, at(WATER, 63, 9), at(WATER, 63, 9), at(WATER, 63, 8)]).block, 9);
        assert_eq!(merge([Column::default(), a, Column::default(), Column::default()]), a);
        assert_eq!(merge([Column::NOTHING, Column::NOTHING, Column::NOTHING, a]).kind, VOID);
        assert_eq!(merge([Column::default(); 4]).kind, UNKNOWN);
    }

    #[test]
    fn a_finer_piece_fills_its_quarter() {
        let mut fine = Piece::default();
        fine.0.fill(at(GROUND, 70, 2));
        let mut p = Piece::default();
        p.lift(3, &fine);
        for z in 0..N {
            for x in 0..N {
                assert_eq!(p.0[z * N + x].kind == GROUND, x >= N / 2 && z >= N / 2);
            }
        }
        assert!(!p.empty() && Piece::default().empty());
    }
}
