//! Mesh -> solid voxel grid with surface colours.
use crate::mesh::*;
use rayon::prelude::*;

pub struct Grid {
    pub w: usize,
    pub h: usize,
    pub d: usize,
    /// 1 = solid, one byte per cell, x fastest, z slowest.
    pub solid: Vec<u8>,
    /// Per z plane: (cell index in plane, mean sRGB, weight), sorted by index.
    pub color: Vec<Vec<(u32, [f32; 3], f32)>>,
}

/// Empty cells kept around the model on every side.
pub const PAD: usize = 6;
/// Distance between surface samples, in cells. Below 1/sqrt(3) no cell on the surface is missed.
const STEP: f32 = 0.5;
const SLAB: usize = 4;

/// `cells` is the number of cells along the longest side.
pub fn voxelize(mesh: &Mesh, cells: usize, light: f32) -> Grid {
    let (lo, hi) = mesh.bounds();
    let ext = sub(hi, lo);
    let e = ext.iter().cloned().fold(1e-9, f32::max) / (cells as f32 - 0.02);
    // an even depth lets every layer pair two planes
    let dim = |v: f32| ((v / e).ceil() as usize).max(1) + 2 * PAD;
    let (w, h, d) = (dim(ext[0]), dim(ext[1]), dim(ext[2]).next_multiple_of(2));
    let org = lo.map(|v| v / e - PAD as f32 - 0.01);

    // Some files wind their triangles inside out; the sign of the volume tells.
    let mid: V3 = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
    let volume: f32 = mesh
        .tris
        .iter()
        .map(|t| {
            let [a, b, c] = t.p.map(|p| sub(p, mid).map(|v| v / e));
            let n = cross(b, c);
            a[0] * n[0] + a[1] * n[1] + a[2] * n[2]
        })
        .sum();
    let facing = if volume < 0.0 { -1.0 } else { 1.0 };
    // Triangles by slab, so each slab is filled independently.
    let slabs = d.div_ceil(SLAB);
    let mut bins: Vec<Vec<u32>> = vec![vec![]; slabs];
    for (i, t) in mesh.tris.iter().enumerate() {
        let z = t.p.map(|p| p[2] / e - org[2]);
        let (a, b) = (z[0].min(z[1]).min(z[2]), z[0].max(z[1]).max(z[2]));
        for s in bins
            .iter_mut()
            .take((b as usize / SLAB + 1).min(slabs))
            .skip(a as usize / SLAB)
        {
            s.push(i as u32);
        }
    }

    let mut color: Vec<Vec<_>> = bins
        .par_iter()
        .enumerate()
        .flat_map_iter(|(si, bin)| {
            let mut acc = vec![[0f32; 4]; w * h * SLAB];
            let z0 = (si * SLAB) as f32;
            for &ti in bin {
                sample(&mesh.tris[ti as usize], &mesh.mats, e, org, facing, light, |p, c, wt| {
                    let z = p[2] - z0;
                    if z < 0.0 || z >= SLAB as f32 {
                        return;
                    }
                    let i = (z as usize * h + p[1] as usize) * w + p[0] as usize;
                    if let Some(a) = acc.get_mut(i) {
                        let c = c();
                        if let Some(c) = c {
                            for k in 0..3 {
                                a[k] += c[k] * wt;
                            }
                            a[3] += wt;
                        }
                    }
                });
            }
            (0..SLAB)
                .map(|z| {
                    acc[z * w * h..(z + 1) * w * h]
                        .iter()
                        .enumerate()
                        .filter(|(_, a)| a[3] > 0.0)
                        .map(|(i, a)| (i as u32, [a[0] / a[3], a[1] / a[3], a[2] / a[3]], a[3]))
                        .collect()
                })
                .collect::<Vec<_>>()
        })
        .collect();
    color.truncate(d);
    color.resize(d, vec![]);

    let n = w * h;
    let mut solid = vec![0u8; n * d];
    solid
        .par_chunks_mut(n)
        .zip(&color)
        .for_each(|(p, c)| c.iter().for_each(|c| p[c.0 as usize] = 1));
    fill(&mut solid, w, h, d);
    // Colour comes from cells that touch air; anything deeper, like a bottle neck under its cap, must not shine through.
    color.par_iter_mut().enumerate().for_each(|(z, c)| {
        c.retain(|c| {
            let i = z * n + c.0 as usize;
            [i - 1, i + 1, i - w, i + w, i - n, i + n].iter().any(|&j| solid[j] == 0)
        })
    });
    Grid { w, h, d, solid, color }
}

