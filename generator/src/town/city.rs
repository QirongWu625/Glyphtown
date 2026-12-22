//! What the city is made of: every wall, roof and tree is a flat shape under a transform that follows the camera.
use super::paint::{Paint, Paints, Root, P};
use super::rng::Rng;
use super::space::{Pose, Store};
use crate::sfnt::{notdef, Outlines};
use crate::stack::Shape;
use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::PI;

/// Width of a tile, and height of a floor.
pub const TILE: f64 = 1000.0;
pub const FLOOR: f64 = 46.0;
/// Distance of the building plot from the middle of the tile.
pub const PLOT: f64 = 140.0;
/// Outlines are stored this much larger, so that rounding stays invisible.
const FINE: f64 = 5.0;

/// Per quarter turn: which of front/back and right/left faces the reader.
const FACES: [(char, char); 4] = [('f', 'r'), ('f', 'l'), ('b', 'l'), ('b', 'r')];

pub type Poly = Vec<(f64, f64)>;
/// Ground position, used to paint far things first, and the paints of one object.
pub type Item = (f64, f64, Vec<P>);
pub type Deco<'a> = Option<&'a dyn Fn(f64, f64) -> Vec<P>>;
/// Shadow, everything above it, height.
pub type Tile = (P, Vec<P>, f64);

/// Planes a shape can lie in. The last two always face the reader.
#[derive(Clone, Copy)]
pub enum Plane {
    Ground,
    /// Along the street, upright.
    Front,
    /// Across the street, upright.
    Side,
    /// Upright, turned to the reader.
    Card,
    /// Circles lying on the ground.
    Disc,
    /// Not foreshortened at all.
    Free,
    /// Roof rising by the second value for every step of the first.
    Slope(f64, f64),
}
use Plane::*;

const COLORS: [(&str, &str); 25] = [
    ("grass", "8fc26a"),
    ("pave", "e6dcc6"),
    ("road", "5b6272"),
    ("line", "f6f1df"),
    ("soil", "b58a5c"),
    ("sand", "f0d9a4"),
    ("water", "43a9d8"),
    ("foam", "c9ecf8"),
    ("coral", "f2735a"),
    ("teal", "2fa39a"),
    ("cream", "fbe6bd"),
    ("blue", "4f86d9"),
    ("mustard", "f2b33a"),
    ("plum", "9a62b0"),
    ("white", "f7f5ef"),
    ("grey", "a9b2bd"),
    ("dark", "3b4254"),
    ("brown", "8a5a3a"),
    ("red", "d8412f"),
    ("pine", "2f8f5b"),
    ("leaf", "5fb04c"),
    ("pink", "f59ab5"),
    ("rock", "8b8f9c"),
    ("snow", "ffffff"),
    ("gold", "ffc93c"),
];
/// Lights and shadows: colour and opacity by day and by night.
const LIGHTS: [(&str, &str, f64, &str, f64); 13] = [
    ("lit", "9fd6ee", 1.0, "ffd873", 1.0),
    ("dim", "86c3e0", 1.0, "27386b", 1.0),
    ("lamp", "fff3c4", 1.0, "fff0b0", 1.0),
    ("glow", "ffd873", 0.0, "ffc65a", 0.55),
    ("glow0", "ffd873", 0.0, "ffc65a", 0.0),
    ("shadow", "1f2a44", 0.22, "050a1e", 0.35),
    ("sun", "ffd23f", 1.0, "ffe27a", 1.0),
    ("sun2", "ff9f1c", 1.0, "ffb53f", 1.0),
    ("halo", "ffe58a", 0.75, "ffd25a", 0.6),
    ("halo0", "ffe58a", 0.0, "ffd25a", 0.0),
    ("moon", "fffbe6", 1.0, "fff6cf", 1.0),
    ("beacon", "e23b2e", 1.0, "ff4b3a", 1.0),
    ("car", "e8412f", 1.0, "8c2a34", 1.0),
];

fn hex(h: &str) -> Option<[f64; 3]> {
    let h = h.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6)?;
    Some([16, 8, 0].map(|s| (v >> s & 255) as f64 / 255.0))
}

