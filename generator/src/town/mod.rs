//! Glyphtown: a font whose text becomes one street that turns as a whole.
//!
//! Every character is a tile. Cursive anchors that follow the yaw axis keep tiles joined, and a feature variation
//! swaps in the paint order for the quarter turn being shown.
mod city;
mod layout;
mod paint;
mod rng;
mod space;

use crate::font;
use crate::project::{self, Model};
use crate::sfnt::{finish, Font, Info, W};
use crate::stack::Options;
use crate::Result;
use city::{circle, disc, front, rect, sorted, City, Deco, Item, Plane, Tile, FLOOR, PLOT, TILE};
use paint::P;
use rng::Rng;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::f64::consts::PI;

pub struct Town {
    pub font: Font,
    /// Words the page must keep together, longest first.
    pub tokens: Vec<String>,
    pub glyphs: usize,
    pub chars: usize,
}

/// Characters shown as a certain place.
const CHARS: [(&str, &str); 37] = [
    ("church", "堂"),
    ("castle", "城堡"),
    ("lighthouse", "灯"),
    ("factory", "厂"),
    ("stadium", "场"),
    ("tent", "帐"),
    ("farm", "田农"),
    ("school", "校学"),
    ("hospital", "医"),
    ("museum", "馆"),
    ("station", "站"),
    ("monument", "碑"),
    ("beach", "沙滩"),
    ("volcano", "火"),
    ("cloud", "云"),
    ("bridge", "桥"),
    ("island", "岛"),
    ("lou", "楼樓厦"),
    ("pagoda", "塔寺庙阁宫"),
    ("wheel", "轮"),
    ("mill", "风風"),
    ("mountain", "山峰岭岳"),
    ("sun", "日阳陽"),
    ("moon", "月"),
    ("shop", "店市"),
    ("house0", "家"),
    ("house1", "房"),
    ("house2", "屋"),
    ("house3", "村"),
    ("park0", "树林木森"),
    ("park1", "花"),
    ("park2", "草园春"),
    ("park3", "叶秋"),
    ("plaza", "路\u{3000} 广"),
    ("river", "河江"),
    ("sea", "海湖"),
    ("flow", "流水溪川"),
];
/// Punctuation becomes parks.
const MARKS: &str = "，。、！？；：,.!?;:-—…“”‘’\"'()（）《》·~";

const WORDS: &str = "mountain=mountain hill=mountain river=river canal=river sea=sea ocean=sea lake=sea harbor=sea water=flow \
stream=flow sun=sun moon=moon pagoda=pagoda temple=pagoda wheel=wheel windmill=mill mill=mill forest=park0 tree=park0 wood=park0 \
garden=park1 flower=park1 park=park2 grass=park2 field=park3 house=house0 home=house1 cottage=house2 village=house3 shop=shop \
store=shop market=shop plaza=plaza square=plaza church=church chapel=church castle=castle fort=castle lighthouse=lighthouse \
factory=factory stadium=stadium arena=stadium circus=tent tent=tent farm=farm barn=farm school=school hospital=hospital \
museum=museum library=museum bank=museum station=station train=station monument=monument statue=monument beach=beach \
volcano=volcano cloud=cloud bridge=bridge island=island";
const PHRASES: &str = "摩天轮=wheel 风车=mill 太阳=sun 月亮=moon 灯塔=lighthouse 火山=volcano 教堂=church 城堡=castle 医院=hospital \
学校=school 车站=station 工厂=factory 博物馆=museum 体育场=stadium 沙滩=beach 马戏=tent 农场=farm 森林=park0 花园=park1 公园=park2";
const WATER: [&str; 5] = ["river", "sea", "flow", "bridge", "island"];

const FAMILY: &str = "Glyphtown";
const COPYRIGHT: &str = "Copyright 2026 The Glyphtown Project Authors (https://github.com/QirongWu625/Glyphtown)";
const LICENSE: &str = "This Font Software is licensed under the SIL Open Font License, Version 1.1. This license is available with a FAQ at: https://openfontlicense.org";

/// Sets a value, keeping the place of a key that is already there.
fn put(l: &mut Vec<(String, String)>, k: String, v: String) {
    match l.iter_mut().find(|x| x.0 == k) {
        Some(x) => x.1 = v,
        None => l.push((k, v)),
    }
}

fn table(s: &str) -> Vec<(String, String)> {
    s.split_whitespace().filter_map(|p| p.split_once('=')).map(|(a, b)| (a.into(), b.into())).collect()
}

struct Builder {
    c: City,
    /// Glyph names that have a version per quarter turn.
    names: Vec<String>,
}

fn quarter(name: &str, q: usize) -> String {
    if q == 0 { name.into() } else { format!("{name}.q{q}") }
}

impl Builder {
    fn emit(&mut self, name: &str, height: f64, make: impl Fn(&City, usize) -> Vec<P>) {
        for q in 0..4 {
            let l = make(&self.c, q);
            self.c.glyph(&quarter(name, q), l, height, TILE as usize);
        }
        self.names.push(name.into());
    }

    /// A tile on open land or, when `town`, on paving with a street lamp.
    fn tile(&mut self, name: &str, town: bool, make: impl Fn(&City, usize) -> Tile) {
        let ground = if town { "_town" } else { "_land" };
        for q in 0..4 {
            let c = &self.c;
            let (shadow, body, height) = make(c, q);
            let mut items: Vec<Item> = vec![(0.0, PLOT, body)];
            if town {
                items.extend(c.lamp(430.0, -130.0).into_iter().map(|p| (420.0, -140.0, vec![p])));
            }
            let body = [vec![shadow], sorted(q, items)].concat();
            let cars = vec![c.use_glyph(&format!("_cars{q}"))];
            let mut l = vec![c.use_glyph(&format!("{ground}{q}"))];
            l.extend(if front(q) { [body, cars] } else { [cars, body] }.concat());
            c.glyph(&quarter(name, q), l, height, TILE as usize);
        }
        self.names.push(name.into());
    }
}

// ---------------------------------------------------------------- buildings

