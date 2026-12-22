//! Voxels -> a stack of flat, coloured, smooth layers.
use crate::contour::*;
use crate::mesh::Mesh;
use crate::voxel::{flood2, voxelize, Grid};
use rayon::prelude::*;
use std::collections::HashMap;

pub type Shape = Vec<Contour>;

/// Everything a font needs. The longest side of the model is `UNITS` long, x/y are centred on the
/// turning axis, z starts at 0.
#[derive(Default, Clone)]
pub struct Stack {
    pub palette: Vec<[u8; 3]>,
    pub shapes: Vec<Shape>,
    pub layers: Vec<Layer>,
}

#[derive(Clone)]
pub struct Layer {
    pub z: f32,
    /// (palette index, shape index), painted in order.
    pub paints: Vec<(u8, u32)>,
}

pub const UNITS: f32 = 1000.0;

#[derive(Clone)]
pub struct Options {
    /// Layers along the longest side.
    pub layers: usize,
    pub colors: usize,
    /// 0 = automatic.
    pub exposure: f32,
    /// Depth of the baked shading, 0..1.
    pub light: f32,
    /// Lowest camera tilt in degrees; hidden parts are removed for this and every higher tilt.
    pub min_tilt: f32,
    /// How freely small patches of similar colour are joined; higher draws faster.
    pub merge: f32,
    /// Most drawing steps per glyph, not counting the in-between copies of thin parts.
    pub budget: usize,
    /// Tilt at which thin parts must still look unbroken.
    pub solid_tilt: f32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            layers: 120,
            colors: 12,
            exposure: 0.0,
            light: 0.32,
            min_tilt: 15.0,
            merge: 0.2,
            budget: 700,
            solid_tilt: 20.0,
        }
    }
}

/// Low enough for a sheet one cell thick to keep an outline.
const ISO: f32 = 0.34;
/// Outline tolerance in cells (half a layer step each), for silhouettes.
const EPS: f32 = 0.5;
/// Colour borders inside the outline may be looser.
const EPS2: f32 = 1.2;
const NONE: u8 = 255;

struct Slice {
    solid: Vec<u8>,
    area: Box2,
}