#[derive(Default)]
struct State {
    out: Outlines,
    paints: Paints,
    vars: Store,
    places: HashMap<[u64; 3], (i32, i32, Option<u32>)>,
    bases: HashMap<[u64; 3], ([i32; 4], Option<u32>)>,
    inks: HashMap<(String, char), u16>,
    palettes: [Vec<[u8; 4]>; 2],
    windows: HashMap<(usize, usize, i64, i64), Vec<P>>,
    glyphs: HashMap<String, usize>,
    roots: Vec<Root>,
    /// Name and colours of the model being built.
    model: Option<(String, HashMap<String, String>)>,
    error: Option<String>,
}

pub struct City(RefCell<State>);

/// Everything the finished font needs.
pub struct Parts {
    pub out: Outlines,
    pub colr: Vec<u8>,
    pub palettes: [Vec<[u8; 4]>; 2],
    pub glyphs: HashMap<String, usize>,
}

/// Tall enough that Chrome draws tiles as shapes from 18 pixels on. As cached images they would sit on whole pixels,
/// which opens gaps between them.
const CLIP_TOP: i32 = 13600;

pub fn rect(a: f64, b: f64, c: f64, d: f64) -> Poly {
    vec![(a, b), (a, d), (c, d), (c, b)]
}

pub fn circle(r: f64, x: f64, y: f64, n: usize) -> Poly {
    (0..n)
        .map(|i| {
            let t = -2.0 * PI * i as f64 / n as f64;
            (x + r * t.cos(), y + r * t.sin())
        })
        .collect()
}

pub fn disc(r: f64) -> Poly {
    circle(r, 0.0, 0.0, 28)
}

/// Is the front (rather than the back) visible in this quarter?
pub fn front(q: usize) -> bool {
    FACES[q].0 == 'f'
}

/// Paints of all items, far ones first.
pub fn sorted(q: usize, mut items: Vec<Item>) -> Vec<P> {
    let a = if FACES[q].1 == 'l' { 1.0 } else { -1.0 };
    let b = if front(q) { 1.0 } else { -1.0 };
    items.sort_by(|i, j| (j.0 * a + j.1 * b).total_cmp(&(i.0 * a + i.1 * b)));
    items.into_iter().flat_map(|i| i.2).collect()
}

impl City {
    pub fn new() -> Self {
        let mut s = State::default();
        s.out.add(&notdef(), 500);
        City(RefCell::new(s))
    }

    // ------------------------------------------------------------ colours and shapes

    /// Colour by name or as #rrggbb. Shades: t(op) f(ront) l(eft) r(ight) b(ack).
    pub fn ink(&self, name: &str, shade: char) -> u16 {
        let s = &mut *self.0.borrow_mut();
        let own = s.model.as_ref().and_then(|(m, c)| Some((format!("{m}/{name}"), c.get(name)?.clone())));
        let (key, own) = own.map_or((name.to_string(), None), |(k, v)| (k, Some(v)));
        if let Some(&i) = s.inks.get(&(key.clone(), shade)) {
            return i;
        }
        let to = |c: [f64; 3], a: f64| [c[0], c[1], c[2], a].map(|v| (v * 255.0).round_ties_even() as u8);
        let light = LIGHTS.iter().find(|l| l.0 == name && own.is_none());
        let (day, night) = if let Some(l) = light {
            (to(hex(l.1).unwrap(), l.2), to(hex(l.3).unwrap(), l.4))
        } else {
            let named = COLORS.iter().find(|c| c.0 == name).map(|c| c.1);
            let code = own.as_deref().or(named).or(Some(name).filter(|n| n.starts_with('#')));
            let Some(c) = code.and_then(hex) else {
                s.error.get_or_insert(format!("unknown colour \"{name}\""));
                return 0;
            };
            let k = match shade {
                't' => 1.0,
                'f' => 0.94,
                'l' => 0.84,
                'r' => 0.74,
                _ => 0.66,
            };
            let c = c.map(|v| v * k);
            let n = [0, 1, 2].map(|i| (c[i] * [0.26, 0.31, 0.5][i] + [0.02, 0.03, 0.08][i]).clamp(0.0, 1.0));
            (to(c, 1.0), to(n, 1.0))
        };
        let i = s.palettes[0].len() as u16;
        s.palettes[0].push(day);
        s.palettes[1].push(night);
        s.inks.insert((key, shade), i);
        i
    }

    fn paint(&self, p: Paint) -> P {
        self.0.borrow_mut().paints.add(p)
    }