fn tower(c: &City, q: usize, n: usize, style: usize) -> Tile {
    let h = n as f64 * FLOOR;
    let color = ["coral", "cream", "teal", "blue", "mustard", "white", "plum", "pink"][style];
    let y = PLOT;
    let seed = style as i64;
    let (w, mut l) = match style {
        2 | 6 => {
            let a = ((n as f64 * 0.6) as usize).max(1);
            let (b, base) = (n - a, a as f64 * FLOOR);
            let mut l = c.block(q, [0.0, y, 0.0], [560.0, 480.0, base], color, None, Some(&|w, _| c.windows(5, a, seed, w)));
            if b > 0 {
                let size = [360.0, 320.0, b as f64 * FLOOR];
                l.extend(c.block(q, [0.0, y, base], size, color, None, Some(&|w, _| c.windows(3, b, seed + 1, w))));
            }
            (560.0, l)
        }
        5 => {
            let r = 230.0;
            let strips = (0..7)
                .map(|i| {
                    let t = (22.0 * i as f64 - 66.0).to_radians();
                    let (x, w) = (r * t.sin(), r * 0.085 * t.cos());
                    c.fill(&[rect(x - w, 24.0, x + w, (h - 22.0).max(30.0))], c.ink(["lit", "dim"][i % 2], 't'))
                })
                .collect();
            (440.0, c.drum([0.0, y, 0.0], r, h, "white", strips))
        }
        _ => {
            let (w, d) = match style {
                0 => (520.0, 460.0),
                1 => (460.0, 460.0),
                3 => (400.0, 400.0),
                4 => (600.0, 400.0),
                _ => (440.0, 500.0),
            };
            let cols = if w > 420.0 { 4 } else { 3 };
            (w, c.block(q, [0.0, y, 0.0], [w, d, h], color, None, Some(&|w, _| c.windows(cols, n, seed, w))))
        }
    };
    if n > 6 {
        l.extend(c.block(q, [-40.0, y + 20.0, h], [130.0, 110.0, 40.0], "grey", None, None));
    }
    if n >= 24 {
        let mast = c.fill(&[rect(-6.0, 0.0, 6.0, 200.0)], c.ink("dark", 't'));
        l.push(c.at(60.0, y, h, vec![c.on(Plane::Card, vec![mast])]));
        l.push(beacon(c, [60.0, y, h + 200.0], 16.0));
    }
    (c.shadow(0.0, y, w, 440.0, 90.0), l, h + 260.0)
}

fn beacon(c: &City, at: [f64; 3], r: f64) -> P {
    c.at(at[0], at[1], at[2], vec![c.on(Plane::Free, vec![c.fill(&[disc(r)], c.ink("beacon", 't'))])])
}

fn landmark(c: &City, q: usize) -> Tile {
    let mut l = vec![];
    let mut z = 0.0;
    for (w, d, floors, cols, seed) in [(560.0, 520.0, 14, 5, 3), (430.0, 400.0, 14, 4, 4), (300.0, 280.0, 10, 3, 5)] {
        let h = floors as f64 * FLOOR;
        l.extend(c.block(q, [0.0, PLOT, z], [w, d, h], "teal", None, Some(&|w, _| c.windows(cols, floors, seed, w))));
        z += h;
    }
    l.extend(c.cone([0.0, PLOT, z], 110.0, 330.0, "gold", None, 0.0));
    l.push(beacon(c, [0.0, PLOT, z + 330.0], 18.0));
    (c.shadow(0.0, PLOT, 560.0, 500.0, 90.0), l, z + 420.0)
}

fn pagoda(c: &City, q: usize) -> Tile {
    let (mut l, mut z) = (vec![], 0.0);
    let lit = |w: f64, _: f64| {
        vec![c.fill(&[rect(-w * 0.3, 18.0, -w * 0.08, 72.0), rect(w * 0.08, 18.0, w * 0.3, 72.0)], c.ink("lit", 't'))]
    };
    for i in 0..6 {
        let w = 430.0 - i as f64 * 50.0;
        l.extend(c.block(q, [0.0, PLOT, z], [w, w, 95.0], "red", None, Some(&lit)));
        z += 95.0;
        l.extend(c.block(q, [0.0, PLOT, z], [w + 110.0, w + 110.0, 22.0], "teal", None, None));
        z += 22.0;
    }
    l.extend(c.cone([0.0, PLOT, z], 40.0, 150.0, "gold", None, 0.0));
    (c.shadow(0.0, PLOT, 440.0, 440.0, 90.0), l, z + 200.0)
}

fn wheel(c: &City, q: usize) -> Tile {
    let s = if front(q) { 1.0 } else { -1.0 };
    let (z, r) = (540.0, 430.0);
    let eighths = || (0..8).map(|i| i as f64 * PI / 4.0);
    let spokes: Vec<_> = eighths()
        .map(|t| {
            let (x, y) = (t.cos(), t.sin());
            let p = |d: f64, w: f64| (x * d - y * w, y * d + x * w);
            vec![p(30.0, 4.0), p(r, 4.0), p(r, -4.0), p(30.0, -4.0)]
        })
        .collect();
    let mut hole = circle(r - 18.0, 0.0, 0.0, 48);
    hole.reverse();
    let ring = [circle(r, 0.0, 0.0, 48), hole];
    let rim = || vec![c.fill(&ring, c.ink("coral", 't')), c.fill(&spokes, c.ink("white", 'l'))];
    let cabins = |r2: f64, n: usize| eighths().map(|t| circle(r2, r * t.cos(), r * t.sin(), n)).collect::<Vec<_>>();
    let cab = |color: &str, shade: char| vec![c.fill(&cabins(46.0, 18), c.ink(color, shade))];
    let leg = |y: f64, shade: char| {
        let p = [
            vec![(-250.0, 0.0), (-12.0, z), (12.0, z), (-215.0, 0.0)],
            vec![(250.0, 0.0), (215.0, 0.0), (-12.0, z), (12.0, z)],
        ];
        c.at(0.0, y, 0.0, vec![c.on(Plane::Front, vec![c.fill(&p, c.ink("blue", shade))])])
    };
    let disk = |y: f64, l: Vec<P>| c.at(0.0, y, z, vec![c.on(Plane::Front, vec![c.spin(45.0, l)])]);
    let mut lamps = cabins(20.0, 12);
    lamps.push(disc(34.0));
    let near = [rim(), cab("mustard", 't'), vec![c.fill(&lamps, c.ink("lit", 't'))]].concat();
    let l = vec![
        leg(PLOT + 75.0 * s, 'r'),
        disk(PLOT + 42.0 * s, [rim(), cab("coral", 'r')].concat()),
        disk(PLOT + 14.0 * s, cab("coral", 'l')),
        disk(PLOT - 14.0 * s, cab("mustard", 'l')),
        disk(PLOT - 42.0 * s, near),
        leg(PLOT - 75.0 * s, 'f'),
    ];
    (c.shadow(0.0, PLOT, 520.0, 160.0, 90.0), l, 1100.0)
}