pub fn build(mesh: &Mesh, o: &Options) -> crate::Result<Stack> {
    let n = o.layers.clamp(8, 400);
    let t0 = std::time::Instant::now();
    let tick = |n: &str| {
        if std::env::var_os("GLYPHSTACK_TIMES").is_some() {
            eprintln!("{n:>10} {:.3}s", t0.elapsed().as_secs_f32())
        }
    };
    let g = voxelize(mesh, 2 * n, o.light);
    let (w, h) = (g.w, g.h);
    tick("voxels");
    let first = g
        .solid
        .chunks(2 * w * h)
        .position(|p| p.contains(&1))
        .ok_or("nothing visible in this model")?;
    let count = g.solid.chunks(2 * w * h).skip(first).take_while(|p| p.contains(&1)).count();
    // gaps in height (floating parts) are legal, so look for the last filled layer instead
    let last = g
        .solid
        .chunks(2 * w * h)
        .rposition(|p| p.contains(&1))
        .unwrap_or(first + count - 1);

    let fields: Vec<Option<(Slice, Vec<f32>)>> = (first..=last).into_par_iter().map(|k| silhouette(&g, k)).collect();
    let empty = || Slice {
        solid: vec![0; w * h],
        area: Box2 {
            x0: 8,
            y0: 8,
            x1: 8,
            y1: 8,
        },
    };
    let (sl, fields): (Vec<Slice>, Vec<Vec<f32>>) = fields.into_iter().map(|f| f.unwrap_or_else(|| (empty(), vec![]))).unzip();
    if !sl.iter().any(|s| s.solid.contains(&1)) {
        return Err("this model is thinner than one layer".into());
    }

    tick("slices");
    let vis: Vec<Vec<u8>> = (0..sl.len())
        .into_par_iter()
        .map(|k| visible(&sl, k, w, h, o.min_tilt))
        .collect();
    tick("visible");
    let rgb: Vec<Vec<[u8; 3]>> = (0..sl.len())
        .into_par_iter()
        .map(|k| colors(&g, first + k, &sl[k], &vis[k]))
        .collect();
    drop(g);
    tick("colours");
    let (palette, lut) = quantize(&rgb, &vis, o);
    tick("palette");
    let raw: Vec<Vec<u8>> = rgb
        .par_iter()
        .zip(&vis)
        .map(|(c, v)| {
            c.iter()
                .zip(v)
                .map(|(c, &v)| if v == 1 { lut[bin(*c)] } else { NONE })
                .collect()
        })
        .collect();
    let lab: Vec<[f32; 3]> = palette.iter().map(|c| oklab(c.map(|v| v as f32 / 255.0))).collect();
    let voted: Vec<Vec<u8>> = (0..sl.len())
        .into_par_iter()
        .map(|k| vote(&raw, &sl[k], k, w, palette.len()))
        .collect();
    // Cells times squared OKLab distance that may be painted in a similar colour instead; same visible area at
    // any resolution. Busy textures raise it until the glyph stays cheap to draw.
    let mut limit = o.merge * (n as f32 / 96.0).powi(2);
    let labels = loop {
        let l: Vec<Vec<u8>> = voted.par_iter().map(|v| merge(v.clone(), &lab, limit)).collect();
        let steps: usize = l.par_iter().map(|l| ranking(l, 5).map_or(0, |r| r.len())).sum();
        if steps <= o.budget || limit > 1e4 {
            break l;
        }
        limit *= 1.5;
    };
    tick("labels");
    // Centre the turning axis on the footprint.
    let all = sl
        .iter()
        .filter(|s| s.area.x1 > s.area.x0)
        .map(|s| s.area)
        .reduce(|a, b| Box2 {
            x0: a.x0.min(b.x0),
            y0: a.y0.min(b.y0),
            x1: a.x1.max(b.x1),
            y1: a.y1.max(b.y1),
        });
    let all = all.ok_or("nothing visible in this model")?;
    let mid = [(all.x0 + all.x1) as f32 / 2.0, (all.y0 + all.y1) as f32 / 2.0];
    let unit = UNITS / (2 * n) as f32;
    let map = |p: [f32; 2]| [(p[0] - mid[0]) * unit, (p[1] - mid[1]) * unit];

    // Layers that barely differ from an earlier one share its outlines.
    let mut same = vec![0usize; sl.len()];
    let mut anchor = 0;
    for k in 0..sl.len() {
        if k > 0 && !alike(&sl[anchor], &labels[anchor], &sl[k], &labels[k], w) {
            anchor = k;
        }
        same[k] = anchor;
    }
    type Painted = Vec<(u8, Shape)>;
    let main: Vec<Painted> = (0..sl.len())
        .into_par_iter()
        .map(|k| {
            if same[k] == k && !fields[k].is_empty() {
                paint(&fields[k], &sl[k], &labels[k], w, &map)
            } else {
                vec![]
            }
        })
        .collect();
    tick("outlines");
    // Extra in-between layers, only where a thin part would come apart. What counts is the outline that is drawn.
    let extra: Vec<(usize, Painted)> = (0..sl.len())
        .into_par_iter()
        .map(|k| {
            if k + 1 < sl.len() {
                let (a, b) = (same[k], same[k + 1]);
                bridge(
                    &sl[a],
                    &sl[b],
                    &vis[a],
                    &labels[a],
                    w,
                    o.solid_tilt,
                    &|m| merge(m, &lab, 4.0 * limit),
                    &map,
                )
            } else {
                (0, vec![])
            }
        })
        .collect();

    tick("bridges");
    let mut out = Stack {
        palette,
        ..Default::default()
    };
    let mut ids: HashMap<Shape, u32> = HashMap::new();
    let mut intern = |p: &Painted, shapes: &mut Vec<Shape>| -> Vec<(u8, u32)> {
        p.iter()
            .map(|(c, s)| {
                (
                    *c,
                    *ids.entry(s.clone()).or_insert_with(|| {
                        shapes.push(s.clone());
                        shapes.len() as u32 - 1
                    }),
                )
            })
            .collect()
    };
    for k in 0..sl.len() {
        let paints = intern(&main[same[k]], &mut out.shapes);
        let step = 2.0 * unit;
        if !paints.is_empty() {
            out.layers.push(Layer {
                z: k as f32 * step,
                paints,
            });
        }
        let (copies, p) = &extra[k];
        if !p.is_empty() {
            let paints = intern(p, &mut out.shapes);
            for i in 1..=*copies {
                out.layers.push(Layer {
                    z: (k as f32 + i as f32 / (copies + 1) as f32) * step,
                    paints: paints.clone(),
                });
            }
        }
    }
    Ok(out)
}

