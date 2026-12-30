//! Random numbers and noise as the game makes them from a world's seed.

const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;
const SILVER: u64 = 0x6A09_E667_F3BC_C909;

/// Two numbers from which any named random source is made.
#[derive(Clone, Copy)]
pub struct Fork(u64, u64);

pub struct Random(u64, u64);

fn mix(mut z: u64) -> u64 {
    z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ z >> 31
}

impl Random {
    fn of(lo: u64, hi: u64) -> Random {
        if lo | hi == 0 {
            Random(GOLDEN, SILVER)
        } else {
            Random(lo, hi)
        }
    }

    pub fn seeded(seed: i64) -> Random {
        let lo = seed as u64 ^ SILVER;
        Random::of(mix(lo), mix(lo.wrapping_add(GOLDEN)))
    }

    pub fn next(&mut self) -> u64 {
        let (a, mut b) = (self.0, self.1);
        let out = a.wrapping_add(b).rotate_left(17).wrapping_add(a);
        b ^= a;
        self.0 = a.rotate_left(49) ^ b ^ b << 21;
        self.1 = b.rotate_left(28);
        out
    }

    fn double(&mut self) -> f64 {
        (self.next() >> 11) as f64 * 1.110223E-16f32 as f64
    }

    fn below(&mut self, bound: u32) -> u32 {
        let mut m = self.next() as u32 as u64 * bound as u64;
        if (m as u32) < bound {
            let least = bound.wrapping_neg() % bound;
            while (m as u32) < least {
                m = self.next() as u32 as u64 * bound as u64;
            }
        }
        (m >> 32) as u32
    }

    pub fn fork(&mut self) -> Fork {
        Fork(self.next(), self.next())
    }
}

impl Fork {
    pub fn named(&self, name: &str) -> Random {
        let h = md5(name.as_bytes());
        let half = |i: usize| u64::from_be_bytes(h[i..i + 8].try_into().unwrap());
        Random::of(half(0) ^ self.0, half(8) ^ self.1)
    }
}

struct Layer {
    offset: [f64; 3],
    table: [u8; 256],
}

const GRADIENTS: [[f32; 3]; 16] = [
    [1., 1., 0.], [-1., 1., 0.], [1., -1., 0.], [-1., -1., 0.], [1., 0., 1.], [-1., 0., 1.], [1., 0., -1.], [-1., 0., -1.],
    [0., 1., 1.], [0., -1., 1.], [0., 1., -1.], [0., -1., -1.], [1., 1., 0.], [0., -1., 1.], [-1., 1., 0.], [0., -1., -1.],
];

/// Numbers this large repeat, or they would lose their digits.
fn wrap(v: f64) -> f64 {
    v - (v / 33554432.0 + 0.5).floor() * 33554432.0
}

fn smooth(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

pub fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}

impl Layer {
    fn new(mut r: Random) -> Layer {
        let offset = [r.double() * 256.0, r.double() * 256.0, r.double() * 256.0];
        let mut table: [u8; 256] = std::array::from_fn(|i| i as u8);
        for i in 0..256 {
            table.swap(i, i + r.below(256 - i as u32) as usize);
        }
        Layer { offset, table }
    }

    fn get(&self, at: [f64; 3]) -> f32 {
        let p: [f64; 3] = std::array::from_fn(|i| wrap(at[i]) + self.offset[i]);
        let f = p.map(f64::floor);
        let r: [f32; 3] = std::array::from_fn(|i| (p[i] - f[i]) as f32);
        let [x, y, z] = f.map(|v| v as i64 as i32);
        let t = |i: i32| self.table[(i & 255) as usize] as i32;
        let corner = |cx: i32, cy: i32, cz: i32| {
            let g = GRADIENTS[(t(t(t(x + cx) + y + cy) + z + cz) & 15) as usize];
            g[0] * (r[0] - cx as f32) + g[1] * (r[1] - cy as f32) + g[2] * (r[2] - cz as f32)
        };
        let (a, b, c) = (smooth(r[0]), smooth(r[1]), smooth(r[2]));
        let row = |cy, cz| lerp(a, corner(0, cy, cz), corner(1, cy, cz));
        lerp(c, lerp(b, row(0, 0), row(1, 0)), lerp(b, row(0, 1), row(1, 1)))
    }
}