fn mill(c: &City, q: usize) -> Tile {
    let z = 520.0;
    let blades: Vec<_> = (0..4)
        .map(|i| {
            let t = i as f64 * PI / 2.0;
            [(360.0, -10.0), (360.0, 70.0), (20.0, 70.0), (20.0, -10.0)]
                .map(|(x, y): (f64, f64)| (x * t.cos() - y * t.sin(), x * t.sin() + y * t.cos()))
                .to_vec()
        })
        .collect();
    let arms = vec![c.fill(&blades, c.ink("cream", 't')), c.fill(&[disc(30.0)], c.ink("brown", 't'))];
    let arms = vec![c.at(0.0, PLOT - 150.0, z, vec![c.on(Plane::Front, vec![c.spin(90.0, arms)])])];
    let mut body = c.cone([0.0, PLOT, 0.0], 190.0, z, "white", None, 115.0);
    body.extend(c.cone([0.0, PLOT, z], 135.0, 120.0, "red", None, 0.0));
    let l = if front(q) { [body, arms] } else { [arms, body] }.concat();
    (c.shadow(0.0, PLOT, 300.0, 300.0, 90.0), l, 1000.0)
}

/// Flowers, and up to six trees.
fn garden(c: &City, q: usize, seed: i64, trees: usize) -> (P, Vec<P>) {
    let mut r = Rng::new(seed);
    let flowers: Vec<(f64, f64)> = (0..34).map(|_| (r.uniform(-440.0, 440.0), r.uniform(-110.0, 450.0))).collect();
    let spots = [(-330.0, 330.0), (300.0, 360.0), (-60.0, 250.0), (330.0, 40.0), (-340.0, 0.0), (40.0, 0.0)];
    let items = spots[..trees]
        .iter()
        .map(|&(x, y)| {
            let (dx, k, round) = (r.uniform(-30.0, 30.0), r.uniform(0.8, 1.25), r.random() < 0.5);
            (x, y, c.tree(x + dx, y, k, round))
        })
        .collect();
    let beds = ["pink", "mustard", "white"]
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let p: Vec<_> = flowers.iter().skip(i).step_by(3).map(|f| circle(15.0, f.0, f.1, 8)).collect();
            c.fill(&p, c.ink(n, 't'))
        })
        .collect();
    (c.ground(0.0, 0.0, 0.0, beds), sorted(q, items))
}

fn sky(c: &City, q: usize, inner: &str, outer: &str, z: f64) -> Tile {
    let ball = c.ball([0.0, PLOT, z], 215.0, c.ink(inner, 't'), c.ink(outer, 't'), true);
    let l = sorted(
        q,
        vec![
            (-330.0, 330.0, c.tree(-330.0, 330.0, 1.0, false)),
            (330.0, 380.0, c.tree(330.0, 380.0, 0.9, true)),
            (0.0, 100.0, vec![ball]),
        ],
    );
    (garden(c, q, 4, 2).0, l, z + 500.0)
}

fn places(b: &mut Builder) {
    let y = PLOT;
    b.tile("lou", true, landmark);
    for i in 0..26usize {
        let style = [0, 3, 7, 4, 1, 5, 2, 6][i % 8];
        b.tile(&format!("L{}", (b'A' + i as u8) as char), true, |c, q| tower(c, q, 2 * (i + 1), style));
    }
    b.tile("pagoda", false, pagoda);
    b.tile("wheel", false, wheel);
    b.tile("mill", false, mill);
    b.tile("mountain", false, |c, q| {
        let l = vec![
            (-120.0, 190.0, c.cone([-110.0, 170.0, 0.0], 320.0, 820.0, "rock", Some("snow"), 0.0)),
            (270.0, 60.0, c.cone([265.0, 40.0, 0.0], 210.0, 460.0, "rock", Some("snow"), 0.0)),
            (-330.0, -70.0, c.tree(-360.0, -70.0, 0.8, false)),
            (60.0, -100.0, c.tree(40.0, -105.0, 0.7, false)),
        ];
        (c.shadow(0.0, y, 700.0, 400.0, 60.0), sorted(q, l), 900.0)
    });
    b.tile("sun", false, |c, q| sky(c, q, "sun", "sun2", 720.0));
    b.tile("moon", false, |c, q| sky(c, q, "moon", "sun", 760.0));
    let houses = [
        ("cream", "coral"),
        ("white", "teal"),
        ("pink", "plum"),
        ("mustard", "brown"),
        ("blue", "dark"),
        ("coral", "brown"),
    ];
    for (i, (wall, roof)) in houses.into_iter().enumerate() {
        b.tile(&format!("house{i}"), false, |c, q| {
            let h = 190.0 + 20.0 * (i % 3) as f64;
            let l = vec![
                (-40.0, y, c.house(q, [-40.0, y + 20.0], [430.0, 330.0, h], wall, roof, 130.0)),
                (340.0, -60.0, c.tree(360.0, -70.0, 0.75, i % 2 == 1)),
                (-400.0, 430.0, c.tree(-400.0, 430.0, 0.8, i % 2 == 0)),
            ];
            (c.shadow(-40.0, y, 430.0, 330.0, 60.0), sorted(q, l), 420.0)
        });
    }
    b.tile("shop", true, |c, q| {
        let deco = |w: f64, _: f64| {
            let stripe = |i: usize| -w * 0.46 + i as f64 * w * 0.92 / 8.0;
            let half = |i: usize| -w * 0.46 + (i as f64 + 0.5) * w * 0.92 / 8.0;
            let stripes: Vec<_> = (0..8).map(|i| rect(stripe(i), 140.0, half(i), 200.0)).collect();
            vec![
                c.fill(&[rect(-w * 0.42, 40.0, w * 0.42, 130.0)], c.ink("lit", 't')),
                c.fill(&[rect(-w * 0.46, 140.0, w * 0.46, 200.0)], c.ink("coral", 't')),
                c.fill(&stripes, c.ink("white", 't')),
            ]
        };
        let l = c.block(q, [0.0, y, 0.0], [600.0, 420.0, 230.0], "cream", Some("white"), Some(&deco));
        (c.shadow(0.0, y, 600.0, 400.0, 60.0), l, 300.0)
    });
    for (i, trees) in [6, 3, 4, 5].into_iter().enumerate() {
        b.tile(&format!("park{i}"), false, |c, q| {
            let (beds, l) = garden(c, q, i as i64 + 9, trees);
            (beds, l, 500.0)
        });
    }
    b.tile("plaza", true, |c, q| {
        let pool = vec![c.fill(&[disc(230.0)], c.ink("white", 'l')), c.fill(&[disc(190.0)], c.ink("water", 't'))];
        let mut l = c.drum([0.0, y, 0.0], 60.0, 70.0, "white", vec![]);
        l.push(c.ball([0.0, y, 120.0], 40.0, c.ink("foam", 't'), c.ink("water", 't'), false));
        let lamps = [(-380.0, -90.0), (380.0, 400.0)].map(|(x, y)| (x, y, c.lamp(x, y)));
        l.extend(sorted(q, lamps.into()));
        (c.ground(0.0, y, 0.0, pool), l, 400.0)
    });
}

