//! Models described by simple solids in JSON (the format of the `parts` field) -> mesh.
use crate::mesh::*;
use serde_json::Value;
use std::f32::consts::TAU;

const COLORS: &str = "white f7f5ef grey a9b2bd dark 3b4254 rock 8b8f9c brown 8a5a3a red d8412f coral f2735a mustard f2b33a \
gold ffc93c cream fbe6bd pink f59ab5 plum 9a62b0 blue 4f86d9 teal 2fa39a pine 2f8f5b leaf 5fb04c grass 8fc26a sand f0d9a4 \
water 43a9d8 foam c9ecf8 snow ffffff lit ffe08a dim 86c3e0";

struct Kit<'a> {
    m: Mesh,
    names: Vec<(String, u32)>,
    doc: &'a Value,
}

impl Kit<'_> {
    fn color(&mut self, n: &str) -> crate::Result<u32> {
        if let Some(c) = self.names.iter().find(|x| x.0 == n) {
            return Ok(c.1);
        }
        let mut it = COLORS.split_whitespace();
        let mut hex = self.doc["colors"][n].as_str().map(str::to_string);
        while let (None, Some(k), Some(v)) = (&hex, it.next(), it.next()) {
            if k == n {
                hex = Some(v.into());
            }
        }
        let c = parse_hex(hex.as_deref().unwrap_or(n)).ok_or_else(|| format!("unknown colour \"{n}\""))?;
        self.m.mats.push(Material {
            color: [c[0], c[1], c[2], 1.0],
            ..Default::default()
        });
        self.names.push((n.into(), self.m.mats.len() as u32 - 1));
        Ok(self.m.mats.len() as u32 - 1)
    }

    fn quad(&mut self, q: [V3; 4], c: u32) {
        self.m.push([q[0], q[1], q[2]], c);
        self.m.push([q[0], q[2], q[3]], c);
    }

    fn cuboid(&mut self, a: V3, s: V3, side: u32, top: u32) {
        let (x, y, z) = (s[0] / 2.0, s[1] / 2.0, s[2]);
        let p = |i: usize, k: f32| {
            let (u, v) = [(-x, -y), (x, -y), (x, y), (-x, y)][i % 4];
            [a[0] + u, a[1] + v, a[2] + k]
        };
        for i in 0..4 {
            self.quad([p(i, 0.0), p(i + 1, 0.0), p(i + 1, z), p(i, z)], side);
        }
        self.quad([0, 1, 2, 3].map(|i| p(i, z)), top);
        self.quad([0, 1, 2, 3].map(|i| p(i, 0.0)), side);
    }

    /// Surface of revolution through (radius, height, colour of the band above) rings.
    fn lathe(&mut self, a: V3, rings: &[(f32, f32, u32)]) {
        let n = 48;
        let p = |r: &(f32, f32, u32), i: usize| {
            let (s, c) = (i as f32 / n as f32 * TAU).sin_cos();
            [a[0] + r.0 * c, a[1] + r.0 * s, a[2] + r.1]
        };
        for w in rings.windows(2) {
            for i in 0..n {
                self.quad([p(&w[0], i), p(&w[0], i + 1), p(&w[1], i + 1), p(&w[1], i)], w[0].2);
            }
        }
    }

    fn cone(&mut self, a: V3, r: f32, h: f32, r2: f32, c: u32, cap: Option<u32>) {
        let mid = r + (r2 - r) * 0.62;
        self.lathe(
            a,
            &[
                (0.0, 0.0, c),
                (r, 0.0, c),
                (mid, h * 0.62, cap.unwrap_or(c)),
                (r2, h, cap.unwrap_or(c)),
                (0.0, h, c),
            ],
        );
    }

    fn ball(&mut self, a: V3, r: f32, c: u32) {
        let rings: Vec<_> = (0..=24)
            .map(|i| (i as f32 / 24.0 * TAU / 2.0).sin_cos())
            .map(|(s, k)| (r * s, -r * k, c))
            .collect();
        self.lathe(a, &rings);
    }
}

pub fn build(doc: &Value) -> crate::Result<Mesh> {
    let mut k = Kit {
        m: Mesh::default(),
        names: vec![],
        doc,
    };
    for (i, p) in doc["parts"].as_array().into_iter().flatten().enumerate() {
        part(&mut k, p).map_err(|e| format!("part {}: {e}", i + 1))?;
    }
    k.m.clean()?;
    Ok(k.m)
}