fn silhouette(g: &Grid, k: usize) -> Option<(Slice, Vec<f32>)> {
    let n = g.w * g.h;
    let plane = |z: isize| {
        if z < 0 || z as usize >= g.d {
            &g.solid[..n]
        } else {
            &g.solid[z as usize * n..(z as usize + 1) * n]
        }
    };
    let z = 2 * k as isize;
    let (p, a, b, q) = (plane(z - 1), plane(z), plane(z + 1), plane(z + 2));
    let mut f: Vec<f32> = (0..n)
        .map(|i| (0.35 * (a[i] + b[i]) as f32 + 0.15 * (p[i] + q[i]) as f32).max(0.5 * (a[i] | b[i]) as f32))
        .collect();
    let area = Box2::of((0..n).filter(|&i| f[i] > 0.0), g.w)?;
    blur(&mut f, &mut vec![0.0; n], g.w, area, kernel(0.8));
    let solid: Vec<u8> = f.iter().map(|&v| (v > ISO) as u8).collect();
    let area = Box2::of((0..n).filter(|&i| solid[i] == 1), g.w)?;
    Some((Slice { solid, area }, f))
}

fn azimuths() -> Vec<(f32, f32)> {
    (0..36).map(|a| (a as f32 * 10.0 + 3.0).to_radians().sin_cos()).collect()
}

/// Cells of layer `k` that some allowed camera can see past the layers above.
fn visible(sl: &[Slice], k: usize, w: usize, h: usize, min_tilt: f32) -> Vec<u8> {
    let s = &sl[k];
    let mut v = vec![0u8; w * h];
    let az = azimuths();
    // two cells per layer
    let steps: Vec<f32> = [0.0, 0.12, 0.28, 0.5, 0.75, 1.0]
        .iter()
        .map(|t| 2.0 / (min_tilt + t * (75.0 - min_tilt)).to_radians().tan())
        .collect();
    let r = steps[0].ceil() as usize + 1;
    let covered = sl.get(k + 1).map(|u| erode(&u.solid, w, h, r));
    for y in s.area.y0..s.area.y1 {
        for x in s.area.x0..s.area.x1 {
            let i = y * w + x;
            if s.solid[i] == 0 || covered.as_ref().is_some_and(|c| c[i] == 1) {
                continue;
            }
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let seen = steps.iter().any(|st| {
                az.iter().any(|(sn, cs)| {
                    let (dx, dy) = (cs * st, sn * st);
                    let (mut qx, mut qy) = (px, py);
                    for u in &sl[k + 1..] {
                        qx += dx;
                        qy += dy;
                        if qx < 0.0 || qy < 0.0 || qx >= w as f32 || qy >= h as f32 {
                            return true;
                        }
                        if u.solid[qy as usize * w + qx as usize] == 1 {
                            return false;
                        }
                    }
                    true
                })
            });
            v[i] = seen as u8;
        }
    }
    // one cell of margin
    let mut m = v.clone();
    for i in (0..w * h).filter(|&i| v[i] == 1) {
        for j in [i - 1, i + 1, i - w, i + w] {
            m[j] |= s.solid[j];
        }
    }
    m
}

