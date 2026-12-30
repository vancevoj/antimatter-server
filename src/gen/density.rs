//! The functions of world generation (density functions), read from their files and asked for single places. Only the kinds that take part in
//! the rough shape of the land are known. A world that uses others has no formulas here and shows only what was generated.

use super::data::Data;
use super::json::Json;
use super::noise::{lerp, Fork, Noise, Shape};
use std::collections::HashMap;
use std::sync::Arc;

type Id = u32;

enum Node {
    Const(f32),
    Noise { noise: usize, xz: f64, y: f64, shift: [Id; 3] },
    /// One of three ways the game asks its noise for shifts with.
    Shift { noise: usize, way: u8 },
    One(One, Id),
    Two(Two, Id, Id),
    Lerp(Id, Id, Id),
    Clamp(Id, f32, f32),
    Range(Id, f32, f32, Id, Id),
    Select(Id, Vec<f32>, Vec<Id>),
    Gradient { axis: u8, from: f32, to: f32, start: f32, end: f32 },
    Spline(Spline),
}

#[derive(Clone, Copy)]
enum One {
    Abs,
    Square,
    Cube,
    Sqrt,
    Half,
    Quarter,
    Reciprocal,
    Negate,
    Squeeze,
}

#[derive(Clone, Copy)]
enum Two {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
}

struct Spline {
    along: Id,
    at: Vec<f32>,
    slope: Vec<f32>,
    values: Vec<Id>,
}

pub struct Functions {
    nodes: Vec<Node>,
    /// The same at every height.
    flat: Vec<bool>,
    noises: Vec<Noise>,
}

