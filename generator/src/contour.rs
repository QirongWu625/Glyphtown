//! Smooth outlines from scalar fields.

/// Closed outline; `true` marks on-curve points. Two neighbouring off-curve points imply an on-curve
/// point half way between them, exactly as in TrueType, so curves cost no more points than polygons.
pub type Contour = Vec<(i32, i32, bool)>;

/// Separable Gaussian-like blur (5 taps) inside the box, using `tmp` as scratch.
pub fn blur(f: &mut [f32], tmp: &mut [f32], w: usize, b: Box2, k: [f32; 3]) {
    let b = b.grow(2);
    for y in b.y0..b.y1 {
        let r = y * w;
        for x in b.x0..b.x1 {
            let i = r + x;
            tmp[i] = k[0] * f[i] + k[1] * (f[i - 1] + f[i + 1]) + k[2] * (f[i - 2] + f[i + 2]);
        }
    }
    for y in b.y0..b.y1 {
        for x in b.x0..b.x1 {
            let i = y * w + x;
            let up = |n: usize| if y + n < b.y1 { tmp[i + n * w] } else { 0.0 };
            let dn = |n: usize| if y >= b.y0 + n { tmp[i - n * w] } else { 0.0 };
            f[i] = k[0] * tmp[i] + k[1] * (up(1) + dn(1)) + k[2] * (up(2) + dn(2));
        }
    }
}

pub fn kernel(sigma: f32) -> [f32; 3] {
    let g = |x: f32| (-x * x / (2.0 * sigma * sigma)).exp();
    let s = 1.0 + 2.0 * (g(1.0) + g(2.0));
    [1.0 / s, g(1.0) / s, g(2.0) / s]
}