    fn cut(&self, polys: &[Poly], with: P) -> P {
        let fine = |v: f64| (v * FINE).round_ties_even() as i32;
        let shape: Shape = polys
            .iter()
            .map(|p| {
                let mut c: Vec<_> = p.iter().map(|q| (fine(q.0), fine(q.1), true)).collect();
                if c.len() > 1 && c[0] == c[c.len() - 1] {
                    c.pop();
                }
                c
            })
            .collect();
        self.outline(shape, with)
    }

    fn outline(&self, shape: Shape, with: P) -> P {
        let g = self.0.borrow_mut().out.shape(shape);
        self.paint(Paint::Fill(g as u16, with))
    }

    pub fn fill(&self, polys: &[Poly], ink: u16) -> P {
        let p = self.paint(Paint::Solid(ink));
        self.cut(polys, p)
    }

    /// Shape with curves, in tile units times `k`.
    pub fn curved(&self, s: &Shape, k: f64, ink: u16) -> P {
        let fine = |v: i32| (v as f64 * k * FINE).round() as i32;
        let s = s.iter().map(|c| c.iter().map(|p| (fine(p.0), fine(p.1), p.2)).collect()).collect();
        let p = self.paint(Paint::Solid(ink));
        self.outline(s, p)
    }

    // ------------------------------------------------------------ space

    fn layers(&self, l: Vec<P>) -> P {
        self.0.borrow_mut().paints.layers(l)
    }

    fn shift(&self, x: impl Fn(&Pose) -> f64, y: f64, z: f64) -> (i32, i32, Option<u32>) {
        let (d, v) = self.0.borrow_mut().vars.add(
            &[
                &|p| x(p) * p.cos - y * p.sin,
                &|p| p.tilt_sin * (x(p) * p.sin + y * p.cos) + z * p.tilt_cos * p.grow,
            ],
            1.0,
        );
        (d[0].round_ties_even() as i32, d[1].round_ties_even() as i32, v)
    }

    /// Moves paints to a point of the tile.
    pub fn at(&self, x: f64, y: f64, z: f64, l: Vec<P>) -> P {
        let key = [x, y, z].map(|v| (v + 0.0).to_bits());
        let hit = self.0.borrow().places.get(&key).copied();
        let s = hit.unwrap_or_else(|| {
            let s = self.shift(|_| x, y, z);
            self.0.borrow_mut().places.insert(key, s);
            s
        });
        self.moved(s, l)
    }

    fn moved(&self, (x, y, v): (i32, i32, Option<u32>), l: Vec<P>) -> P {
        let l = self.layers(l);
        if (x, y, v) == (0, 0, None) {
            return l;
        }
        self.paint(Paint::Shift(x, y, v, l))
    }

    fn basis(&self, plane: Plane, wide: &dyn Fn(&Pose) -> f64, tall: &dyn Fn(&Pose) -> f64) -> ([i32; 4], Option<u32>) {
        let f = |i: usize, p: &Pose| {
            let along = [p.cos, p.tilt_sin * p.sin];
            let across = [-p.sin, p.tilt_sin * p.cos];
            let up = p.tilt_cos * p.grow;
            let m = match plane {
                Ground => [along[0], along[1], across[0], across[1]],
                Front => [along[0], along[1], 0.0, up],
                Side => [across[0], across[1], 0.0, up],
                Card => [1.0, 0.0, 0.0, up],
                Disc => [1.0, 0.0, 0.0, p.tilt_sin],
                Free => [p.grow, 0.0, 0.0, p.grow],
                Slope(y, z) => [along[0], along[1], across[0] * y, across[1] * y + up * z],
            };
            m[i] * if i < 2 { wide(p) } else { tall(p) } / FINE
        };
        let zero = |_: &Pose| 0.0;
        let (d, v) = self.0.borrow_mut().vars.add(
            &[&|p| f(0, p), &|p| f(1, p), &|p| f(2, p), &|p| f(3, p), &zero, &zero],
            65536.0,
        );
        ([0, 1, 2, 3].map(|i| (d[i] * 65536.0 + 0.5).floor() as i32), v)
    }