fn part(k: &mut Kit, p: &Value) -> crate::Result<()> {
    let ty = p["type"].as_str().ok_or("\"type\" is missing")?;
    let num = |n: &str| {
        p[n].as_f64()
            .map(|v| v as f32)
            .filter(|v| *v > 0.0)
            .ok_or_else(|| format!("{ty} needs a positive \"{n}\""))
    };
    let or = |n: &str, d: f32| p[n].as_f64().map_or(d, |v| v as f32);
    let v3 = |n: &str| -> V3 { std::array::from_fn(|i| p[n][i].as_f64().unwrap_or(0.0) as f32) };
    let a = v3("at");
    let main = p["color"].as_str().unwrap_or("white");
    let size = || {
        let s = v3("size");
        if s.iter().all(|v| *v > 0.0) {
            Ok(s)
        } else {
            Err(format!("{ty} needs \"size\": [w, d, h]"))
        }
    };
    match ty {
        "box" => {
            let s = size()?;
            let c = k.color(main)?;
            let t = k.color(p["top"].as_str().unwrap_or(main))?;
            k.cuboid(a, s, c, t);
            if let (Some(cols), Some(rows)) = (p["windows"][0].as_u64(), p["windows"][1].as_u64()) {
                let (lit, dim) = (k.color("lit")?, k.color("dim")?);
                let (cols, rows) = (cols.min(40), rows.min(100));
                for i in 0..cols * rows {
                    let (u, v) = ((i % cols) as f32 + 0.5, (i / cols) as f32 + 0.5);
                    let c = if (i * 7 + i / cols * 3) % 5 < 3 { lit } else { dim };
                    let (z, h) = (a[2] + (v - 0.28) * s[2] / rows as f32, s[2] / rows as f32 * 0.56);
                    let at = |w: f32| (u / cols as f32 - 0.5) * w * 0.86;
                    let ww = |w: f32| w * 0.86 / cols as f32 * 0.62;
                    for sd in [-1.0, 1.0] {
                        k.cuboid([a[0] + at(s[0]), a[1] + sd * s[1] / 2.0, z], [ww(s[0]), 8.0, h], c, c);
                        k.cuboid([a[0] + sd * s[0] / 2.0, a[1] + at(s[1]), z], [8.0, ww(s[1]), h], c, c);
                    }
                }
            }
        }
        "cylinder" => {
            let (r, h, c) = (num("radius")?, num("height")?, k.color(main)?);
            k.lathe(a, &[(0.0, 0.0, c), (r, 0.0, c), (r, h, c), (0.0, h, c)]);
        }
        "cone" => {
            let (r, h, c) = (num("radius")?, num("height")?, k.color(main)?);
            let cap = p["cap"].as_str().map(|n| k.color(n)).transpose()?;
            k.cone(a, r, h, or("top_radius", 0.0), c, cap);
        }
        "sphere" => {
            let (r, c) = (num("radius")?, k.color(main)?);
            k.ball(a, r, c);
        }
        "house" => {
            let s = size()?;
            let (c, roof) = (k.color(main)?, k.color(p["roof"].as_str().unwrap_or("coral"))?);
            let (door, lit) = (k.color("brown")?, k.color("lit")?);
            k.cuboid(a, s, c, c);
            let (x, y, z, h, o) = (s[0] / 2.0, s[1] / 2.0, a[2] + s[2], or("roof_height", 130.0), 26.0);
            for sx in [-x, x] {
                k.m.push(
                    [[a[0] + sx, a[1] - y, z], [a[0] + sx, a[1] + y, z], [a[0] + sx, a[1], z + h]],
                    c,
                );
            }
            let drop = h * o / y;
            for sy in [-1.0, 1.0] {
                let q = |x: f32, e: bool, t: f32| {
                    [
                        a[0] + x,
                        if e { a[1] + sy * (y + o) } else { a[1] },
                        if e { z - drop } else { z + h } + t,
                    ]
                };
                for t in [0.0, 10.0, 20.0] {
                    k.quad(
                        [q(-x - o, true, t), q(x + o, true, t), q(x + o, false, t), q(-x - o, false, t)],
                        roof,
                    );
                }
            }
            for sy in [-y, y] {
                k.cuboid([a[0], a[1] + sy, a[2]], [s[0] * 0.14, 8.0, s[2] * 0.62], door, door);
                for wx in [-0.23, 0.23] {
                    k.cuboid(
                        [a[0] + wx * s[0], a[1] + sy, a[2] + 0.3 * s[2]],
                        [s[0] * 0.22, 8.0, s[2] * 0.45],
                        lit,
                        lit,
                    );
                }
            }
        }
        "tree" => {
            let s = or("scale", 1.0);
            let round = p["kind"].as_str() == Some("round");
            let (trunk, pine, leaf) = (k.color("brown")?, k.color("pine")?, k.color("leaf")?);
            let up = |z: f32| [a[0], a[1], a[2] + z * s];
            k.lathe(a, &[(14.0 * s, 0.0, trunk), (14.0 * s, 90.0 * s, trunk)]);
            if round {
                k.ball(up(150.0), 85.0 * s, leaf);
            } else {
                k.cone(up(50.0), 90.0 * s, 170.0 * s, 0.0, pine, None);
                k.cone(up(140.0), 66.0 * s, 150.0 * s, 0.0, pine, None);
            }
        }
        "pole" => {
            let (h, c) = (num("height")?, k.color(main)?);
            k.lathe(a, &[(0.0, 0.0, c), (7.0, 0.0, c), (7.0, h, c), (0.0, h, c)]);
            if let Some(f) = p["flag"].as_str() {
                let f = k.color(f)?;
                k.cuboid([a[0] + 48.0, a[1], a[2] + h - 70.0], [84.0, 8.0, 70.0], f, f);
            }
        }
        _ => return Err(format!("unknown type \"{ty}\"")),
    }
    Ok(())
}