/// Square erosion by `r` cells.
fn erode(m: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    let mut run = vec![0u8; w * h];
    for y in 0..h {
        let mut c = 0usize;
        for x in 0..w {
            c = if m[y * w + x] == 1 { c + 1 } else { 0 };
            if c > 2 * r {
                run[y * w + x - r] = 1;
            }
        }
    }
    let mut out = vec![0u8; w * h];
    let mut col = vec![0usize; w];
    for y in 0..h {
        for x in 0..w {
            col[x] = if run[y * w + x] == 1 { col[x] + 1 } else { 0 };
            if col[x] > 2 * r {
                out[(y - r) * w + x] = 1;
            }
        }
    }
    out
}

/// Surface colour for every visible cell of a layer.
fn colors(g: &Grid, k: usize, s: &Slice, vis: &[u8]) -> Vec<[u8; 3]> {
    let n = g.w * g.h;
    let mut ch = vec![vec![0f32; n]; 4];
    for (z, q) in [
        (2 * k as isize - 1, 0.05),
        (2 * k as isize, 1.0),
        (2 * k as isize + 1, 1.0),
        (2 * k as isize + 2, 0.05),
    ] {
        if z < 0 || z as usize >= g.d {
            continue;
        }
        for (i, c, _) in &g.color[z as usize] {
            for j in 0..3 {
                ch[j][*i as usize] += c[j] * q;
            }
            ch[3][*i as usize] += q;
        }
    }
    let mut tmp = vec![0.0; n];
    for c in &mut ch {
        blur(c, &mut tmp, g.w, s.area.grow(1), kernel(0.7));
    }
    let mut out = vec![[0u8; 3]; n];
    let mut have: Vec<u8> = vec![0; n];
    let mut front = vec![];
    for i in 0..n {
        if ch[3][i] > 1e-3 {
            out[i] = std::array::from_fn(|j| (ch[j][i] / ch[3][i] * 255.0 + 0.5).min(255.0) as u8);
            have[i] = 1;
            front.push(i);
        }
    }
    // Spread to the rest of the layer from the nearest coloured cell.
    let mut missing = (0..n).filter(|&i| vis[i] == 1 && have[i] == 0).count();
    while missing > 0 && !front.is_empty() {
        let mut nf = vec![];
        for i in front {
            for j in [i.wrapping_sub(1), i + 1, i.wrapping_sub(g.w), i + g.w] {
                if j < n && s.solid[j] == 1 && have[j] == 0 {
                    have[j] = 1;
                    out[j] = out[i];
                    missing -= vis[j] as usize;
                    nf.push(j);
                }
            }
        }
        front = nf;
    }
    out
}

// ---------------------------------------------------------------- palette

fn bin(c: [u8; 3]) -> usize {
    (c[0] as usize >> 2) << 12 | (c[1] as usize >> 2) << 6 | c[2] as usize >> 2
}

fn oklab(c: [f32; 3]) -> [f32; 3] {
    let c = c.map(crate::mesh::srgb_to_linear);
    let l = (0.41222146 * c[0] + 0.53633255 * c[1] + 0.051445995 * c[2]).cbrt();
    let m = (0.2119035 * c[0] + 0.6806995 * c[1] + 0.10739696 * c[2]).cbrt();
    let s = (0.08830246 * c[0] + 0.28171885 * c[1] + 0.6299787 * c[2]).cbrt();
    // Hue counts double: losing an accent colour hurts more than losing a shade of grey.
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        2.0 * (1.9779985 * l - 2.4285922 * m + 0.4505937 * s),
        2.0 * (0.025904037 * l + 0.78277177 * m - 0.80867577 * s),
    ]
}