    /// Lays paints on a plane.
    pub fn on(&self, plane: Plane, l: Vec<P>) -> P {
        let key = match plane {
            Slope(y, z) => [6, y.to_bits(), z.to_bits()],
            Ground => [0; 3],
            Front => [1, 0, 0],
            Side => [2, 0, 0],
            Card => [3, 0, 0],
            Disc => [4, 0, 0],
            Free => [5, 0, 0],
        };
        let hit = self.0.borrow().bases.get(&key).copied();
        let (m, v) = hit.unwrap_or_else(|| {
            let b = self.basis(plane, &|_| 1.0, &|_| 1.0);
            self.0.borrow_mut().bases.insert(key, b);
            b
        });
        let l = self.layers(l);
        self.paint(Paint::Affine(m, v, l))
    }

    pub fn ground(&self, x: f64, y: f64, z: f64, l: Vec<P>) -> P {
        self.at(x, y, z, vec![self.on(Ground, l)])
    }

    /// Turns paints by `angle` degrees during one traffic loop.
    pub fn spin(&self, angle: f64, l: Vec<P>) -> P {
        let v = self.0.borrow_mut().vars.add(&[&|p| p.time * angle / 180.0], 16384.0).1.unwrap();
        let l = self.layers(l);
        self.paint(Paint::Rotate(v, l))
    }

    // ------------------------------------------------------------ building blocks

    /// Box standing on `at`; `deco` draws on the two visible walls.
    pub fn block(&self, q: usize, at: [f64; 3], size: [f64; 3], c: &str, top: Option<&str>, deco: Deco) -> Vec<P> {
        let ([x, y, z], [w, d, h], (fb, lr)) = (at, size, FACES[q]);
        let wall = |w: f64, shade: char| {
            let mut l = vec![self.fill(&[rect(-w / 2.0, 0.0, w / 2.0, h)], self.ink(c, shade))];
            l.extend(deco.iter().flat_map(|f| f(w, h)));
            l
        };
        let roof = self.fill(&[rect(-w / 2.0, -d / 2.0, w / 2.0, d / 2.0)], self.ink(top.unwrap_or(c), 't'));
        let sx = if lr == 'r' { w / 2.0 } else { -w / 2.0 };
        let sy = if fb == 'f' { -d / 2.0 } else { d / 2.0 };
        vec![
            self.at(x + sx, y, z, vec![self.on(Side, wall(d, lr))]),
            self.at(x, y + sy, z, vec![self.on(Front, wall(w, fb))]),
            self.ground(x, y, z + h, vec![roof]),
        ]
    }

    /// Windows of a wall `w` wide, some of them lit at night.
    pub fn windows(&self, cols: usize, floors: usize, seed: i64, w: f64) -> Vec<P> {
        let key = (cols, floors, w.round_ties_even() as i64, seed);
        if let Some(l) = self.0.borrow().windows.get(&key) {
            return l.clone();
        }
        let mut r = Rng::new(cols as i64 * 100 + seed);
        let (mut lit, mut dim) = (vec![], vec![]);
        let m = w * 0.09;
        let p = (w - 2.0 * m) / cols as f64;
        for i in 0..floors {
            for j in 0..cols {
                let (x, y) = (-w / 2.0 + m + j as f64 * p, i as f64 * FLOOR);
                let on = r.random() < 0.55;
                let pane = rect(x + p * 0.16, y + 13.0, x + p - p * 0.16, y + 37.0);
                if on { &mut lit } else { &mut dim }.push(pane);
            }
        }
        let l: Vec<P> = [(lit, "lit"), (dim, "dim")]
            .iter()
            .filter(|x| !x.0.is_empty())
            .map(|(z, n)| self.fill(z, self.ink(n, 't')))
            .collect();
        self.0.borrow_mut().windows.insert(key, l.clone());
        l
    }

    fn radial(&self, c: [u16; 2], p: [f64; 6]) -> P {
        self.paint(Paint::Radial(c, p.map(|v| v as i32)))
    }

    pub fn ball(&self, at: [f64; 3], r: f64, inner: u16, outer: u16, halo: bool) -> P {
        let mut l = vec![];
        if halo {
            let big = r * 2.3;
            let c = [self.ink("halo", 't'), self.ink("halo0", 't')];
            let p = self.radial(c, [0.0, 0.0, r * FINE * 0.8, 0.0, 0.0, big * FINE]);
            l.push(self.cut(&[disc(big)], p));
        }
        let p = self.radial([inner, outer], [-r * FINE * 0.35, r * FINE * 0.4, 0.0, 0.0, 0.0, r * FINE * 1.05]);
        l.push(self.cut(&[disc(r)], p));
        self.at(at[0], at[1], at[2], vec![self.on(Free, l)])
    }