/// Several layers of noise, each twice as fine as the one before, and all of them twice over.
pub struct Noise {
    layers: Vec<(Layer, f64, f32)>,
}

pub struct Shape {
    pub first: i32,
    pub count: usize,
    pub amplitude: f64,
    /// Empty: 1 for every layer.
    pub modifiers: Vec<f64>,
    pub normalize: bool,
}

impl Noise {
    pub fn new(r: &mut Random, s: &Shape) -> Noise {
        const DEVIATION: f64 = 0.2702247831245211;
        const SECOND: f64 = 1.0181268882175227;
        let mut amplitude = s.amplitude;
        if s.normalize {
            amplitude *= 0.5f64.powi(1 - s.count as i32) / (0.5f64.powi(-(s.count as i32)) - 1.0);
        }
        let mut octaves = Vec::new();
        for i in 0..s.count {
            let m = s.modifiers.get(i).copied().unwrap_or(1.0);
            if m != 0.0 {
                octaves.push((s.first + i as i32, 2f64.powi(s.first + i as i32), amplitude * 0.5f64.powi(i as i32) * m));
            }
        }
        let sum: f64 = octaves.iter().map(|o| o.2.abs()).sum();
        let deviation = octaves.iter().map(|o| (DEVIATION * o.2.abs()).powi(2)).sum::<f64>().sqrt();
        let factor = if deviation == 0.0 { 0.0 } else { sum / 3.0 / (deviation * 2f64.sqrt()) };
        let (first, second) = (r.fork(), r.fork());
        let mut layers = Vec::new();
        for (n, frequency, amplitude) in octaves {
            let (name, value) = (format!("octave_{n}"), (factor * amplitude) as f32);
            layers.push((Layer::new(first.named(&name)), frequency, value));
            layers.push((Layer::new(second.named(&name)), frequency * SECOND, value));
        }
        Noise { layers }
    }

    pub fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        self.layers.iter().fold(0.0, |sum, (l, f, a)| sum + l.get([x * f, y * f, z * f]) * a)
    }
}

fn md5(text: &[u8]) -> [u8; 16] {
    const S: [u32; 16] = [7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21];
    let mut h = [0x6745_2301u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let mut m = text.to_vec();
    m.push(128);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend((text.len() as u64 * 8).to_le_bytes());
    for block in m.chunks_exact(64) {
        let w: [u32; 16] = std::array::from_fn(|i| u32::from_le_bytes(block[i * 4..i * 4 + 4].try_into().unwrap()));
        let [mut a, mut b, mut c, mut d] = h;
        for i in 0..64usize {
            let (f, g) = match i / 16 {
                0 => (b & c | !b & d, i),
                1 => (d & b | !d & c, (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), 7 * i % 16),
            };
            let k = ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32;
            let t = a.wrapping_add(f).wrapping_add(k).wrapping_add(w[g]).rotate_left(S[i / 16 * 4 + i % 4]);
            (a, d, c, b) = (d, c, b, b.wrapping_add(t));
        }
        for (h, v) in h.iter_mut().zip([a, b, c, d]) {
            *h = h.wrapping_add(v);
        }
    }
    let mut out = [0; 16];
    h.iter().enumerate().for_each(|(i, v)| out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_as_everybody_knows_it() {
        let hex = |t: &str| md5(t.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex("abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hex("12345678901234567890123456789012345678901234567890123456789012345678901234567890"), "57edf4a22be3c955ac49da2e2107b67a");
    }

    #[test]
    fn noise_is_the_same_for_the_same_seed_and_stays_small() {
        let s = Shape { first: -9, count: 9, amplitude: 0.888, modifiers: vec![1., 1., 2., 2., 2., 1., 1., 1., 1.], normalize: true };
        let (a, b, c) = (Noise::new(&mut Random::seeded(5), &s), Noise::new(&mut Random::seeded(5), &s), Noise::new(&mut Random::seeded(6), &s));
        let mut other = 0;
        for i in 0..500 {
            let (x, z) = (i as f64 * 137.3 - 3e4, i as f64 * -91.7);
            let v = a.get(x, 0.0, z);
            assert!(v == b.get(x, 0.0, z) && v.abs() < 3.0);
            other += (v != c.get(x, 0.0, z)) as i32;
            assert!((v - a.get(x + 0.01, 0.0, z)).abs() < 0.05);
        }
        assert!(other > 490);
    }
}