fn landmarks(b: &mut Builder) {
    let y = PLOT;
    b.tile("church", false, |c, q| {
        let steeple = [
            c.block(q, [180.0, y + 20.0, 0.0], [130.0, 130.0, 430.0], "white", None, None),
            c.cone([180.0, y + 20.0, 430.0], 96.0, 230.0, "dark", None, 0.0),
        ];
        let l = vec![
            (-70.0, y, c.house(q, [-70.0, y + 20.0], [360.0, 290.0, 210.0], "white", "dark", 150.0)),
            (180.0, y, steeple.concat()),
            (-380.0, -60.0, c.tree(-380.0, -60.0, 0.8, true)),
        ];
        (c.shadow(-40.0, y, 480.0, 300.0, 60.0), sorted(q, l), 760.0)
    });
    b.tile("castle", false, |c, q| {
        let mut l = vec![(0.0, y, c.block(q, [0.0, y, 0.0], [430.0, 430.0, 190.0], "rock", Some("grey"), None))];
        for (sx, sy) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
            let (x, y) = (sx * 215.0, y + sy * 215.0);
            let mut t = c.drum([x, y, 0.0], 78.0, 300.0, "rock", vec![]);
            t.extend(c.cone([x, y, 300.0], 92.0, 150.0, "red", None, 0.0));
            l.push((x, y, t));
        }
        let mut keep = c.block(q, [0.0, y, 190.0], [150.0, 150.0, 170.0], "rock", Some("grey"), None);
        keep.push(c.pole(0.0, y, 560.0, "dark", Some("red")));
        l.push((0.0, y + 1.0, keep));
        (c.shadow(0.0, y, 520.0, 520.0, 70.0), sorted(q, l), 700.0)
    });
    b.tile("lighthouse", false, |c, _| {
        let l = [
            c.cone([0.0, y, 0.0], 135.0, 560.0, "white", None, 78.0),
            c.cone([0.0, y, 150.0], 120.0, 140.0, "red", None, 106.0),
            c.cone([0.0, y, 400.0], 95.0, 110.0, "red", None, 84.0),
            c.drum([0.0, y, 560.0], 62.0, 66.0, "dark", vec![]),
            vec![c.ball([0.0, y, 598.0], 36.0, c.ink("lamp", 't'), c.ink("gold", 't'), true)],
            c.cone([0.0, y, 630.0], 74.0, 90.0, "red", None, 0.0),
        ];
        (c.shadow(0.0, y, 260.0, 260.0, 70.0), l.concat(), 900.0)
    });
    let puff = |c: &City, x: f64, y: f64, z: f64, r: f64, shade: &str| c.ball([x, y, z], r, c.ink("white", 't'), c.ink(shade, 't'), false);
    b.tile("factory", true, |c, q| {
        let hall = c.block(q, [-30.0, y, 0.0], [540.0, 400.0, 200.0], "grey", Some("white"), Some(&|w, _| c.windows(4, 3, 9, w)));
        let mut stack = c.drum([170.0, y + 80.0, 200.0], 46.0, 330.0, "coral", vec![]);
        stack.push(puff(c, 190.0, y + 80.0, 610.0, 62.0, "grey"));
        stack.push(puff(c, 240.0, y + 80.0, 700.0, 84.0, "grey"));
        let l = vec![
            (-30.0, y, hall),
            (170.0, y + 81.0, stack),
            (40.0, y + 80.0, c.drum([40.0, y + 80.0, 200.0], 46.0, 240.0, "coral", vec![])),
        ];
        (c.shadow(-30.0, y, 540.0, 400.0, 60.0), sorted(q, l), 820.0)
    });
    b.tile("stadium", true, |c, _| {
        let gates: Vec<_> = (0..12).map(|i| -300.0 + i as f64 * 50.0).map(|x| rect(x + 14.0, 30.0, x + 36.0, 95.0)).collect();
        let mut l = c.drum([0.0, y, 0.0], 300.0, 120.0, "white", vec![c.fill(&gates, c.ink("dim", 't'))]);
        let field = vec![
            c.fill(&[disc(250.0)], c.ink("grey", 't')),
            c.fill(&[rect(-170.0, -100.0, 170.0, 100.0)], c.ink("leaf", 't')),
            c.fill(&[rect(-3.0, -100.0, 3.0, 100.0)], c.ink("white", 't')),
        ];
        l.push(c.ground(0.0, y, 121.0, field));
        (c.shadow(0.0, y, 600.0, 600.0, 50.0), l, 320.0)
    });
    b.tile("tent", false, |c, _| {
        let stripes: Vec<_> = (0..6).map(|i| -240.0 + i as f64 * 80.0).map(|x| rect(x, 0.0, x + 40.0, 90.0)).collect();
        let mut l = c.drum([0.0, y, 0.0], 240.0, 90.0, "white", vec![c.fill(&stripes, c.ink("red", 'f'))]);
        l.extend(c.cone([0.0, y, 90.0], 250.0, 260.0, "red", Some("white"), 0.0));
        l.push(c.pole(0.0, y, 460.0, "dark", Some("gold")));
        (c.shadow(0.0, y, 480.0, 480.0, 50.0), l, 600.0)
    });
    b.tile("farm", false, |c, q| {
        let rows: Vec<_> = (0..6).map(|i| i as f64 * 100.0).map(|d| rect(-470.0, d - 130.0, 470.0, d - 80.0)).collect();
        let mut silo = c.drum([250.0, y + 160.0, 0.0], 72.0, 290.0, "white", vec![]);
        silo.extend(c.cone([250.0, y + 160.0, 290.0], 78.0, 80.0, "grey", None, 0.0));
        let l = vec![
            (-220.0, y + 130.0, c.house(q, [-220.0, y + 130.0], [280.0, 230.0, 170.0], "red", "brown", 110.0)),
            (250.0, y + 160.0, silo),
            (300.0, -80.0, c.tree(300.0, -80.0, 0.7, true)),
        ];
        (c.ground(0.0, y, 0.0, vec![c.fill(&rows, c.ink("mustard", 't'))]), sorted(q, l), 520.0)
    });
    b.tile("school", true, |c, q| {
        let at = [0.0, y + 30.0, 0.0];
        let hall = c.block(q, at, [600.0, 340.0, 190.0], "mustard", Some("coral"), Some(&|w, _| c.windows(6, 4, 5, w)));
        let l = vec![(0.0, y + 30.0, hall), (-360.0, -100.0, vec![c.pole(-360.0, -100.0, 330.0, "dark", Some("red"))])];
        (c.shadow(0.0, y + 30.0, 600.0, 340.0, 60.0), sorted(q, l), 420.0)
    });
    b.tile("hospital", true, |c, q| {
        let deco = |w: f64, h: f64| {
            let mut l = c.windows(4, 6, 2, w);
            let cross = [rect(-16.0, h - 88.0, 16.0, h - 14.0), rect(-42.0, h - 64.0, 42.0, h - 38.0)];
            l.push(c.fill(&cross, c.ink("beacon", 't')));
            l
        };
        let l = c.block(q, [0.0, y, 0.0], [500.0, 420.0, 6.0 * FLOOR + 100.0], "white", None, Some(&deco));
        (c.shadow(0.0, y, 500.0, 420.0, 70.0), l, 560.0)
    });
    b.tile("museum", true, |c, q| {
        let columns = |w: f64, h: f64| {
            let x = |i: f64| -w / 2.0 + w * i / 7.0;
            let p: Vec<_> = (0..7).map(|i| i as f64).map(|i| rect(x(i + 0.3), 0.0, x(i + 0.7), h)).collect();
            vec![c.fill(&p, c.ink("white", 't'))]
        };
        let l = [
            c.block(q, [0.0, y, 0.0], [600.0, 440.0, 30.0], "white", None, None),
            c.block(q, [0.0, y, 30.0], [520.0, 360.0, 190.0], "cream", None, Some(&columns)),
            c.block(q, [0.0, y, 220.0], [570.0, 410.0, 36.0], "white", None, None),
        ];
        (c.shadow(0.0, y, 600.0, 440.0, 50.0), l.concat(), 360.0)
    });
    b.tile("station", true, |c, q| {
        let sleepers: Vec<_> = (0..13).map(|i| -480.0 + i as f64 * 80.0).map(|x| rect(x, -58.0, x + 10.0, 58.0)).collect();
        let track = vec![
            c.fill(&[rect(-502.0, -50.0, 502.0, -38.0), rect(-502.0, 38.0, 502.0, 50.0)], c.ink("dark", 't')),
            c.fill(&sleepers, c.ink("brown", 't')),
        ];
        let at = [0.0, y + 150.0, 0.0];
        let hall = c.block(q, at, [640.0, 220.0, 150.0], "cream", Some("coral"), Some(&|w, _| c.windows(6, 2, 3, w)));
        let pane = |w: f64, _: f64| vec![c.fill(&[rect(-w * 0.38, 34.0, w * 0.38, 66.0)], c.ink("lit", 't'))];
        let mut l = vec![(0.0, y + 150.0, hall)];
        for (x, color) in [(-230.0, "blue"), (0.0, "blue"), (230.0, "red")] {
            let car = c.block(q, [x, y - 150.0, 12.0], [210.0, 84.0, 84.0], color, Some("white"), Some(&pane));
            l.push((x, y - 150.0, car));
        }
        (c.ground(0.0, y - 150.0, 0.0, track), sorted(q, l), 380.0)
    });
    b.tile("monument", true, |c, q| {
        let l = [
            c.block(q, [0.0, y, 0.0], [240.0, 240.0, 60.0], "white", None, None),
            c.cone([0.0, y, 60.0], 62.0, 560.0, "cream", None, 28.0),
            c.cone([0.0, y, 620.0], 30.0, 64.0, "gold", None, 0.0),
        ];
        (c.shadow(0.0, y, 240.0, 240.0, 60.0), l.concat(), 760.0)
    });
    b.tile("beach", false, |c, q| {
        let shore = vec![
            c.fill(&[rect(-502.0, -165.0, 502.0, 502.0)], c.ink("sand", 't')),
            c.fill(&[rect(-502.0, 300.0, 502.0, 502.0)], c.ink("water", 't')),
            c.fill(&[rect(-502.0, 288.0, 502.0, 302.0)], c.ink("foam", 't')),
        ];
        let mut l: Vec<Item> = [(-250.0, 60.0, "red"), (120.0, 150.0, "blue"), (330.0, -40.0, "mustard")]
            .into_iter()
            .map(|(x, y, color)| {
                let mut p = vec![c.pole(x, y, 110.0, "white", None)];
                p.extend(c.cone([x, y, 95.0], 92.0, 60.0, color, Some("white"), 0.0));
                (x, y, p)
            })
            .collect();
        l.push((-400.0, 210.0, c.tree(-400.0, 210.0, 0.9, true)));
        (c.ground(0.0, 0.0, 0.0, shore), sorted(q, l), 300.0)
    });
    b.tile("volcano", false, |c, _| {
        let mut l = c.cone([0.0, y, 0.0], 330.0, 500.0, "rock", None, 96.0);
        let lava = vec![c.fill(&[disc(96.0)], c.ink("red", 't')), c.fill(&[disc(56.0)], c.ink("gold", 't'))];
        l.push(c.at(0.0, y, 500.0, vec![c.on(Plane::Disc, lava)]));
        l.push(puff(c, 30.0, y, 640.0, 70.0, "grey"));
        l.push(puff(c, 100.0, y, 780.0, 100.0, "grey"));
        (c.shadow(0.0, y, 660.0, 660.0, 60.0), l, 1000.0)
    });
    b.tile("cloud", false, |c, q| {
        let cloud = [(-120.0, 640.0, 105.0), (140.0, 630.0, 95.0), (10.0, 690.0, 150.0)];
        let l = vec![
            (-330.0, 330.0, c.tree(-330.0, 330.0, 0.9, false)),
            (300.0, 360.0, c.tree(300.0, 360.0, 0.9, true)),
            (0.0, y, cloud.map(|(x, z, r)| puff(c, x, y, z, r, "foam")).to_vec()),
        ];
        (garden(c, q, 7, 3).0, sorted(q, l), 1000.0)
    });
}