    /// Cone, or a tapering column when `r2` is not zero.
    pub fn cone(&self, at: [f64; 3], r: f64, h: f64, c: &str, cap: Option<&str>, r2: f64) -> Vec<P> {
        let mut b = vec![
            self.fill(&[vec![(-r, 0.0), (-r2, h), (r2, h), (r, 0.0)]], self.ink(c, 'f')),
            self.fill(&[vec![(r * 0.12, 0.0), (r2 * 0.12, h), (r2, h), (r, 0.0)]], self.ink(c, 'r')),
        ];
        if let Some(cap) = cap {
            let snow = vec![
                (-r * 0.36, h * 0.64),
                (0.0, h),
                (r * 0.36, h * 0.64),
                (r * 0.18, h * 0.7),
                (0.0, h * 0.6),
                (-r * 0.18, h * 0.69),
            ];
            let dark = vec![(r * 0.04, h * 0.62), (0.0, h), (r * 0.36, h * 0.64), (r * 0.18, h * 0.7)];
            b.push(self.fill(&[snow], self.ink(cap, 't')));
            b.push(self.fill(&[dark], self.ink(cap, 'l')));
        }
        let half: Poly = (0..14)
            .rev()
            .map(|i| PI * i as f64 / 14.0 + 0.12)
            .map(|t| (r * t.sin(), -r * t.cos()))
            .collect();
        let foot = vec![self.fill(&[disc(r)], self.ink(c, 'f')), self.fill(&[half], self.ink(c, 'r'))];
        let mut l = vec![self.at(at[0], at[1], at[2], vec![self.on(Disc, foot), self.on(Card, b)])];
        if r2 > 40.0 {
            let top = self.fill(&[disc(r2)], self.ink(c, 't'));
            l.push(self.at(at[0], at[1], at[2] + h, vec![self.on(Disc, vec![top])]));
        }
        l
    }

    pub fn drum(&self, at: [f64; 3], r: f64, h: f64, c: &str, deco: Vec<P>) -> Vec<P> {
        let mut wall = vec![
            self.fill(&[rect(-r, 0.0, r, h)], self.ink(c, 'f')),
            self.fill(&[rect(r * 0.35, 0.0, r, h)], self.ink(c, 'l')),
            self.fill(&[rect(r * 0.75, 0.0, r, h)], self.ink(c, 'r')),
        ];
        wall.extend(deco);
        let foot = self.fill(&[disc(r)], self.ink(c, 'l'));
        let top = self.fill(&[disc(r)], self.ink(c, 't'));
        vec![
            self.at(at[0], at[1], at[2], vec![self.on(Disc, vec![foot]), self.on(Card, wall)]),
            self.at(at[0], at[1], at[2] + h, vec![self.on(Disc, vec![top])]),
        ]
    }

    pub fn tree(&self, x: f64, y: f64, k: f64, round: bool) -> Vec<P> {
        let trunk = |w: f64, h: f64| {
            let t = self.fill(&[rect(-w * k, 0.0, w * k, h * k)], self.ink("brown", 'l'));
            self.at(x, y, 0.0, vec![self.on(Card, vec![t])])
        };
        if round {
            let (a, b) = (self.ink("leaf", 't'), self.ink("pine", 'l'));
            return vec![trunk(14.0, 90.0), self.ball([x, y, 150.0 * k], 85.0 * k, a, b, false)];
        }
        let mut l = vec![trunk(13.0, 60.0)];
        l.extend(self.cone([x, y, 50.0 * k], 90.0 * k, 170.0 * k, "pine", None, 0.0));
        l.extend(self.cone([x, y, 140.0 * k], 66.0 * k, 150.0 * k, "pine", None, 0.0));
        l
    }

    pub fn lamp(&self, x: f64, y: f64) -> Vec<P> {
        let post = self.fill(&[rect(-6.0, 0.0, 6.0, 170.0)], self.ink("dark", 't'));
        let c = [self.ink("glow", 't'), self.ink("glow0", 't')];
        let p = self.radial(c, [0.0, 0.0, 0.0, 0.0, 0.0, 110.0 * FINE]);
        let light = vec![self.cut(&[disc(110.0)], p), self.fill(&[disc(18.0)], self.ink("lamp", 't'))];
        vec![
            self.at(x, y, 0.0, vec![self.on(Card, vec![post])]),
            self.at(x, y, 176.0, vec![self.on(Free, light)]),
        ]
    }

