//! The four axes of the city font, and variation stores filled by sampling a formula on their nodes.
use crate::sfnt::W;
use std::collections::{BTreeMap, HashMap};

/// Yaw every 15 degrees, tilt, growth and time. The first node of each axis is its default.
const YAW: usize = 25;
const TILT: [f64; 3] = [32.0, 20.0, 60.0];
const GROW: [f64; 2] = [1.0, 0.0];
/// Cars take the first 0.19 of a loop to cross the edge of a tile, their cabins from 0.055 to 0.159. End walls appear
/// or vanish just after each of these moments.
const TIME: [f64; 9] = [0.0, 0.002, 0.055, 0.057, 0.159, 0.161, 0.19, 0.192, 1.0];
const NODES: usize = YAW * STRIDE[0];
const STRIDE: [usize; 4] = [54, 18, 9, 1];
pub const AXES: [(&str, f32, f32, f32, &str); 4] = [
    ("YAWW", -180.0, 0.0, 180.0, "Yaw"),
    ("TILT", 20.0, 32.0, 60.0, "Tilt"),
    ("GROW", 0.0, 1.0, 1.0, "Grow"),
    ("TIME", 0.0, 0.0, 1.0, "Time"),
];

/// Everything a formula may depend on at one node.
pub struct Pose {
    pub cos: f64,
    pub sin: f64,
    pub tilt_sin: f64,
    pub tilt_cos: f64,
    pub grow: f64,
    pub time: f64,
}

fn yaw() -> Vec<f64> {
    std::iter::once(0.0)
        .chain((-12..=12).filter(|&i| i != 0).map(|i| i as f64 * 15.0))
        .collect()
}

pub type Field<'a> = &'a dyn Fn(&Pose) -> f64;

pub struct Store {
    poses: Vec<Pose>,
    /// (start, peak, end) for every node but the default, per axis.
    tents: Vec<Vec<[f64; 3]>>,
    regions: Vec<usize>,
    region_ids: HashMap<usize, usize>,
    blocks: Vec<Block>,
    block_ids: HashMap<u16, usize>,
}

#[derive(Default)]
struct Block {
    /// Nodes this block has a column for.
    cols: Vec<usize>,
    regions: Vec<usize>,
    rows: Vec<Vec<i32>>,
    seen: HashMap<Vec<i32>, u32>,
}

fn coord(i: usize) -> [usize; 4] {
    [i / STRIDE[0], i / STRIDE[1] % 3, i / STRIDE[2] % 2, i % STRIDE[2]]
}

fn tents(nodes: &[f64], lo: f64, df: f64, hi: f64) -> Vec<[f64; 3]> {
    let norm = |v: f64| match v {
        v if v > df => (v - df) / (hi - df),
        v if v < df => (v - df) / (df - lo),
        _ => 0.0,
    };
    let all: Vec<f64> = nodes.iter().map(|&v| norm(v)).collect();
    all.iter()
        .map(|&p| {
            let side = all.iter().copied().filter(|v| v * p > 0.0);
            let inner = side.clone().filter(|v| v.abs() < p.abs()).fold(0.0, |a: f64, b| if b.abs() > a.abs() { b } else { a });
            let outer = side.filter(|v| v.abs() > p.abs()).fold(p, |a, b| if a == p || b.abs() < a.abs() { b } else { a });
            [inner.min(outer), p, inner.max(outer)]
        })
        .collect()
}

impl Default for Store {
    fn default() -> Self {
        let yaw = yaw();
        let poses = (0..NODES)
            .map(|i| {
                let [a, b, c, d] = coord(i);
                let (y, t) = (yaw[a].to_radians(), TILT[b].to_radians());
                Pose { cos: y.cos(), sin: y.sin(), tilt_sin: t.sin(), tilt_cos: t.cos(), grow: GROW[c], time: TIME[d] }
            })
            .collect();
        let ax = |i: usize| (AXES[i].1 as f64, AXES[i].2 as f64, AXES[i].3 as f64);
        let tents = [&yaw[..], &TILT, &GROW, &TIME]
            .iter()
            .enumerate()
            .map(|(i, n)| tents(n, ax(i).0, ax(i).1, ax(i).2))
            .collect();
        Store { poses, tents, regions: vec![], region_ids: HashMap::new(), blocks: vec![], block_ids: HashMap::new() }
    }
}