pub struct Reader<'a> {
    data: &'a Data,
    seed: Fork,
    f: Functions,
    named: HashMap<String, Option<Id>>,
    noise_ids: HashMap<String, usize>,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a Data, seed: Fork) -> Self {
        Reader { data, seed, f: Functions { nodes: Vec::new(), flat: Vec::new(), noises: Vec::new() }, named: HashMap::new(), noise_ids: HashMap::new() }
    }

    pub fn done(self) -> Arc<Functions> {
        Arc::new(self.f)
    }

    fn put(&mut self, n: Node) -> Id {
        let f = &self.f.flat;
        let is = |i: &Id| f[*i as usize];
        let flat = match &n {
            Node::Const(_) => true,
            Node::Noise { y, shift, .. } => *y == 0.0 && shift.iter().all(is),
            Node::Shift { way, .. } => *way != 0,
            Node::One(_, a) | Node::Clamp(a, ..) => is(a),
            Node::Two(_, a, b) => is(a) && is(b),
            Node::Lerp(a, b, c) => is(a) && is(b) && is(c),
            Node::Range(a, _, _, b, c) => is(a) && is(b) && is(c),
            Node::Select(a, _, all) => is(a) && all.iter().all(is),
            Node::Gradient { axis, .. } => *axis != 1,
            Node::Spline(s) => is(&s.along) && s.values.iter().all(is),
        };
        self.f.nodes.push(n);
        self.f.flat.push(flat);
        self.f.nodes.len() as Id - 1
    }

    /// `None`: there is something in it that is not known here.
    pub fn read(&mut self, j: &Json) -> Option<Id> {
        match j {
            Json::Number(n) => return Some(self.put(Node::Const(*n as f32))),
            Json::Text(id) => {
                if let Some(known) = self.named.get(id) {
                    return *known; // also None while it is being read: a function may not contain itself
                }
                self.named.insert(id.clone(), None);
                let body = self.data.get("density_function", id)?;
                let node = self.read(&body);
                self.named.insert(id.clone(), node);
                return node;
            }
            _ => {}
        }
        let number = |k: &str| j.get(k).and_then(Json::number).map(|v| v as f32);
        let kind = j.get("type")?.text()?;
        let kind = kind.strip_prefix("minecraft:")?;
        let one = |o| Some(o);
        let node = match kind {
            "constant" => Node::Const(number("value").or_else(|| number("argument"))?),
            // Old chunks beside new ones are of no concern to the shape from far away.
            "cache" | "blend_density" | "upscale" => return self.read(j.get("input")?),
            "blend_alpha" => Node::Const(1.0),
            "blend_offset" | "beardifier" => Node::Const(0.0),
            "noise" => {
                let mut shift = [0; 3];
                for (s, k) in shift.iter_mut().zip(["shift_x", "shift_y", "shift_z"]) {
                    *s = match j.get(k) {
                        Some(f) => self.read(f)?,
                        None => self.put(Node::Const(0.0)),
                    };
                }
                Node::Noise { noise: self.noise(j)?, xz: j.get("xz_scale")?.number()?, y: j.get("y_scale")?.number()?, shift }
            }
            "shift" => Node::Shift { noise: self.noise(j)?, way: 0 },
            "shift_a" => Node::Shift { noise: self.noise(j)?, way: 1 },
            "shift_b" => Node::Shift { noise: self.noise(j)?, way: 2 },
            "add" | "sub" | "mul" | "div" | "min" | "max" => {
                let (a, b) = (self.read(j.get("left")?)?, self.read(j.get("right")?)?);
                let two = match kind {
                    "add" => Two::Add,
                    "sub" => Two::Sub,
                    "mul" => Two::Mul,
                    "div" => Two::Div,
                    "min" => Two::Min,
                    _ => Two::Max,
                };
                Node::Two(two, a, b)
            }
            "lerp" => Node::Lerp(self.read(j.get("alpha")?)?, self.read(j.get("first")?)?, self.read(j.get("second")?)?),
            "clamp" => Node::Clamp(self.read(j.get("input")?)?, number("min")?, number("max")?),
            "range_choice" => {
                let a = self.read(j.get("input")?)?;
                Node::Range(a, number("min_inclusive")?, number("max_exclusive")?, self.read(j.get("when_in_range")?)?, self.read(j.get("when_out_of_range")?)?)
            }
            "interval_select" => {
                let a = self.read(j.get("input")?)?;
                let steps: Vec<f32> = j.get("thresholds")?.list()?.iter().map(|v| v.number().map(|v| v as f32)).collect::<Option<_>>()?;
                let all: Vec<Id> = j.get("functions")?.list()?.iter().map(|f| self.read(f)).collect::<Option<_>>()?;
                if all.len() != steps.len() + 1 {
                    return None;
                }
                Node::Select(a, steps, all)
            }
            "gradient" => {
                if j.get("tiling").is_some_and(|t| t.text() != Some("clamp_to_edge")) {
                    return None;
                }
                let axis = ["x", "y", "z"].iter().position(|a| Some(*a) == j.get("axis").and_then(Json::text))? as u8;
                Node::Gradient { axis, from: number("from_coordinate")?, to: number("to_coordinate")?, start: number("from_value")?, end: number("to_value")? }
            }
            "spline" => return self.spline(j.get("spline")?),
            _ => {
                let o = match kind {
                    "abs" => one(One::Abs),
                    "square" => one(One::Square),
                    "cube" => one(One::Cube),
                    "sqrt" => one(One::Sqrt),
                    "half_negative" => one(One::Half),
                    "quarter_negative" => one(One::Quarter),
                    "reciprocal" => one(One::Reciprocal),
                    "negate" => one(One::Negate),
                    "squeeze" => one(One::Squeeze),
                    _ => None,
                }?;
                Node::One(o, self.read(j.get("input")?)?)
            }
        };
        Some(self.put(node))
    }

    fn spline(&mut self, j: &Json) -> Option<Id> {
        if let Some(v) = j.number() {
            return Some(self.put(Node::Const(v as f32)));
        }
        let along = self.read(j.get("coordinate")?)?;
        let mut s = Spline { along, at: Vec::new(), slope: Vec::new(), values: Vec::new() };
        for p in j.get("points")?.list()? {
            s.at.push(p.get("location")?.number()? as f32);
            s.slope.push(p.get("derivative")?.number()? as f32);
            s.values.push(self.spline(p.get("value")?)?);
        }
        if s.at.is_empty() {
            return None;
        }
        Some(self.put(Node::Spline(s)))
    }

    fn noise(&mut self, j: &Json) -> Option<usize> {
        let name = j.get("noise")?.text()?;
        let name = if name.contains(':') { name.to_string() } else { format!("minecraft:{name}") };
        if let Some(&i) = self.noise_ids.get(&name) {
            return Some(i);
        }
        let s = self.data.get("noise", &name)?;
        let number = |k: &str, or: f64| s.get(k).and_then(Json::number).unwrap_or(or);
        let shape = Shape {
            first: number("base_octave", 0.0) as i32,
            count: number("octave_count", 1.0).clamp(1.0, 32.0) as usize,
            amplitude: number("base_amplitude", 1.0),
            modifiers: s.get("amplitude_modifiers").and_then(Json::list).map(|l| l.iter().filter_map(Json::number).collect()).unwrap_or_default(),
            normalize: s.get("normalize").is_none_or(|n| n.text() != Some("disabled")),
        };
        s.get("base_octave")?;
        self.f.noises.push(Noise::new(&mut self.seed.named(&name), &shape));
        self.noise_ids.insert(name, self.f.noises.len() - 1);
        Some(self.f.noises.len() - 1)
    }
}