    pub fn shadow(&self, x: f64, y: f64, w: f64, d: f64, e: f64) -> P {
        let (w, d, f) = (w / 2.0, d / 2.0, e * 0.7);
        let p = vec![(-w, -d), (-w, d), (-w + e, d + f), (w + e, d + f), (w + e, -d + f), (w, -d)];
        self.ground(x, y, 0.0, vec![self.fill(&[p], self.ink("shadow", 't'))])
    }

    pub fn house(&self, q: usize, at: [f64; 2], [w, d, h]: [f64; 3], c: &str, roof: &str, rise: f64) -> Vec<P> {
        let ([x, y], (fb, lr)) = (at, FACES[q]);
        let s = if fb == 'f' { 1.0 } else { -1.0 };
        let over = 26.0;
        let deco = |w: f64, h: f64| {
            vec![
                self.fill(&[rect(-w * 0.34, h * 0.3, -w * 0.12, h * 0.75)], self.ink("lit", 't')),
                self.fill(&[rect(w * 0.12, h * 0.3, w * 0.34, h * 0.75)], self.ink("lit", 't')),
                self.fill(&[rect(-w * 0.07, 0.0, w * 0.07, h * 0.62)], self.ink("brown", 't')),
            ]
        };
        let mut l = self.block(q, [x, y, 0.0], [w, d, h], c, None, Some(&deco));
        l.pop();
        let gable = self.fill(&[vec![(-d / 2.0, 0.0), (0.0, rise), (d / 2.0, 0.0)]], self.ink(c, lr));
        let side = if lr == 'r' { w / 2.0 } else { -w / 2.0 };
        l.push(self.at(x + side, y, h, vec![self.on(Side, vec![gable])]));
        let len = (d / 2.0).hypot(rise);
        let e = 1.0 + over / len * 1.2;
        for (dir, near) in [(s, s < 0.0), (-s, s > 0.0)] {
            let r = rect(-w / 2.0 - over, 0.0, w / 2.0 + over, len * e);
            let r = self.fill(&[r], self.ink(roof, if near { 't' } else { 'l' }));
            let plane = Slope(dir * d / 2.0 / len, -rise / len);
            l.push(self.at(x, y, h + rise, vec![self.on(plane, vec![r])]));
        }
        l
    }

    pub fn pole(&self, x: f64, y: f64, h: f64, c: &str, flag: Option<&str>) -> P {
        let mut l = vec![self.fill(&[rect(-5.0, 0.0, 5.0, h)], self.ink(c, 't'))];
        l.extend(flag.map(|f| self.fill(&[rect(5.0, h - 70.0, 90.0, h)], self.ink(f, 't'))));
        self.at(x, y, 0.0, vec![self.on(Card, l)])
    }

    /// The two visible sides of the ground slab.
    pub fn slab(&self, q: usize, c: &str) -> Vec<P> {
        let (fb, lr) = FACES[q];
        let side = |shade| vec![self.fill(&[rect(-502.0, 0.0, 502.0, 70.0)], self.ink(c, shade))];
        let x = if lr == 'r' { 500.0 } else { -500.0 };
        let y = if fb == 'f' { -500.0 } else { 500.0 };
        vec![
            self.at(x, 0.0, -70.0, vec![self.on(Side, side(lr))]),
            self.at(0.0, y, -70.0, vec![self.on(Front, side(fb))]),
        ]
    }

    /// Cars drive exactly one tile per loop. Each is cut off at the edges of its tile, where the neighbour's copy
    /// continues it, so that no car ever hangs over the end of a line.
    pub fn cars(&self, q: usize) -> Vec<P> {
        let lane = |y: f64, c: &str, dir: f64| -> Item {
            let mut l = vec![];
            for leaving in [false, true] {
                l.extend(self.car(q, y, c, dir, leaving));
            }
            (0.0, y, l)
        };
        sorted(q, vec![lane(-392.0, "red", 1.0), lane(-262.0, "cream", -1.0)])
    }

