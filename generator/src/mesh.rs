//! Triangle soup with colour. World space here is always x right, y away from the viewer, z up.
use std::sync::Arc;

pub type V3 = [f32; 3];

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn len(a: V3) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// RGBA8 image with a box-filtered mip chain.
pub struct Texture {
    mips: Vec<(u32, u32, Vec<[u8; 4]>)>,
}

impl Texture {
    pub fn new(w: u32, h: u32, px: Vec<[u8; 4]>) -> Self {
        let mut mips = vec![(w, h, px)];
        while mips.last().is_some_and(|m| m.0 > 1 && m.1 > 1) {
            let (w, h, p) = mips.last().unwrap();
            let (nw, nh) = (w / 2, h / 2);
            let mut q = Vec::with_capacity((nw * nh) as usize);
            for y in 0..nh {
                for x in 0..nw {
                    let i = (2 * y * w + 2 * x) as usize;
                    let (a, b, c, d) = (p[i], p[i + 1], p[i + *w as usize], p[i + *w as usize + 1]);
                    q.push(std::array::from_fn(|k| {
                        ((a[k] as u16 + b[k] as u16 + c[k] as u16 + d[k] as u16 + 2) / 4) as u8
                    }));
                }
            }
            mips.push((nw, nh, q));
        }
        Texture { mips }
    }

    pub fn decode(bytes: &[u8]) -> crate::Result<Self> {
        let im = image::load_from_memory(bytes)
            .map_err(|e| format!("texture: {e}"))?
            .into_rgba8();
        let (w, h) = im.dimensions();
        Ok(Self::new(
            w,
            h,
            im.into_raw().chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect(),
        ))
    }

    /// Mip level whose texels are about one sample apart. `uv_area` and `cells` cover the same triangle.
    pub fn level(&self, uv_area: f32, cells: f32) -> usize {
        let texels = uv_area * (self.mips[0].0 * self.mips[0].1) as f32;
        let l = 0.5 * (texels / cells.max(1e-9)).max(1.0).log2();
        (l.round() as usize).min(self.mips.len() - 1)
    }

    pub fn get(&self, uv: [f32; 2], level: usize) -> [u8; 4] {
        let (w, h, p) = &self.mips[level];
        let x = ((uv[0] - uv[0].floor()) * *w as f32) as u32;
        let y = ((uv[1] - uv[1].floor()) * *h as f32) as u32;
        p[(y.min(h - 1) * w + x.min(w - 1)) as usize]
    }
}

#[derive(Clone)]
pub struct Material {
    /// sRGB, 0..1, with alpha.
    pub color: [f32; 4],
    pub texture: Option<Arc<Texture>>,
    pub emissive: [f32; 3],
    pub emissive_texture: Option<Arc<Texture>>,
    /// Samples below this alpha are treated as empty space.
    pub cutoff: f32,
}

impl Default for Material {
    fn default() -> Self {
        Material {
            color: [0.8, 0.8, 0.8, 1.0],
            texture: None,
            emissive: [0.0; 3],
            emissive_texture: None,
            cutoff: 0.0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Tri {
    pub p: [V3; 3],
    pub uv: [[f32; 2]; 3],
    /// Per-corner sRGB tint, multiplied with the material.
    pub tint: [V3; 3],
    pub mat: u32,
}

#[derive(Default)]
pub struct Mesh {
    pub tris: Vec<Tri>,
    pub mats: Vec<Material>,
}

impl Mesh {
    pub fn push(&mut self, p: [V3; 3], mat: u32) {
        self.tris.push(Tri {
            p,
            uv: [[0.0; 2]; 3],
            tint: [[1.0; 3]; 3],
            mat,
        });
    }

    pub fn bounds(&self) -> (V3, V3) {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in self.tris.iter().flat_map(|t| t.p) {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        (lo, hi)
    }

    pub fn map(&mut self, f: impl Fn(V3) -> V3) {
        for t in &mut self.tris {
            t.p = t.p.map(&f);
        }
    }

    /// Drops triangles with broken coordinates and checks that something is left.
    pub fn clean(&mut self) -> crate::Result<()> {
        self.tris.retain(|t| t.p.iter().flatten().all(|v| v.is_finite()));
        if self.tris.is_empty() {
            return Err("the model has no triangles".into());
        }
        Ok(())
    }
}

/// How the file's axes map to ours.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Up {
    Y,
    Z,
}

pub fn orient(mesh: &mut Mesh, up: Up, yaw_deg: f32) {
    let (s, c) = yaw_deg.to_radians().sin_cos();
    mesh.map(|p| {
        let q = if up == Up::Y { [p[0], -p[2], p[1]] } else { p };
        [q[0] * c - q[1] * s, q[0] * s + q[1] * c, q[2]]
    });
}

pub fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.0031308 {
        v.max(0.0) * 12.92
    } else {
        1.055 * v.min(1.0).powf(1.0 / 2.4) - 0.055
    }
}
pub fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

pub fn parse_hex(s: &str) -> Option<[f32; 3]> {
    let s = s.trim_start_matches('#');
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some([16, 8, 0].map(|k| ((v >> k) & 255) as f32 / 255.0))
}