/// Walks a triangle in rows, calling `f(cell position, lazy colour, area weight)`.
fn sample(
    t: &Tri,
    mats: &[Material],
    e: f32,
    org: V3,
    facing: f32,
    strength: f32,
    mut f: impl FnMut(V3, &dyn Fn() -> Option<[f32; 3]>, f32),
) {
    let p = t.p.map(|p| [p[0] / e - org[0], p[1] / e - org[1], p[2] / e - org[2]]);
    let l = [len(sub(p[2], p[1])), len(sub(p[0], p[2])), len(sub(p[1], p[0]))];
    // apex opposite the longest side: rows stay short even for needle triangles
    let a = (0..3).max_by(|&i, &j| l[i].total_cmp(&l[j])).unwrap();
    let (b, c) = ((a + 1) % 3, (a + 2) % 3);
    let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    let area2 = len(n);
    let height = area2 / l[a].max(1e-9);
    let rows = (height / STEP).ceil().max(1.0) as usize;
    // Light comes from above, slightly left and front, and turns with the model.
    let light = if area2 > 0.0 {
        let n = n.map(|v| v / area2 * facing);
        let up = 0.75 * n[2].abs() + 0.25 * (-0.8 * n[0] - 0.6 * n[1]);
        1.0 - strength * (1.0 - up.clamp(-0.25, 0.75) / 0.75)
    } else {
        1.0
    };
    let m = &mats[t.mat as usize];
    let uv_area = 0.5
        * ((t.uv[1][0] - t.uv[0][0]) * (t.uv[2][1] - t.uv[0][1]) - (t.uv[2][0] - t.uv[0][0]) * (t.uv[1][1] - t.uv[0][1])).abs();
    let lv = m.texture.as_ref().map_or(0, |x| x.level(uv_area, area2 / 2.0));
    let le = m.emissive_texture.as_ref().map_or(0, |x| x.level(uv_area, area2 / 2.0));
    let wt = (area2 * 0.5).max(1e-4) / ((rows + 1) as f32 * (l[a] / STEP / 2.0 + 1.0));
    for r in 0..=rows {
        let v = r as f32 / rows as f32;
        let cols = (l[a] * v / STEP).ceil().max(1.0) as usize;
        for k in 0..=cols {
            let u = k as f32 / cols as f32;
            let mut q = [0.0; 3];
            q[a] = 1.0 - v;
            q[b] = v * (1.0 - u);
            q[c] = v * u;
            let pos = std::array::from_fn(|i| q[0] * p[0][i] + q[1] * p[1][i] + q[2] * p[2][i]);
            let shade = || {
                let uv = std::array::from_fn(|i| q[0] * t.uv[0][i] + q[1] * t.uv[1][i] + q[2] * t.uv[2][i]);
                let mut c = m.color;
                if let Some(x) = &m.texture {
                    let s = x.get(uv, lv);
                    for i in 0..4 {
                        c[i] *= s[i] as f32 / 255.0;
                    }
                }
                if c[3] < m.cutoff {
                    return None;
                }
                let em = m.emissive_texture.as_ref().map_or([255; 4], |x| x.get(uv, le));
                Some(std::array::from_fn(|i| {
                    let tint = q[0] * t.tint[0][i] + q[1] * t.tint[1][i] + q[2] * t.tint[2][i];
                    (c[i] * tint * light + m.emissive[i] * em[i] as f32 / 255.0).clamp(0.0, 1.0)
                }))
            };
            f(pos, &shade, wt);
        }
    }
}