/// Road, water and what stands in it. Banks are drawn where the water ends.
fn water(c: &City, q: usize, name: &str, before: bool, after: bool) -> Vec<P> {
    let y = PLOT;
    // seen from behind, the previous character is on the other side
    let (left, right) = if q == 0 || q == 3 { (before, after) } else { (after, before) };
    let mut g = vec![c.fill(&[rect(-502.0, -502.0, 502.0, 502.0)], c.ink("water", 't'))];
    let waves = [
        (-330.0, 300.0),
        (120.0, 360.0),
        (-60.0, 180.0),
        (230.0, 60.0),
        (-280.0, 20.0),
        (60.0, -60.0),
        (-120.0, 440.0),
    ];
    g.push(c.fill(&waves.map(|(x, y)| rect(x, y, x + 110.0, y + 12.0)), c.ink("foam", 't')));
    let mut banks = vec![];
    banks.extend(left.then(|| rect(-502.0, -502.0, -420.0, 502.0)));
    banks.extend(right.then(|| rect(420.0, -502.0, 502.0, 502.0)));
    if !banks.is_empty() {
        g.push(c.fill(&banks, c.ink("sand", 't')));
    }
    g.push(c.fill(&[rect(-502.0, -480.0, 502.0, -180.0)], c.ink("white", 'l')));
    g.push(c.fill(&[rect(-502.0, -462.0, 502.0, -198.0)], c.ink("road", 't')));
    g.push(c.fill(&dashes(), c.ink("line", 't')));
    let mut l = c.slab(q, "water");
    l.push(c.ground(0.0, 0.0, 0.0, g));
    let rock = |x: f64, y: f64, size: [f64; 3]| (x, y, c.block(q, [x, y, -10.0], size, "rock", None, None));
    let on = match name {
        "sea" => {
            let mut b = c.block(q, [0.0, y, 6.0], [200.0, 84.0, 40.0], "red", Some("cream"), None);
            let rig = vec![
                c.fill(&[rect(-5.0, 0.0, 5.0, 260.0)], c.ink("brown", 't')),
                c.fill(&[vec![(12.0, 30.0), (12.0, 250.0), (120.0, 30.0)]], c.ink("white", 't')),
                c.fill(&[vec![(-110.0, 30.0), (-12.0, 215.0), (-12.0, 30.0)]], c.ink("white", 'l')),
            ];
            b.push(c.at(0.0, y, 46.0, vec![c.on(Plane::Front, rig)]));
            b
        }
        "flow" => sorted(q, vec![rock(-200.0, 260.0, [90.0, 70.0, 40.0]), rock(160.0, 60.0, [120.0, 80.0, 50.0])]),
        "bridge" => {
            let deck = c.block(q, [0.0, y + 25.0, 64.0], [170.0, 690.0, 26.0], "grey", Some("road"), None);
            let size = [100.0, 70.0, 74.0];
            sorted(q, vec![rock(0.0, y - 150.0, size), rock(0.0, y + 200.0, size), (0.0, y + 25.0, deck)])
        }
        "island" => {
            let sand = vec![c.fill(&[disc(215.0)], c.ink("sand", 't')), c.fill(&[disc(150.0)], c.ink("grass", 't'))];
            let mut l = vec![c.ground(0.0, y + 40.0, 2.0, sand)];
            l.extend(c.tree(-30.0, y + 60.0, 1.15, true));
            l.extend(c.tree(90.0, y - 10.0, 0.8, true));
            l
        }
        _ => vec![],
    };
    let cars = vec![c.use_glyph(&format!("_cars{q}"))];
    l.extend(if front(q) { [on, cars] } else { [cars, on] }.concat());
    l
}