/// Asks functions for places. What does not depend on the height is remembered for the place asked for last.
pub struct Asker {
    f: Arc<Functions>,
    last: Vec<(i32, i32, f32)>,
}

impl Asker {
    pub fn new(f: Arc<Functions>) -> Self {
        let n = f.nodes.len();
        Asker { f, last: vec![(i32::MIN, 0, 0.0); n] }
    }

    pub fn get(&mut self, id: Id, x: i32, y: i32, z: i32) -> f32 {
        let f = self.f.clone();
        self.at(&f, id, x, y, z)
    }

    fn at(&mut self, f: &Functions, id: Id, x: i32, y: i32, z: i32) -> f32 {
        let i = id as usize;
        if let Node::Const(v) = f.nodes[i] {
            return v;
        }
        if f.flat[i] {
            let l = self.last[i];
            if l.0 == x && l.1 == z {
                return l.2;
            }
        }
        let mut of = |id: Id| self.at(f, id, x, y, z);
        let v = match &f.nodes[i] {
            Node::Const(v) => *v,
            Node::Noise { noise, xz, y: tall, shift } => {
                let s = shift.map(|s| of(s) as f64);
                f.noises[*noise].get(x as f64 * xz + s[0], y as f64 * tall + s[1], z as f64 * xz + s[2])
            }
            Node::Shift { noise, way } => {
                let (x, y, z) = (x as f64 * 0.25, y as f64 * 0.25, z as f64 * 0.25);
                let n = &f.noises[*noise];
                4.0 * match way {
                    0 => n.get(x, y, z),
                    1 => n.get(x, 0.0, z),
                    _ => n.get(z, x, 0.0),
                }
            }
            Node::One(o, a) => {
                let v = of(*a);
                match o {
                    One::Abs => v.abs(),
                    One::Square => v * v,
                    One::Cube => v * v * v,
                    One::Sqrt => v.max(0.0).sqrt(),
                    One::Half => if v > 0.0 { v } else { v * 0.5 },
                    One::Quarter => if v > 0.0 { v } else { v * 0.25 },
                    One::Reciprocal => 1.0 / v,
                    One::Negate => -v,
                    One::Squeeze => {
                        let c = v.clamp(-1.0, 1.0);
                        c / 2.0 - c * c * c / 24.0
                    }
                }
            }
            Node::Two(t, a, b) => {
                let (a, b) = (of(*a), of(*b));
                match t {
                    Two::Add => a + b,
                    Two::Sub => a - b,
                    Two::Mul => a * b,
                    Two::Div => a / b,
                    Two::Min => a.min(b),
                    Two::Max => a.max(b),
                }
            }
            Node::Lerp(t, a, b) => {
                let t = of(*t);
                // Most of the time one of the two does not count at all.
                if t == 1.0 {
                    of(*b)
                } else if t == 0.0 {
                    of(*a)
                } else {
                    lerp(t, of(*a), of(*b))
                }
            }
            Node::Clamp(a, low, high) => of(*a).max(*low).min(*high),
            Node::Range(a, low, high, inside, outside) => {
                let v = of(*a);
                of(if v >= *low && v < *high { *inside } else { *outside })
            }
            Node::Select(a, steps, all) => {
                let v = of(*a);
                of(all[steps.iter().take_while(|s| v >= **s).count()])
            }
            Node::Gradient { axis, from, to, start, end } => {
                let v = [x, y, z][*axis as usize] as f32;
                lerp(((v - from) / (to - from)).clamp(0.0, 1.0), *start, *end)
            }
            Node::Spline(s) => {
                let v = of(s.along);
                let n = s.at.iter().take_while(|a| v >= **a).count();
                if n == 0 {
                    of(s.values[0]) + s.slope[0] * (v - s.at[0])
                } else if n == s.at.len() {
                    of(s.values[n - 1]) + s.slope[n - 1] * (v - s.at[n - 1])
                } else {
                    let wide = s.at[n] - s.at[n - 1];
                    let t = (v - s.at[n - 1]) / wide;
                    let (a, b) = (of(s.values[n - 1]), of(s.values[n]));
                    let (c, d) = (s.slope[n - 1] * wide - (b - a), -s.slope[n] * wide + (b - a));
                    lerp(t, a, b) + t * (1.0 - t) * lerp(t, c, d)
                }
            }
        };
        if f.flat[i] {
            self.last[i] = (x, z, v);
        }
        v
    }
}