/// Turns the shell into a solid: everything outside air cannot reach, plus hollows no camera can look into
/// (models that are open underneath, or made of loose sheets).
fn fill(g: &mut [u8], w: usize, h: usize, d: usize) {
    let n = w * h;
    // 0 = unknown, 1 = surface, 2 = air
    let mut todo = vec![0u32];
    g[0] = 2;
    while let Some(i) = todo.pop() {
        let i = i as usize;
        let (x, y, z) = (i % w, i / w % h, i / n);
        let mut go = |ok: bool, j: usize| {
            if ok && g[j] == 0 {
                g[j] = 2;
                todo.push(j as u32);
            }
        };
        go(x > 0, i.wrapping_sub(1));
        go(x + 1 < w, i + 1);
        go(y > 0, i.wrapping_sub(w));
        go(y + 1 < h, i + w);
        go(z > 0, i.wrapping_sub(n));
        go(z + 1 < d, i + n);
    }
    // Air that is enclosed within its own plane may be a hidden hollow.
    let holes: Vec<Vec<u32>> = g
        .par_chunks(n)
        .map(|p| {
            if !p.contains(&1) {
                return vec![];
            }
            let mut seen = p.iter().map(|&v| (v != 2) as u8).collect::<Vec<_>>();
            flood2(&mut seen, w, h);
            (0..n as u32).filter(|&i| seen[i as usize] == 0).collect()
        })
        .collect();
    if holes.iter().all(|h| h.is_empty()) {
        g.par_iter_mut().for_each(|v| *v = (*v != 2) as u8);
        return;
    }
    let dirs: Vec<(f32, f32, f32)> = [15f32, 35.0, 60.0]
        .iter()
        .flat_map(|t| (0..12).map(move |a| (t.to_radians(), (a as f32 * 30.0 + 7.0).to_radians())))
        .map(|(t, a)| (t.cos() * a.cos(), t.cos() * a.sin(), t.sin()))
        .collect();
    let gr: &[u8] = g;
    // Decide once per 4x4x4 block; hollows are large compared with that.
    let blocked = |x: usize, y: usize, z: usize| {
        // a few rays slip through the corners of one-cell walls, so a handful of escapes does not count
        dirs.iter()
            .filter(|r| {
                let (mut px, mut py, mut pz) = (x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
                loop {
                    px += r.0 * 0.8;
                    py += r.1 * 0.8;
                    pz += r.2 * 0.8;
                    if px < 0.0 || py < 0.0 || px >= w as f32 || py >= h as f32 || pz >= d as f32 {
                        return true;
                    }
                    if gr[(pz as usize * h + py as usize) * w + px as usize] == 1 {
                        return false;
                    }
                }
            })
            .take(4)
            .count()
            < 4
    };
    let hidden: Vec<Vec<u32>> = holes
        .par_chunks(4)
        .enumerate()
        .flat_map_iter(|(k, planes)| {
            let mut memo = std::collections::HashMap::new();
            planes
                .iter()
                .enumerate()
                .map(|(j, hs)| {
                    let xy = |i: u32| (i as usize % w, i as usize / w);
                    let mut keep = |&i: &u32| {
                        let (x, y) = xy(i);
                        *memo.entry((x / 4, y / 4)).or_insert_with(|| blocked(x, y, 4 * k + j))
                    };
                    majority(hs, w, hs.iter().map(&mut keep).collect())
                })
                .collect::<Vec<_>>()
        })
        .collect();
    g.par_chunks_mut(n)
        .zip(&hidden)
        .for_each(|(p, hs)| hs.iter().for_each(|&i| p[i as usize] = 1));
    g.par_iter_mut().for_each(|v| *v = (*v != 2) as u8);
}

/// Cells of `hs` to fill: those marked hidden, plus the rest of every connected patch that is mostly hidden.
fn majority(hs: &[u32], w: usize, hidden: Vec<bool>) -> Vec<u32> {
    let mut left: std::collections::HashMap<u32, bool> = hs.iter().copied().zip(hidden.iter().copied()).collect();
    let mut out = vec![];
    for &s in hs {
        let Some(h) = left.remove(&s) else { continue };
        let (mut comp, mut at) = (vec![(s, h)], 0);
        while at < comp.len() {
            let i = comp[at].0;
            at += 1;
            for j in [i - 1, i + 1, i - w as u32, i + w as u32] {
                if let Some(h) = left.remove(&j) {
                    comp.push((j, h));
                }
            }
        }
        let most = comp.iter().filter(|c| c.1).count() * 2 > comp.len();
        out.extend(comp.iter().filter(|c| c.1 || most).map(|c| c.0));
    }
    out
}

/// Marks every zero cell connected to the border as 1.
pub fn flood2(m: &mut [u8], w: usize, h: usize) {
    let mut todo: Vec<u32> = (0..w)
        .flat_map(|x| [x, (h - 1) * w + x])
        .chain((0..h).flat_map(|y| [y * w, y * w + w - 1]))
        .map(|i| i as u32)
        .collect();
    todo.retain(|&i| m[i as usize] == 0);
    todo.iter().for_each(|&i| m[i as usize] = 1);
    while let Some(i) = todo.pop() {
        let i = i as usize;
        let (x, y) = (i % w, i / w);
        for (ok, j) in [
            (x > 0, i.wrapping_sub(1)),
            (x + 1 < w, i + 1),
            (y > 0, i.wrapping_sub(w)),
            (y + 1 < h, i + w),
        ] {
            if ok && m[j] == 0 {
                m[j] = 1;
                todo.push(j as u32);
            }
        }
    }
}