/// Weighted k-means in OKLab, adding one colour at a time until the model is matched closely enough.
fn quantize(rgb: &[Vec<[u8; 3]>], vis: &[Vec<u8>], o: &Options) -> (Vec<[u8; 3]>, Vec<u8>) {
    let mut hist = vec![(0u32, [0u64; 3]); 1 << 18];
    for (c, v) in rgb.iter().zip(vis) {
        for (c, _) in c.iter().zip(v).filter(|(_, v)| **v == 1) {
            let b = &mut hist[bin(*c)];
            b.0 += 1;
            for k in 0..3 {
                b.1[k] += c[k] as u64;
            }
        }
    }
    let used: Vec<usize> = (0..hist.len()).filter(|&i| hist[i].0 > 0).collect();
    let mean = |i: usize| -> [f32; 3] { hist[i].1.map(|s| s as f32 / hist[i].0 as f32 / 255.0) };
    let total: f32 = used.iter().map(|&i| hist[i].0 as f32).sum();
    let gain = if o.exposure > 0.0 {
        o.exposure
    } else {
        // lift dark models so that their brightest tenth is clearly lit
        let mut l: Vec<(f32, f32)> = used.iter().map(|&i| (oklab(mean(i))[0], hist[i].0 as f32)).collect();
        l.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut acc = 0.0;
        let p90 = l.iter().find(|x| (acc += x.1, acc > 0.1 * total).1).map_or(0.8, |x| x.0);
        (0.78 / p90.max(0.05)).clamp(1.0, 1.4)
    };
    let col: Vec<[f32; 3]> = used.iter().map(|&i| mean(i).map(|v| v.powf(1.0 / gain))).collect();
    let pts: Vec<([f32; 3], f32)> = col.iter().zip(&used).map(|(c, &i)| (oklab(*c), hist[i].0 as f32)).collect();
    let d2 = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]) * (a[k] - b[k])).sum::<f32>();
    let near = |p: [f32; 3], c: &[[f32; 3]]| {
        c.iter()
            .enumerate()
            .map(|(i, c)| (i, d2(p, *c)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
    };
    let mut c = vec![[0.0; 3]];
    let max = o.colors.clamp(1, 64);
    loop {
        for _ in 0..8 {
            let mut s = vec![[0f32; 4]; c.len()];
            for (p, w) in &pts {
                let (i, _) = near(*p, &c);
                for k in 0..3 {
                    s[i][k] += p[k] * w;
                }
                s[i][3] += w;
            }
            for (c, s) in c.iter_mut().zip(&s).filter(|(_, s)| s[3] > 0.0) {
                *c = [s[0] / s[3], s[1] / s[3], s[2] / s[3]];
            }
        }
        let mut err: Vec<(f32, f32, usize)> = pts.iter().enumerate().map(|(i, (p, w))| (near(*p, &c).1, *w, i)).collect();
        let bad: f32 = err.iter().filter(|e| e.0 > 0.045 * 0.045).map(|e| e.1).sum();
        if c.len() >= max || bad < 0.01 * total {
            break;
        }
        err.sort_by(|a, b| (b.0 * b.1.sqrt()).total_cmp(&(a.0 * a.1.sqrt())));
        c.push(pts[err[0].2].0);
    }
    let mut lut = vec![0u8; 1 << 18];
    let mut sum = vec![[0f32; 4]; c.len()];
    for ((&i, (p, w)), q) in used.iter().zip(&pts).zip(&col) {
        let k = near(*p, &c).0;
        lut[i] = k as u8;
        for j in 0..3 {
            sum[k][j] += q[j] * w;
        }
        sum[k][3] += w;
    }
    let pal = sum
        .iter()
        .map(|s| std::array::from_fn(|j| (s[j] / s[3].max(1.0) * 255.0).round() as u8))
        .collect();
    (pal, lut)
}

/// Removes speckle: every cell takes the colour that dominates around it, including the layers above and below.
fn vote(raw: &[Vec<u8>], s: &Slice, k: usize, w: usize, n: usize) -> Vec<u8> {
    let me = &raw[k];
    let mut out = vec![NONE; me.len()];
    let mut best = vec![0f32; me.len()];
    let mut count = vec![0usize; n];
    me.iter().filter(|&&c| c != NONE).for_each(|&c| count[c as usize] += 1);
    let (mut f, mut tmp) = (vec![0.0; me.len()], vec![0.0; me.len()]);
    for c in (0..n).filter(|&c| count[c] > 0) {
        let c = c as u8;
        f.fill(0.0);
        let below = |n: usize| k.checked_sub(n).map(|j| &raw[j]);
        for (r, q) in [
            (Some(me), 1.0),
            (below(1), 0.7),
            (raw.get(k + 1), 0.7),
            (below(2), 0.3),
            (raw.get(k + 2), 0.3),
        ] {
            for (f, r) in f.iter_mut().zip(r.into_iter().flatten()) {
                *f += if *r == c { q } else { 0.0 };
            }
        }
        blur(&mut f, &mut tmp, w, s.area.grow(1), kernel(1.3));
        blur(&mut f, &mut tmp, w, s.area.grow(1), kernel(1.0));
        for i in 0..me.len() {
            if me[i] != NONE && f[i] > best[i] {
                (best[i], out[i]) = (f[i], c);
            }
        }
    }
    out
}

/// Repaints colours that cover little and look much like another colour of the layer: every colour costs a drawing step.
fn merge(mut l: Vec<u8>, pal: &[[f32; 3]], limit: f32) -> Vec<u8> {
    let mut n = vec![0usize; pal.len()];
    l.iter().filter(|&&c| c != NONE).for_each(|&c| n[c as usize] += 1);
    let mut to: Vec<u8> = (0..pal.len() as u8).collect();
    let d2 = |a: usize, b: usize| (0..3).map(|k| (pal[a][k] - pal[b][k]).powi(2)).sum::<f32>();
    loop {
        let used: Vec<usize> = (0..n.len()).filter(|&c| n[c] > 0).collect();
        let pair = |&a: &usize| {
            let b = used
                .iter()
                .copied()
                .filter(|&b| b != a && n[b] >= n[a])
                .min_by(|&x, &y| d2(a, x).total_cmp(&d2(a, y)))?;
            Some((n[a] as f32 * d2(a, b), a, b))
        };
        let Some((_, a, b)) = used
            .iter()
            .filter_map(pair)
            .min_by(|x, y| x.0.total_cmp(&y.0))
            .filter(|m| m.0 < limit)
        else {
            break;
        };
        n[b] += std::mem::take(&mut n[a]);
        to.iter_mut().filter(|t| **t == a as u8).for_each(|t| *t = b as u8);
    }
    l.iter_mut().filter(|c| **c != NONE).for_each(|c| *c = to[*c as usize]);
    l
}

fn alike(a: &Slice, la: &[u8], b: &Slice, lb: &[u8], w: usize) -> bool {
    let n = a.solid.len();
    let moved = |i: usize| a.solid[i] != b.solid[i];
    let recoloured = |i: usize| {
        (la[i] != lb[i] && la[i] != NONE && lb[i] != NONE)
            || (la[i] == NONE) != (lb[i] == NONE) && lb[i] != NONE
    };
    let square = |i: usize, s: usize, f: &dyn Fn(usize) -> bool| (0..s).all(|y| (0..s).all(|x| f(i + y * w + x)));
    !(0..n - 2 * w - 2).any(|i| (moved(i) && square(i, 2, &moved)) || (recoloured(i) && square(i, 3, &recoloured)))
}

// ---------------------------------------------------------------- outlines

fn outline(f: &[f32], w: usize, b: Box2, iso: f32, eps: f32, min_area: f32, map: &impl Fn([f32; 2]) -> [f32; 2]) -> Shape {
    trace(f, w, b, iso)
        .iter()
        .filter(|l| area(l).abs() >= min_area)
        .filter_map(|l| fit(l, eps, map))
        .collect()
}

/// Silhouette in the main colour, then one patch per remaining colour.
fn paint(f: &[f32], s: &Slice, lab: &[u8], w: usize, map: &impl Fn([f32; 2]) -> [f32; 2]) -> Vec<(u8, Shape)> {
    let Some(order) = ranking(lab, 5) else { return vec![] };
    let wide = spread(lab, w, s.area);
    let mut out = vec![(order[0], ground(&wide, order[0], f, w, s.area, map))];
    out.extend(order[1..].iter().map(|&c| (c, patch(&wide, lab, c, f, w, map))));
    out.retain(|p| !p.1.is_empty());
    out
}

fn ranking(lab: &[u8], min: usize) -> Option<Vec<u8>> {
    let mut n = [0usize; 256];
    lab.iter().for_each(|&c| n[c as usize] += 1);
    let mut o: Vec<u8> = (0..NONE).filter(|&c| n[c as usize] > 0).collect();
    o.sort_by_key(|&c| std::cmp::Reverse(n[c as usize]));
    let first = *o.first()?;
    o.retain(|&c| c == first || n[c as usize] >= min);
    Some(o)
}

/// Continues every colour a few cells past the visible ring, so that patches end exactly on the silhouette.
fn spread(lab: &[u8], w: usize, b: Box2) -> Vec<u8> {
    let mut o = lab.to_vec();
    let mut front: Vec<usize> = (0..lab.len()).filter(|&i| lab[i] != NONE).collect();
    let b = b.grow(3);
    for _ in 0..3 {
        let mut next = vec![];
        for i in front {
            for j in [i - 1, i + 1, i - w, i + w] {
                if o[j] == NONE && (b.x0..b.x1).contains(&(j % w)) && (b.y0..b.y1).contains(&(j / w)) {
                    o[j] = o[i];
                    next.push(j);
                }
            }
        }
        front = next;
    }
    o
}

/// The main colour fills the silhouette but stays just short of its edge where another colour is painted on
/// top, otherwise it would shine through as a hairline around every layer.
fn ground(wide: &[u8], c: u8, sil: &[f32], w: usize, b: Box2, map: &impl Fn([f32; 2]) -> [f32; 2]) -> Shape {
    let mut f: Vec<f32> = wide.iter().map(|&l| (l != c && l != NONE) as u8 as f32).collect();
    blur(&mut f, &mut vec![0.0; wide.len()], w, b.grow(1), kernel(0.8));
    f.iter_mut().zip(sil).for_each(|(f, s)| *f = (0.8 - *f).min(s - ISO));
    outline(&f, w, b, 0.0, EPS, 1.0, map)
}

/// Outline of colour `c`, cut by the silhouette field.
fn patch(wide: &[u8], lab: &[u8], c: u8, sil: &[f32], w: usize, map: &impl Fn([f32; 2]) -> [f32; 2]) -> Shape {
    let n = lab.len();
    let mut fill: Vec<u8> = wide.iter().map(|&l| (l == c) as u8).collect();
    // Holes that contain nothing visible need no outline of their own.
    let mut reached = fill.clone();
    flood2(&mut reached, w, n / w);
    for s in 0..n {
        if reached[s] == 1 {
            continue;
        }
        let (mut comp, mut at, mut seen) = (vec![s], 0, 0);
        reached[s] = 1;
        while at < comp.len() {
            let i = comp[at];
            at += 1;
            seen += (lab[i] != NONE) as usize;
            for j in [i - 1, i + 1, i - w, i + w] {
                if reached[j] == 0 {
                    reached[j] = 1;
                    comp.push(j);
                }
            }
        }
        if seen < 4 {
            comp.iter().for_each(|&i| fill[i] = 1);
        }
    }
    let Some(b) = Box2::of((0..n).filter(|&i| fill[i] == 1 && sil[i] > ISO), w) else {
        return vec![];
    };
    let mut f: Vec<f32> = fill.iter().map(|&v| v as f32).collect();
    blur(&mut f, &mut vec![0.0; n], w, b.grow(1), kernel(0.8));
    f.iter_mut().zip(sil).for_each(|(f, s)| *f = (*f - 0.42).min(s - ISO));
    outline(&f, w, b, 0.0, EPS2, 6.0, map)
}

/// Finds parts of a layer so thin that daylight would show between it and the next one, and how many
/// copies close them.
fn bridge(
    a: &Slice,
    b: &Slice,
    vis: &[u8],
    lab: &[u8],
    w: usize,
    tilt: f32,
    join: &impl Fn(Vec<u8>) -> Vec<u8>,
    map: &impl Fn([f32; 2]) -> [f32; 2],
) -> (usize, Vec<(u8, Shape)>) {
    let step = 2.0 / tilt.to_radians().tan();
    let az = azimuths();
    let gaps = |n: usize| -> Vec<usize> {
        let r = step / 2.0 / n as f32;
        let hit = |i: usize| {
            let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
            az[..18].iter().any(|(s, c)| {
                let at = |m: &[u8], k: f32| {
                    m.get((y + k * s * r).max(0.0) as usize * w + ((x + k * c * r).max(0.0) as usize).min(w - 1))
                        .copied()
                        .unwrap_or(0)
                };
                (at(&a.solid, 1.0) == 0 && at(&b.solid, -1.0) == 0) || (at(&a.solid, -1.0) == 0 && at(&b.solid, 1.0) == 0)
            })
        };
        let g: Vec<u8> = (0..a.solid.len())
            .map(|i| (a.solid[i] & b.solid[i] & vis[i] == 1 && hit(i)) as u8)
            .collect();
        // single cells are outline noise
        let around = |i: usize| {
            [i - w, i, i + w]
                .iter()
                .map(|&r| (g[r - 1] + g[r] + g[r + 1]) as usize)
                .sum::<usize>()
        };
        (0..g.len()).filter(|&i| g[i] == 1 && around(i) >= 3).collect()
    };
    let g = gaps(1);
    if g.is_empty() {
        return (0, vec![]);
    }
    let copies = (1..=3).find(|&n| gaps(n + 1).is_empty()).unwrap_or(3);
    let r = (step / 2.0).ceil() as usize + 1;
    let r = r.min(4);
    let mut m = vec![NONE; lab.len()];
    let mut any = vec![false; lab.len()];
    for i in g {
        for y in i / w - r..=i / w + r + 1 {
            for x in i % w - r..=i % w + r + 1 {
                let j = y * w + x;
                if a.solid[j] & b.solid[j] == 1 {
                    any[j] = true;
                    m[j] = lab[j];
                }
            }
        }
    }
    let m = join(m);
    let Some(order) = ranking(&m, 8) else { return (0, vec![]) };
    let mut f: Vec<f32> = any.iter().map(|&v| v as u8 as f32).collect();
    let Some(area) = Box2::of((0..f.len()).filter(|&i| any[i]), w) else {
        return (0, vec![]);
    };
    blur(&mut f, &mut vec![0.0; lab.len()], w, area, kernel(0.8));
    let wide = spread(&m, w, area);
    let mut out = vec![(order[0], ground(&wide, order[0], &f, w, area, map))];
    for &c in &order[1..] {
        out.push((c, patch(&wide, &m, c, &f, w, map)));
    }
    out.retain(|p| !p.1.is_empty());
    (copies, out)
}