fn dashes() -> [city::Poly; 3] {
    [(-430.0, -250.0), (-90.0, 90.0), (250.0, 430.0)].map(|(a, b)| rect(a, -335.0, b, -325.0))
}

// ---------------------------------------------------------------- community models

fn num(v: &Value, k: &str, or: f64) -> f64 {
    v[k].as_f64().unwrap_or(or)
}

fn triple(v: &Value, k: &str) -> [f64; 3] {
    [0, 1, 2].map(|i| v[k][i].as_f64().unwrap_or(0.0))
}

fn part(c: &City, q: usize, p: &Value) -> Result<Item> {
    let kind = p["type"].as_str().unwrap_or("");
    let [x, y, z] = triple(p, "at");
    let y = y + PLOT;
    let color = p["color"].as_str().unwrap_or("white");
    let need = |k: &str| p[k].as_f64().filter(|v| *v > 0.0).ok_or(format!("a {kind} needs \"{k}\""));
    let size = || {
        let s = triple(p, "size");
        if s.iter().all(|v| *v > 0.0) { Ok(s) } else { Err(format!("a {kind} needs \"size\": [width, depth, height]")) }
    };
    let l = match kind {
        "box" => {
            let grid = [0, 1].map(|i| p["windows"][i].as_u64().unwrap_or(0).min(40) as usize);
            let panes = |w: f64, _: f64| c.windows(grid[0], grid[1], (x + y) as i64, w);
            let deco: Deco = if grid[0] * grid[1] > 0 { Some(&panes) } else { None };
            c.block(q, [x, y, z], size()?, color, p["top"].as_str(), deco)
        }
        "cylinder" => c.drum([x, y, z], need("radius")?, need("height")?, color, vec![]),
        "cone" => c.cone([x, y, z], need("radius")?, need("height")?, color, p["cap"].as_str(), num(p, "top_radius", 0.0)),
        "sphere" => {
            let shade = p["shade"].as_str().unwrap_or(color);
            let glow = p["glow"].as_bool().unwrap_or(false);
            vec![c.ball([x, y, z], need("radius")?, c.ink(color, 't'), c.ink(shade, 'r'), glow)]
        }
        "house" => c.house(q, [x, y], size()?, color, p["roof"].as_str().unwrap_or("coral"), num(p, "roof_height", 130.0)),
        "tree" => c.tree(x, y, num(p, "scale", 1.0), p["kind"] == "round"),
        "pole" => vec![c.pole(x, y, need("height")?, color, p["flag"].as_str())],
        _ => return Err(format!("unknown part type \"{kind}\"")),
    };
    Ok((x, y, l))
}