#[derive(Clone, Copy, Debug)]
pub struct Box2 {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Box2 {
    pub fn of(m: impl Iterator<Item = usize>, w: usize) -> Option<Box2> {
        let mut b = Box2 {
            x0: usize::MAX,
            y0: usize::MAX,
            x1: 0,
            y1: 0,
        };
        for i in m {
            let (x, y) = (i % w, i / w);
            b = Box2 {
                x0: b.x0.min(x),
                y0: b.y0.min(y),
                x1: b.x1.max(x + 1),
                y1: b.y1.max(y + 1),
            };
        }
        (b.x1 > 0).then_some(b)
    }
    /// Callers keep at least `voxel::PAD` empty cells around every mask, so this stays inside the grid.
    pub fn grow(self, n: usize) -> Box2 {
        Box2 {
            x0: self.x0 - n,
            y0: self.y0 - n,
            x1: self.x1 + n,
            y1: self.y1 + n,
        }
    }
}

/// Marching squares. The inside (f > iso) is on the left of every loop, so holes run the other way.
pub fn trace(f: &[f32], w: usize, b: Box2, iso: f32) -> Vec<Vec<[f32; 2]>> {
    let b = b.grow(3);
    let bw = b.x1 - b.x0;
    // one outgoing link per crossed grid edge: 2*cell = edge to the right, 2*cell+1 = edge upward
    let mut next = vec![u32::MAX; 2 * bw * (b.y1 - b.y0)];
    let mut starts = vec![];
    let id = |x: usize, y: usize, v: usize| (2 * ((y - b.y0) * bw + (x - b.x0)) + v) as u32;
    for y in b.y0..b.y1 - 1 {
        for x in b.x0..b.x1 - 1 {
            let i = y * w + x;
            let c = [f[i], f[i + 1], f[i + 1 + w], f[i + w]];
            let m = c.iter().enumerate().fold(0, |m, (k, v)| m | ((*v > iso) as usize) << k);
            if m == 0 || m == 15 {
                continue;
            }
            let (bo, r, t, l) = (id(x, y, 0), id(x + 1, y, 1), id(x, y + 1, 0), id(x, y, 1));
            let mut seg = |a: u32, z: u32| {
                next[a as usize] = z;
                starts.push(a);
            };
            match m {
                1 => seg(bo, l),
                2 => seg(r, bo),
                3 => seg(r, l),
                4 => seg(t, r),
                6 => seg(t, bo),
                7 => seg(t, l),
                8 => seg(l, t),
                9 => seg(bo, t),
                11 => seg(r, t),
                12 => seg(l, r),
                13 => seg(bo, r),
                14 => seg(l, bo),
                _ => {
                    let joined = c.iter().sum::<f32>() > 4.0 * iso;
                    match (m == 5, joined) {
                        (true, true) => (seg(bo, r), seg(t, l)),
                        (true, false) => (seg(bo, l), seg(t, r)),
                        (false, true) => (seg(l, bo), seg(r, t)),
                        (false, false) => (seg(r, bo), seg(l, t)),
                    };
                }
            }
        }
    }
    let point = |e: u32| {
        let c = e as usize / 2;
        let (x, y) = (c % bw + b.x0, c / bw + b.y0);
        let i = y * w + x;
        let v = e & 1 == 1;
        let (p, q) = (f[i], f[if v { i + w } else { i + 1 }]);
        let t = ((iso - p) / (q - p)).clamp(0.0, 1.0);
        // samples sit in cell centres
        if v {
            [x as f32 + 0.5, y as f32 + 0.5 + t]
        } else {
            [x as f32 + 0.5 + t, y as f32 + 0.5]
        }
    };
    let mut out = vec![];
    for s in starts {
        if next[s as usize] == u32::MAX {
            continue;
        }
        let (mut e, mut loop_) = (s, vec![]);
        while next[e as usize] != u32::MAX {
            loop_.push(point(e));
            e = std::mem::replace(&mut next[e as usize], u32::MAX);
        }
        if loop_.len() > 3 {
            out.push(loop_);
        }
    }
    out
}

pub fn area(p: &[[f32; 2]]) -> f32 {
    (0..p.len())
        .map(|i| (p[i], p[(i + 1) % p.len()]))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum::<f32>()
        / 2.0
}

/// Douglas-Peucker on a closed loop.
fn simplify(p: &[[f32; 2]], eps: f32) -> Vec<[f32; 2]> {
    let d2 = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
    let far = |i: usize| {
        (0..p.len())
            .max_by(|&a, &b| d2(p[a], p[i]).total_cmp(&d2(p[b], p[i])))
            .unwrap()
    };
    let a = far(0);
    let b = far(a);
    let (a, b) = (a.min(b), a.max(b));
    let n = p.len();
    let mut keep = vec![false; n];
    (keep[a], keep[b]) = (true, true);
    let mut todo = vec![(a, b), (b, a + n)];
    while let Some((i, j)) = todo.pop() {
        if j <= i + 1 {
            continue;
        }
        let (s, e) = (p[i % n], p[j % n]);
        let (dx, dy) = (e[0] - s[0], e[1] - s[1]);
        let l2 = (dx * dx + dy * dy).max(1e-9);
        let (mut best, mut at) = (0.0, i);
        for k in i + 1..j {
            let q = p[k % n];
            let t = (((q[0] - s[0]) * dx + (q[1] - s[1]) * dy) / l2).clamp(0.0, 1.0);
            let d = d2(q, [s[0] + t * dx, s[1] + t * dy]);
            if d > best {
                (best, at) = (d, k);
            }
        }
        if best > eps * eps {
            keep[at % n] = true;
            todo.push((i, at));
            todo.push((at, j));
        }
    }
    (0..n).filter(|&i| keep[i]).map(|i| p[i]).collect()
}

/// Traced loop -> compact quadratic outline that passes through the simplified vertices.
/// `map` converts cells to output units.
pub fn fit(p: &[[f32; 2]], eps: f32, map: impl Fn([f32; 2]) -> [f32; 2]) -> Option<Contour> {
    let v = simplify(p, eps);
    let n = v.len();
    if n < 3 {
        return None;
    }
    let corner: Vec<bool> = (0..n)
        .map(|i| {
            let (a, b, c) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
            let (u, w) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
            let l = (u[0].hypot(u[1]) * w[0].hypot(w[1])).max(1e-9);
            (u[0] * w[0] + u[1] * w[1]) / l < 0.5
        })
        .collect();
    // The curve at an off-curve vertex is (previous + 6*own + next)/8; push controls outward to compensate.
    let mut c = v.clone();
    for _ in 0..3 {
        let o = c.clone();
        for i in (0..n).filter(|&i| !corner[i]) {
            let (a, b) = ((i + n - 1) % n, (i + 1) % n);
            for k in 0..2 {
                let mid = |j: usize| if corner[j] { o[j][k] } else { (o[j][k] + o[i][k]) / 2.0 };
                let on = (mid(a) + 2.0 * o[i][k] + mid(b)) / 4.0;
                c[i][k] += (v[i][k] - on).clamp(-0.5, 0.5);
            }
        }
    }
    let mut out: Contour = vec![];
    for i in 0..n {
        let q = map(c[i]);
        let q = (q[0].round() as i32, q[1].round() as i32, corner[i]);
        if out.last().is_none_or(|l| (l.0, l.1) != (q.0, q.1)) {
            out.push(q);
        }
    }
    (out.len() > 2).then_some(out)
}