    fn car(&self, q: usize, y: f64, c: &str, dir: f64, leaving: bool) -> Vec<P> {
        const HALF: f64 = 95.0;
        let (fb, lr) = FACES[q];
        // Where the middle of the car is along its way across the tile, which runs from -500 to 500.
        let mid = move |t: f64| 1000.0 * t + if leaving { 500.0 - HALF } else { -500.0 - HALF };
        let one = |_: &Pose| 1.0;
        let part = |x: f64, z: f64, [w, d, h]: [f64; 3], c: &str, top: &str| {
            // The box is cut at both ends of the tile; what is left reaches from `end(t, -1)` to `end(t, 1)`.
            let end = move |t: f64, side: f64| (mid(t) + dir * x + side * w / 2.0).clamp(-500.0, 500.0);
            let long = move |t: f64| (end(t, 1.0) - end(t, -1.0)) / w;
            // An end wall keeps its size while any of the box is left. An arriving one is still hidden at the first touch.
            let shown = move |t: f64| if long(if leaving { t - 0.001 } else { t }) > 1e-6 { 1.0 } else { 0.0 };
            let place = |side: f64, dy: f64, z: f64, plane: Plane, r: Poly, ink: u16| {
                let s = self.shift(|p| dir * (end(p.time, 1.0) + end(p.time, -1.0) + side * dir * long(p.time) * w) / 2.0, y + dy, z);
                let b = if matches!(plane, Side) {
                    self.basis(plane, &|p| shown(p.time), &|p| shown(p.time))
                } else {
                    self.basis(plane, &|p| long(p.time), &one)
                };
                let face = self.paint(Paint::Affine(b.0, b.1, self.fill(&[r], ink)));
                self.moved(s, vec![face])
            };
            let side = if lr == 'r' { 1.0 } else { -1.0 };
            let sy = if fb == 'f' { -d / 2.0 } else { d / 2.0 };
            [
                place(side, 0.0, z, Side, rect(-d / 2.0, 0.0, d / 2.0, h), self.ink(c, lr)),
                place(0.0, sy, z, Front, rect(-w / 2.0, 0.0, w / 2.0, h), self.ink(c, fb)),
                place(0.0, 0.0, z + h, Ground, rect(-w / 2.0, -d / 2.0, w / 2.0, d / 2.0), self.ink(top, 't')),
            ]
        };
        let mut l = part(0.0, 16.0, [2.0 * HALF, 92.0, 46.0], c, c).to_vec();
        l.extend(part(-12.0 * dir, 62.0, [104.0, 80.0, 38.0], "dark", c));
        l
    }

    // ------------------------------------------------------------ glyphs

    pub fn use_glyph(&self, name: &str) -> P {
        let g = self.0.borrow().glyphs[name];
        self.paint(Paint::Use(g as u16))
    }

    pub fn glyph(&self, name: &str, l: Vec<P>, height: f64, advance: usize) {
        let paint = self.layers(l);
        let s = &mut *self.0.borrow_mut();
        let glyph = s.out.add(&[], advance);
        s.glyphs.insert(name.into(), glyph);
        let up = 900.max((height * 0.96 + 720.0) as i32);
        s.roots.push(Root { glyph, paint, clip: [-830, -700, 830, up] });
    }

    /// Runs `f` with the colours a model brings along; its errors carry the model's name.
    pub fn with_colors<T>(&self, model: &str, colors: HashMap<String, String>, f: impl FnOnce() -> T) -> crate::Result<T> {
        self.0.borrow_mut().model = Some((model.into(), colors));
        let r = f();
        let s = &mut *self.0.borrow_mut();
        s.model = None;
        s.error.take().map_or(Ok(r), Err)
    }

    /// All glyphs get one clip box. Browsers draw the glyphs of a line in several passes, picked by the size of the clip
    /// box: small ones as cached images first, large ones as shapes later. With boxes of different heights a tower far
    /// away is painted over the low tile in front of it, side wall and all. One box means one pass, in text order.
    pub fn finish(self) -> crate::Result<Parts> {
        let mut s = self.0.into_inner();
        let top = s.roots.iter().map(|r| r.clip[3]).fold(CLIP_TOP, i32::max);
        s.roots.iter_mut().for_each(|r| r.clip[3] = top);
        if let Some(e) = s.error {
            return Err(e);
        }
        Ok(Parts {
            colr: s.paints.colr(&s.roots, &s.vars.write()?)?,
            out: s.out,
            palettes: s.palettes,
            glyphs: s.glyphs,
        })
    }
}