/// Layers of a 3D model in the city, along its longest side.
pub const LAYERS: usize = 56;

/// Builds the tile of one contributed model.
fn contributed(b: &mut Builder, name: &str, m: &Model, o: &Options) -> Result<()> {
    let town = m.doc["ground"] == "town";
    let colors: HashMap<String, String> = m.doc["colors"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
        .collect();
    let foot = [0, 1].map(|i| m.doc["footprint"][i].as_f64());
    if let Some(parts) = m.doc["parts"].as_array() {
        // built once up front, so that a mistake is reported before anything is drawn
        b.c.with_colors(name, colors.clone(), || parts.iter().try_for_each(|p| part(&b.c, 0, p).map(|_| ())))??;
        let top = parts
            .iter()
            .map(|p| {
                let h = p["size"][2].as_f64().or(p["height"].as_f64());
                triple(p, "at")[2] + h.unwrap_or(2.0 * num(p, "radius", 0.0))
            })
            .fold(0.0, f64::max);
        let [w, d] = foot.map(|v| v.unwrap_or(420.0));
        b.tile(name, town, |c, q| {
            c.with_colors(name, colors.clone(), || {
                let items = parts.iter().filter_map(|p| part(c, q, p).ok()).collect();
                (c.shadow(0.0, PLOT, w, d, 60.0), sorted(q, items), top + 260.0)
            })
            .expect("checked above")
        });
        return Ok(());
    }
    // A sliced 3D model: flat layers, bottom to top, look right from every side.
    // All of them are needed: hidden parts are cut away, and thin parts have extra layers.
    let s = m.stack(&Options { layers: LAYERS, ..o.clone() })?;
    let size = m.doc["size"].as_f64().unwrap_or(1.0) as f32;
    let k = (font::fit(&s, 0.72 * size)) as f64;
    let wide = |f: fn(&(i32, i32, bool)) -> i32| 2.0 * k * s.shapes.iter().flatten().flatten().map(|p| f(p).abs()).max().unwrap_or(0) as f64;
    let top = s.layers.iter().map(|l| l.z as f64).fold(0.0, f64::max) * k;
    let inks: Vec<u16> = s
        .palette
        .iter()
        .map(|p| b.c.ink(&format!("#{:02x}{:02x}{:02x}", p[0], p[1], p[2]), 't'))
        .collect();
    let (w, d) = (foot[0].unwrap_or(wide(|p| p.0)), foot[1].unwrap_or(wide(|p| p.1)));
    b.tile(name, town, |c, _| {
        let layers = s
            .layers
            .iter()
            .map(|l| {
                let p = l.paints.iter().map(|&(ink, s_)| c.curved(&s.shapes[s_ as usize], k, inks[ink as usize])).collect();
                c.ground(0.0, 0.0, l.z as f64 * k, p)
            })
            .collect();
        (c.shadow(0.0, PLOT, w, d, 60.0), vec![c.at(0.0, PLOT, 0.0, layers)], top + 260.0)
    });
    Ok(())
}

// ---------------------------------------------------------------- the font

pub fn build(models: &[Model], o: &Options) -> Result<Town> {
    let wrong = project::check(models);
    if !wrong.is_empty() {
        return Err(wrong.join("\n"));
    }
    let mut b = Builder { c: City::new(), names: vec![] };
    for q in 0..4 {
        for (name, ground, c) in [("_land", "grass", &b.c), ("_town", "pave", &b.c)] {
            let mut l = c.slab(q, "soil");
            let g = vec![
                c.fill(&[rect(-502.0, -502.0, 502.0, 502.0)], c.ink(ground, 't')),
                c.fill(&[rect(-502.0, -500.0, 502.0, -165.0)], c.ink("pave", 't')),
                c.fill(&[rect(-502.0, -465.0, 502.0, -195.0)], c.ink("road", 't')),
                c.fill(&dashes(), c.ink("line", 't')),
            ];
            l.push(c.ground(0.0, 0.0, 0.0, g));
            c.glyph(&format!("{name}{q}"), l, 900.0, 0);
        }
        b.c.glyph(&format!("_cars{q}"), b.c.cars(q), 900.0, 0);
    }
    for n in 1..100usize {
        let style = [3, 0, 5, 4, 2, 7, 1, 6][n % 8];
        b.tile(&format!("lou{n}"), true, |c, q| tower(c, q, n, style));
    }
    for style in 0..8 {
        for n in (2..61).step_by(2) {
            b.tile(&format!("b{style}_{n}"), true, |c, q| tower(c, q, n, style));
        }
    }
    places(&mut b);
    landmarks(&mut b);

    let (mut words, mut phrases, mut singles) = (table(WORDS), table(PHRASES), vec![]);
    for (i, m) in models.iter().enumerate() {
        let name = format!("m{i}");
        contributed(&mut b, &name, m, o).map_err(|e| format!("{}: {e}", m.file.display()))?;
        let (chars, more) = m.triggers();
        singles.extend(chars.into_iter().map(|c| (c, name.clone())));
        for w in more {
            let w = w.to_lowercase();
            let latin = w.chars().all(|c| c.is_ascii_alphabetic());
            put(if latin { &mut words } else { &mut phrases }, w, name.clone());
        }
    }
    for w in WATER {
        for (tail, before, after) in [("", true, true), (".n", true, false), (".p", false, true), (".p.n", false, false)] {
            b.emit(&format!("{w}{tail}"), 500.0, |c, q| water(c, q, w, before, after));
        }
    }
    for d in 0..10usize {
        let tower = format!("lou{}", (2 * d).max(1));
        b.emit(&format!("d{d}"), 2.0 * d as f64 * FLOOR + 260.0, |c, q| vec![c.use_glyph(&quarter(&tower, q))]);
    }

    // Every Han character is a building of its own height and style unless it names a place.
    let mut chars: BTreeMap<u32, String> = (0x4e00..0xa000u64)
        .map(|u| (u as u32, format!("b{}_{}", (u * 7 + u / 13) % 8, 4 + 2 * ((u * 2654435761 >> 7) % 19))))
        .collect();
    for (name, list) in CHARS {
        chars.extend(list.chars().map(|c| (c as u32, name.to_string())));
    }
    chars.extend(singles.into_iter().map(|(c, n)| (c as u32, n)));
    for c in 'A'..='Z' {
        chars.insert(c as u32, format!("L{c}"));
        chars.insert(c.to_ascii_lowercase() as u32, format!("L{c}"));
    }
    chars.extend(MARKS.chars().enumerate().map(|(i, c)| (c as u32, format!("park{}", i % 4))));
    chars.extend((0..10).map(|d| (48 + d, format!("d{d}"))));

    // Many characters share a building. Those that take part in a phrase get a glyph of their own, so that no other
    // text can turn into that place by accident.
    for c in phrases.iter().flat_map(|p| p.0.chars()).collect::<std::collections::BTreeSet<_>>() {
        let Some(look) = chars.get(&(c as u32)).cloned() else { continue };
        let own = format!("u{:x}", c as u32);
        let water = WATER.contains(&look.as_str());
        if water || look.starts_with('L') || look.starts_with('d') {
            continue;
        }
        b.emit(&own, 60.0 * FLOOR + 260.0, |c, q| vec![c.use_glyph(&quarter(&look, q))]);
        chars.insert(c as u32, own);
    }

    let Builder { c, names } = b;
    let parts = c.finish()?;
    let id = |n: &str| parts.glyphs[n];
    let spell = |w: &str| -> Result<Vec<usize>> {
        w.chars()
            .map(|c| chars.get(&(c as u32)).map(|n| id(n)).ok_or(format!("\"{w}\": there is no glyph for '{c}'")))
            .collect()
    };
    let mut rules: Vec<(Vec<usize>, usize)> = vec![];
    let mut starts = vec![spell("tower")?];
    for c in "楼樓厦".chars() {
        let s = spell(&c.to_string())?;
        if !starts.contains(&s) {
            starts.push(s);
        }
    }
    for s in &starts {
        for n in 1..100usize {
            let digits = n.to_string().bytes().map(|d| id(&format!("d{}", d - b'0'))).collect::<Vec<_>>();
            rules.push(([s.clone(), digits].concat(), id(&format!("lou{n}"))));
        }
    }
    rules.push((starts[0].clone(), id("lou")));
    let longest = |l: &mut Vec<(String, String)>| l.sort_by_key(|w| std::cmp::Reverse(w.0.chars().count()));
    longest(&mut words);
    longest(&mut phrases);
    for (w, to) in words.iter().chain(&phrases) {
        let s = spell(w)?;
        if s.len() > 1 && !rules.iter().any(|r| r.0 == s) {
            rules.push((s, id(to)));
        }
    }
    let rules = layout::Rules {
        words: rules,
        water: WATER.iter().map(|w| ["", ".p", ".n", ".p.n"].map(|t| id(&format!("{w}{t}")))).collect(),
        turns: names.iter().map(|n| [0, 1, 2, 3].map(|q| id(&quarter(n, q)))).collect(),
    };
    let (gpos, gdef) = rules.joints(TILE)?;
    let tables = vec![("COLR", parts.colr), ("CPAL", palettes(&parts.palettes)), ("GSUB", rules.gsub()?), ("GPOS", gpos), ("GDEF", gdef)];
    let cmap: BTreeMap<u32, usize> = chars.iter().map(|(c, n)| (*c, parts.glyphs[n])).collect();
    let info = Info {
        names: [
            (0, COPYRIGHT),
            (1, FAMILY),
            (2, "Regular"),
            (3, "Glyphtown 1.0"),
            (4, FAMILY),
            (5, "Version 1.000"),
            (6, FAMILY),
            (13, LICENSE),
            (14, "https://openfontlicense.org"),
        ]
        .map(|(i, s)| (i, s.to_string()))
        .to_vec(),
        axes: space::AXES.to_vec(),
        ascent: 800,
        descent: 200,
        win: [800, 200],
        caps: [0, 0],
    };
    let tokens = phrases.into_iter().map(|p| p.0).chain(["tower".into()]).chain(words.into_iter().map(|w| w.0)).collect();
    let (glyphs, chars) = (parts.out.count(), cmap.len());
    Ok(Town { font: finish(parts.out, &cmap, info, tables)?, tokens, glyphs, chars })
}

/// Day and night palettes, marked for light and dark backgrounds.
fn palettes(p: &[Vec<[u8; 4]>; 2]) -> Vec<u8> {
    let n = p[0].len();
    let head = 12 + 2 * 2 + 12;
    let mut w = W::default();
    w.u16(1).u16(n).u16(2).u16(2 * n).u32(head + 8).u16(0).u16(n);
    w.u32(head).u32(0).u32(0);
    w.u32(1).u32(2);
    p.iter().flatten().for_each(|c| w.0.extend([c[2], c[1], c[0], c[3]]));
    w.0
}

/// Puts the word list between the `/*TOK*/` marks of the demo page.
pub fn update_page(html: &str, tokens: &[String]) -> Option<String> {
    let (start, end) = ("/*TOK*/", "/*END*/");
    let a = html.find(start)? + start.len();
    let b = a + html[a..].find(end)?;
    Some(format!("{}{}{}", &html[..a], tokens.join("|"), &html[b..]))
}