impl Store {
    /// Samples the formulas on all nodes. Returns their defaults and the index of the first one's variation,
    /// or none when nothing changes. Values are stored in steps of 1/`unit`.
    pub fn add(&mut self, fields: &[Field], unit: f64) -> (Vec<f64>, Option<u32>) {
        let mut masks = 0u16;
        let mut rows = vec![];
        for f in fields {
            let mut d: Vec<f64> = self.poses.iter().map(|p| (f(p) * unit * 1e6).round_ties_even() / 1e6).collect();
            for (a, s) in STRIDE.iter().enumerate() {
                for i in 0..NODES {
                    d[i] -= if coord(i)[a] > 0 { d[i - coord(i)[a] * s] } else { 0.0 };
                }
            }
            for i in (1..NODES).filter(|&i| d[i].abs() > 0.4) {
                masks |= 1 << mask(i);
            }
            rows.push(d);
        }
        let base = rows.iter().map(|d| d[0] / unit).collect();
        if masks == 0 {
            return (base, None);
        }
        let n = self.blocks.len();
        let id = *self.block_ids.entry(masks).or_insert(n);
        if id == n {
            let mut cols: Vec<usize> = (1..NODES).filter(|&i| masks >> mask(i) & 1 == 1).collect();
            cols.sort_by_key(|&i| (mask(i), i));
            let regions = cols
                .iter()
                .map(|&i| {
                    let n = self.regions.len();
                    *self.region_ids.entry(i).or_insert_with(|| {
                        self.regions.push(i);
                        n
                    })
                })
                .collect();
            self.blocks.push(Block { cols, regions, ..Default::default() });
        }
        let b = &mut self.blocks[id];
        let ints: Vec<Vec<i32>> = rows
            .iter()
            .map(|d| b.cols.iter().map(|&i| d[i].round_ties_even() as i32).collect())
            .collect();
        let next = (id << 16 | b.rows.len()) as u32;
        let at = *b.seen.entry(ints.concat()).or_insert(next);
        if at == next {
            b.rows.extend(ints);
        }
        (base, Some(at))
    }

    pub fn write(&self) -> crate::Result<Vec<u8>> {
        if self.blocks.iter().any(|b| b.rows.len() > 0xffff) {
            return Err("too many different positions for one font; use fewer or simpler models".into());
        }
        let mut r = W::default();
        r.u16(4).u16(self.regions.len());
        for &i in &self.regions {
            for (a, &k) in coord(i).iter().enumerate() {
                let t = if k > 0 { self.tents[a][k] } else { [0.0; 3] };
                t.iter().for_each(|v| {
                    r.i16((v * 16384.0 + 0.5).floor() as i32);
                });
            }
        }
        let mut w = W::default();
        let head = 8 + 4 * self.blocks.len();
        w.u16(1).u32(head).u16(self.blocks.len());
        let mut body = W::default();
        for b in &self.blocks {
            w.u32(head + r.len() + body.len());
            // wide columns come first
            let mut by: BTreeMap<bool, Vec<usize>> = BTreeMap::new();
            let over = |c: usize, m: i32| b.rows.iter().any(|r| r[c] > m || r[c] < -m - 1);
            let long = (0..b.cols.len()).any(|c| over(c, 32767));
            for c in 0..b.cols.len() {
                by.entry(!over(c, if long { 32767 } else { 127 })).or_default().push(c);
            }
            let wide = by.remove(&false).unwrap_or_default();
            let slim = by.remove(&true).unwrap_or_default();
            body.u16(b.rows.len()).u16(wide.len() | if long { 0x8000 } else { 0 }).u16(b.cols.len());
            wide.iter().chain(&slim).for_each(|&c| {
                body.u16(b.regions[c]);
            });
            for row in &b.rows {
                for &c in &wide {
                    if long {
                        body.u32(row[c] as u32 as usize);
                    } else {
                        body.i16(row[c]);
                    }
                }
                for &c in &slim {
                    if long {
                        body.i16(row[c]);
                    } else {
                        body.u8(row[c] as u8 as usize);
                    }
                }
            }
        }
        w.0.extend(r.0);
        w.0.extend(body.0);
        Ok(w.0)
    }
}

/// Axes a node differs from the default on, yaw as the highest bit.
fn mask(i: usize) -> usize {
    coord(i).iter().fold(0, |m, &k| 2 * m + (k > 0) as usize)
}
