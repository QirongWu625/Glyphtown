//! Readers for glb, gltf, obj, stl, ply, off, 3mf and vox.
use crate::mesh::*;
use crate::Result;
use rayon::prelude::*;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

pub const FORMATS: &str = "glb, gltf, obj, stl, ply, off, 3mf, vox";

/// Loads a model and returns it with the up axis its format normally uses.
pub fn load(path: &Path) -> Result<(Mesh, Up)> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let read = || std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let dir = path.parent().unwrap_or(Path::new("."));
    let (mut m, up) = match ext.as_str() {
        "glb" | "gltf" => (gltf(&read()?, dir)?, Up::Y),
        "obj" => (obj(&read()?, dir)?, Up::Y),
        "stl" => (stl(&read()?)?, Up::Z),
        "ply" => (ply(&read()?)?, Up::Z),
        "off" => (off(&read()?)?, Up::Z),
        "3mf" => (threemf(&read()?)?, Up::Z),
        "vox" => (vox(&read()?)?, Up::Z),
        _ => return Err(format!("{}: unsupported format, use one of {FORMATS}", path.display())),
    };
    m.clean().map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((m, up))
}

// ---------------------------------------------------------------- helpers

fn u32le(b: &[u8], o: usize) -> Result<u32> {
    b.get(o..o + 4)
        .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
        .ok_or_else(|| "file is truncated".into())
}
fn f32le(b: &[u8], o: usize) -> Result<f32> {
    u32le(b, o).map(f32::from_bits)
}

/// Relative files named by a model may only live next to it or below it.
fn sibling(dir: &Path, name: &str) -> Result<Vec<u8>> {
    let name = name.replace('\\', "/").replace("%20", " ");
    let p = Path::new(&name);
    if p.is_absolute() || p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(format!("refusing to read {name}: it is outside the model's folder"));
    }
    std::fs::read(dir.join(p)).map_err(|e| format!("{name}: {e}"))
}

fn base64(s: &str) -> Vec<u8> {
    let (mut out, mut acc, mut n) = (Vec::with_capacity(s.len() * 3 / 4), 0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        acc = acc << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((acc >> n) as u8);
        }
    }
    out
}

fn fan(m: &mut Mesh, v: &[V3], idx: &[usize], mat: u32, tint: Option<&[V3]>, uv: Option<&[[f32; 2]]>) {
    for k in 1..idx.len().saturating_sub(1) {
        let t = [0, k, k + 1];
        let id = t.map(|i| idx[i]);
        if id.iter().any(|&i| i >= v.len()) {
            continue;
        }
        m.tris.push(Tri {
            p: id.map(|i| v[i]),
            uv: uv.map_or([[0.0; 2]; 3], |u| t.map(|i| u[i])),
            tint: tint.map_or([[1.0; 3]; 3], |c| id.map(|i| c[i])),
            mat,
        });
    }
}

// ---------------------------------------------------------------- glTF

type M4 = [[f32; 4]; 4]; // rows

const ID: M4 = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [0., 0., 0., 1.]];

fn mul(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
}
fn apply(m: &M4, p: V3) -> V3 {
    std::array::from_fn(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
}
fn from_cols(v: &[f32]) -> M4 {
    std::array::from_fn(|r| std::array::from_fn(|c| v[c * 4 + r]))
}

struct Gltf {
    j: Value,
    bufs: Vec<Vec<u8>>,
}

impl Gltf {
    fn us(v: &Value, k: &str) -> Option<usize> {
        v[k].as_u64().map(|x| x as usize)
    }

    fn view(&self, i: usize) -> Result<(&[u8], usize)> {
        let v = &self.j["bufferViews"][i];
        let b = self
            .bufs
            .get(Self::us(v, "buffer").unwrap_or(0))
            .ok_or("glTF: missing buffer")?;
        let o = Self::us(v, "byteOffset").unwrap_or(0);
        let n = Self::us(v, "byteLength").ok_or("glTF: bad bufferView")?;
        let end = o.checked_add(n).ok_or("glTF: bad bufferView")?;
        Ok((
            b.get(o..end).ok_or("glTF: bufferView is out of range")?,
            Self::us(v, "byteStride").unwrap_or(0),
        ))
    }

    /// Accessor as flat floats; normalised integers become 0..1.
    fn acc(&self, i: usize) -> Result<(Vec<f32>, usize)> {
        let a = &self.j["accessors"][i];
        if a.get("sparse").is_some() {
            return Err("glTF: sparse accessors are not supported, export without them".into());
        }
        let comps = match a["type"].as_str().unwrap_or("") {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            t => return Err(format!("glTF: unexpected accessor type {t:?}")),
        };
        let ct = a["componentType"].as_u64().unwrap_or(0);
        let size = match ct {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return Err("glTF: bad component type".into()),
        };
        let norm = a["normalized"].as_bool().unwrap_or(false);
        let count = Self::us(a, "count").unwrap_or(0);
        let (d, stride) = self.view(Self::us(a, "bufferView").ok_or("glTF: accessor has no data")?)?;
        let stride = if stride == 0 { size * comps } else { stride };
        let off = Self::us(a, "byteOffset").unwrap_or(0);
        if count > d.len() || (count > 0 && off + stride * (count - 1) + size * comps > d.len()) {
            return Err("glTF: accessor is out of range".into());
        }
        let mut out = Vec::with_capacity(count * comps);
        for e in 0..count {
            for c in 0..comps {
                let o = off + e * stride + c * size;
                let (v, max) = match ct {
                    5120 => (d[o] as i8 as f32, 127.0),
                    5121 => (d[o] as f32, 255.0),
                    5122 => (i16::from_le_bytes([d[o], d[o + 1]]) as f32, 32767.0),
                    5123 => (u16::from_le_bytes([d[o], d[o + 1]]) as f32, 65535.0),
                    5125 => (u32le(d, o)? as f32, 1.0),
                    _ => (f32le(d, o)?, 1.0),
                };
                out.push(if norm { (v / max).max(-1.0) } else { v });
            }
        }
        Ok((out, comps))
    }

    fn indices(&self, i: usize) -> Result<Vec<usize>> {
        let a = &self.j["accessors"][i];
        // u32 indices above 2^24 would lose precision as floats
        if a["componentType"].as_u64() == Some(5125) {
            let (d, _) = self.view(Self::us(a, "bufferView").ok_or("glTF: indices have no data")?)?;
            let (o, n) = (Self::us(a, "byteOffset").unwrap_or(0), Self::us(a, "count").unwrap_or(0));
            return (0..n).map(|k| u32le(d, o + 4 * k).map(|v| v as usize)).collect();
        }
        Ok(self.acc(i)?.0.into_iter().map(|v| v as usize).collect())
    }

    fn local(n: &Value) -> M4 {
        let f = |k: &str, d: &[f32]| -> Vec<f32> {
            n[k].as_array()
                .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect())
                .filter(|v: &Vec<f32>| v.len() == d.len())
                .unwrap_or(d.to_vec())
        };
        if n.get("matrix").is_some() {
            return from_cols(&f(
                "matrix",
                &[1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.],
            ));
        }
        let (t, r, s) = (
            f("translation", &[0.0; 3]),
            f("rotation", &[0., 0., 0., 1.]),
            f("scale", &[1.0; 3]),
        );
        let (x, y, z, w) = (r[0], r[1], r[2], r[3]);
        let m = [
            [1. - 2. * (y * y + z * z), 2. * (x * y - z * w), 2. * (x * z + y * w)],
            [2. * (x * y + z * w), 1. - 2. * (x * x + z * z), 2. * (y * z - x * w)],
            [2. * (x * z - y * w), 2. * (y * z + x * w), 1. - 2. * (x * x + y * y)],
        ];
        std::array::from_fn(|i| {
            if i == 3 {
                ID[3]
            } else {
                [m[i][0] * s[0], m[i][1] * s[1], m[i][2] * s[2], t[i]]
            }
        })
    }
}

fn gltf(b: &[u8], dir: &Path) -> Result<Mesh> {
    let mut bin = None;
    let json = if b.starts_with(b"glTF") {
        let (mut o, mut js) = (12, None);
        while o + 8 <= b.len() {
            let n = u32le(b, o)? as usize;
            let body = b.get(o + 8..(o + 8).saturating_add(n)).ok_or("glb is truncated")?;
            match &b[o + 4..o + 8] {
                b"JSON" => js = Some(body),
                b"BIN\0" => bin = Some(body.to_vec()),
                _ => {}
            }
            o += 8 + n;
        }
        js.ok_or("glb has no JSON chunk")?
    } else {
        b
    };
    let j: Value = serde_json::from_slice(json).map_err(|e| format!("glTF: {e}"))?;
    for e in j["extensionsRequired"].as_array().into_iter().flatten() {
        let e = e.as_str().unwrap_or("");
        if ["draco", "meshopt", "basisu"].iter().any(|k| e.contains(k)) {
            return Err(format!(
                "this glTF is compressed with {e}; export it again without compression"
            ));
        }
    }
    let uri = |u: &str| match u.strip_prefix("data:") {
        Some(d) => Ok(base64(d.split_once(',').map_or("", |x| x.1))),
        None => sibling(dir, u),
    };
    let mut bufs = vec![];
    for b in j["buffers"].as_array().into_iter().flatten() {
        bufs.push(match b["uri"].as_str() {
            Some(u) => uri(u)?,
            None => bin.take().ok_or("glTF: the binary buffer is missing")?,
        });
    }
    let g = Gltf { j, bufs };
    let j = &g.j;

    // Only decode the images we use: base colour and emissive.
    let arr = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let materials = arr(&j["materials"]);
    let img = |t: &Value| -> Option<usize> { Gltf::us(&j["textures"][Gltf::us(t, "index")?], "source") };
    let spec = "KHR_materials_pbrSpecularGlossiness";
    let base =
        |m: &Value| img(&m["pbrMetallicRoughness"]["baseColorTexture"]).or_else(|| img(&m["extensions"][spec]["diffuseTexture"]));
    let mut need: Vec<usize> = materials
        .iter()
        .flat_map(|m| [base(m), img(&m["emissiveTexture"])])
        .flatten()
        .collect();
    need.sort();
    need.dedup();
    let tex: HashMap<usize, Arc<Texture>> = need
        .par_iter()
        .map(|&i| {
            let im = &j["images"][i];
            let t = match im["uri"].as_str() {
                Some(u) => Texture::decode(&uri(u)?)?,
                None => Texture::decode(g.view(Gltf::us(im, "bufferView").ok_or("glTF: image has no data")?)?.0)?,
            };
            Ok((i, Arc::new(t)))
        })
        .collect::<Result<_>>()?;

    let mut m = Mesh::default();
    let num = |v: &Value, i: usize, d: f32| v[i].as_f64().map_or(d, |x| x as f32);
    for mt in &materials {
        let mut f = &mt["pbrMetallicRoughness"]["baseColorFactor"];
        if f.is_null() {
            f = &mt["extensions"][spec]["diffuseFactor"];
        }
        let strength = mt["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"]
            .as_f64()
            .unwrap_or(1.0);
        m.mats.push(Material {
            color: std::array::from_fn(|i| {
                if i < 3 {
                    linear_to_srgb(num(f, i, 1.0))
                } else {
                    num(f, 3, 1.0)
                }
            }),
            texture: base(mt).and_then(|i| tex.get(&i).cloned()),
            emissive: std::array::from_fn(|i| linear_to_srgb((num(&mt["emissiveFactor"], i, 0.0) * strength as f32).min(1.0))),
            emissive_texture: img(&mt["emissiveTexture"]).and_then(|i| tex.get(&i).cloned()),
            cutoff: match mt["alphaMode"].as_str() {
                Some("MASK") => mt["alphaCutoff"].as_f64().unwrap_or(0.5) as f32,
                Some("BLEND") => 0.1,
                _ => 0.0,
            },
        });
    }
    m.mats.push(Material::default());
    let fallback = m.mats.len() as u32 - 1;

    // World matrices first, because skins refer to joints anywhere in the tree.
    let nodes = arr(&j["nodes"]);
    let mut world: Vec<Option<M4>> = vec![None; nodes.len()];
    let kids = |v: &Value| -> Vec<usize> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_u64())
            .map(|x| x as usize)
            .collect()
    };
    let scene = &j["scenes"][Gltf::us(j, "scene").unwrap_or(0)]["nodes"];
    let roots = if scene.is_array() {
        kids(scene)
    } else {
        (0..nodes.len()).collect()
    };
    let mut todo: Vec<(usize, M4)> = roots.iter().map(|&r| (r, ID)).collect();
    while let Some((i, p)) = todo.pop() {
        if i >= nodes.len() || world[i].is_some() {
            continue;
        }
        let w = mul(&p, &Gltf::local(&nodes[i]));
        world[i] = Some(w);
        todo.extend(kids(&nodes[i]["children"]).into_iter().map(|c| (c, w)));
    }
    for (n, w) in nodes.iter().zip(&world) {
        let (Some(w), Some(mi)) = (w, Gltf::us(n, "mesh")) else {
            continue;
        };
        let joints: Option<Vec<M4>> = match Gltf::us(n, "skin") {
            Some(s) => {
                let sk = &j["skins"][s];
                let js = kids(&sk["joints"]);
                let ibm = Gltf::us(sk, "inverseBindMatrices").map(|a| g.acc(a)).transpose()?;
                Some(
                    js.iter()
                        .enumerate()
                        .map(|(k, &jn)| {
                            let b = ibm.as_ref().and_then(|x| x.0.get(k * 16..k * 16 + 16)).map_or(ID, from_cols);
                            mul(&world.get(jn).copied().flatten().unwrap_or(ID), &b)
                        })
                        .collect(),
                )
            }
            None => None,
        };
        for p in arr(&j["meshes"][mi]["primitives"]) {
            let mode = p["mode"].as_u64().unwrap_or(4);
            if !(4..=6).contains(&mode) {
                continue;
            }
            let at = &p["attributes"];
            let Some(pa) = Gltf::us(at, "POSITION") else { continue };
            let (pos, pc) = g.acc(pa)?;
            if pc != 3 {
                return Err("glTF: positions must be VEC3".into());
            }
            let opt = |k: &str| Gltf::us(at, k).map(|a| g.acc(a)).transpose();
            let (jt, wt) = (opt("JOINTS_0")?, opt("WEIGHTS_0")?);
            let v: Vec<V3> = pos
                .chunks_exact(3)
                .enumerate()
                .map(|(i, q)| {
                    let q = [q[0], q[1], q[2]];
                    if let (Some(jm), Some((ji, 4)), Some((wi, 4))) = (&joints, &jt, &wt) {
                        let mut o = [0.0; 3];
                        let mut sum = 0.0;
                        for k in 4 * i..4 * i + 4 {
                            let (Some(&w), Some(m)) = (wi.get(k), ji.get(k).and_then(|&x| jm.get(x as usize))) else {
                                continue;
                            };
                            let r = apply(m, q);
                            sum += w;
                            for c in 0..3 {
                                o[c] += w * r[c];
                            }
                        }
                        if sum > 0.0 {
                            return o.map(|x| x / sum);
                        }
                    }
                    apply(w, q)
                })
                .collect();
            let mat = Gltf::us(&p, "material")
                .filter(|&i| i < materials.len())
                .map_or(fallback, |i| i as u32);
            let set = |t: &Value| t["texCoord"].as_u64().unwrap_or(0);
            let uvset = materials
                .get(mat as usize)
                .map_or(0, |m| set(&m["pbrMetallicRoughness"]["baseColorTexture"]));
            let uv = opt(&format!("TEXCOORD_{uvset}"))?.filter(|u| u.1 == 2);
            let xf = &materials.get(mat as usize).unwrap_or(&Value::Null)["pbrMetallicRoughness"]["baseColorTexture"]
                ["extensions"]["KHR_texture_transform"];
            let (us, uo) = (
                [num(&xf["scale"], 0, 1.0), num(&xf["scale"], 1, 1.0)],
                [num(&xf["offset"], 0, 0.0), num(&xf["offset"], 1, 0.0)],
            );
            let col = opt("COLOR_0")?;
            let idx = match Gltf::us(&p, "indices") {
                Some(a) => g.indices(a)?,
                None => (0..v.len()).collect(),
            };
            let tri: Vec<[usize; 3]> = match mode {
                4 => idx.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
                5 => idx.windows(3).map(|c| [c[0], c[1], c[2]]).collect(),
                _ => (1..idx.len().saturating_sub(1))
                    .map(|k| [idx[0], idx[k], idx[k + 1]])
                    .collect(),
            };
            for t in tri {
                if t.iter().any(|&i| i >= v.len()) {
                    continue;
                }
                m.tris.push(Tri {
                    p: t.map(|i| v[i]),
                    uv: t.map(|i| {
                        uv.as_ref()
                            .and_then(|u| u.0.get(2 * i..2 * i + 2))
                            .map_or([0.0; 2], |u| [u[0] * us[0] + uo[0], u[1] * us[1] + uo[1]])
                    }),
                    tint: t.map(|i| {
                        col.as_ref().and_then(|(c, n)| c.get(n * i..n * i + 3)).map_or([1.0; 3], |c| {
                            [linear_to_srgb(c[0]), linear_to_srgb(c[1]), linear_to_srgb(c[2])]
                        })
                    }),
                    mat,
                });
            }
        }
    }
    Ok(m)
}

// ---------------------------------------------------------------- OBJ

fn obj(b: &[u8], dir: &Path) -> Result<Mesh> {
    let text = String::from_utf8_lossy(b);
    let mut m = Mesh::default();
    let mut names: HashMap<String, u32> = HashMap::new();
    m.mats.push(Material::default());
    let (mut v, mut vc, mut vt): (Vec<V3>, Vec<V3>, Vec<[f32; 2]>) = Default::default();
    let mut cur = 0u32;
    let mut any_color = false;
    let nums = |s: &str| -> Vec<f32> { s.split_whitespace().map_while(|x| x.parse().ok()).collect() };
    for line in text.lines() {
        let line = line.trim();
        let (k, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        match k {
            "v" => {
                let n = nums(rest);
                if n.len() < 3 {
                    return Err("obj: bad vertex".into());
                }
                v.push([n[0], n[1], n[2]]);
                any_color |= n.len() >= 6;
                vc.push(if n.len() >= 6 { [n[3], n[4], n[5]] } else { [1.0; 3] });
            }
            "vt" => {
                let n = nums(rest);
                vt.push([n.first().copied().unwrap_or(0.0), 1.0 - n.get(1).copied().unwrap_or(0.0)]);
            }
            "f" => {
                let (mut idx, mut uv) = (vec![], vec![]);
                for c in rest.split_whitespace() {
                    let mut it = c.split('/');
                    let abs = |s: Option<&str>, n: usize| -> Option<usize> {
                        let i: i64 = s?.parse().ok()?;
                        usize::try_from(if i < 0 { n as i64 + i } else { i - 1 }).ok()
                    };
                    let Some(i) = abs(it.next(), v.len()) else { continue };
                    idx.push(i);
                    uv.push(abs(it.next(), vt.len()).and_then(|t| vt.get(t).copied()).unwrap_or([0.0; 2]));
                }
                let tint = any_color.then_some(&vc[..]);
                let mat = if any_color && cur == 0 { 0 } else { cur };
                fan(&mut m, &v, &idx, mat, tint, Some(&uv));
            }
            "usemtl" => cur = names.get(rest.trim()).copied().unwrap_or(0),
            "mtllib" => match sibling(dir, rest.trim()) {
                Ok(b) => mtl(&String::from_utf8_lossy(&b), dir, &mut m, &mut names)?,
                Err(e) => eprintln!("warning: material file not read ({e}); using grey"),
            },
            _ => {}
        }
    }
    if any_color {
        m.mats[0].color = [1.0; 4];
    }
    Ok(m)
}

fn mtl(t: &str, dir: &Path, m: &mut Mesh, names: &mut HashMap<String, u32>) -> Result<()> {
    let mut cur = None;
    for line in t.lines() {
        let line = line.trim();
        let (k, r) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rgb = || -> Option<V3> {
            let n: Vec<f32> = r.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            (n.len() >= 3).then(|| [n[0], n[1], n[2]])
        };
        if k == "newmtl" {
            names.insert(r.trim().into(), m.mats.len() as u32);
            cur = Some(m.mats.len());
            m.mats.push(Material::default());
            continue;
        }
        let Some(i) = cur else { continue };
        match k {
            "Kd" => {
                if let Some(c) = rgb() {
                    m.mats[i].color[..3].copy_from_slice(&c);
                }
            }
            "Ke" => {
                if let Some(c) = rgb() {
                    m.mats[i].emissive = c.map(|x| x.clamp(0.0, 1.0));
                }
            }
            "map_Kd" => {
                // options such as "-s 1 1 1" come before the file name
                let name = if r.trim_start().starts_with('-') {
                    r.split_whitespace().last().unwrap_or("")
                } else {
                    r.trim()
                };
                match sibling(dir, name).and_then(|b| Texture::decode(&b)) {
                    Ok(t) => {
                        m.mats[i].texture = Some(Arc::new(t));
                        m.mats[i].color = [1.0; 4];
                    }
                    Err(e) => eprintln!("warning: texture skipped ({e})"),
                }
            }
            _ => {}
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- STL / OFF / PLY

fn stl(b: &[u8]) -> Result<Mesh> {
    let mut m = Mesh {
        mats: vec![Material::default()],
        ..Default::default()
    };
    let n = if b.len() >= 84 { u32le(b, 80)? as usize } else { 0 };
    if b.len() >= 84 && n.checked_mul(50).is_some_and(|x| x + 84 <= b.len()) && n > 0 {
        for t in b[84..84 + n * 50].chunks_exact(50) {
            let mut p = [[0.0; 3]; 3];
            for (i, c) in p.iter_mut().flatten().enumerate() {
                *c = f32le(t, 12 + 4 * i)?;
            }
            m.push(p, 0);
        }
        return Ok(m);
    }
    let text = String::from_utf8_lossy(b);
    let mut v = vec![];
    for l in text.lines() {
        if let Some(r) = l.trim().strip_prefix("vertex") {
            let n: Vec<f32> = r.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if n.len() != 3 {
                return Err("stl: bad vertex".into());
            }
            v.push([n[0], n[1], n[2]]);
        }
    }
    for t in v.chunks_exact(3) {
        m.push([t[0], t[1], t[2]], 0);
    }
    Ok(m)
}

fn off(b: &[u8]) -> Result<Mesh> {
    let text = String::from_utf8_lossy(b);
    let mut lines = text
        .lines()
        .map(|l| l.split('#').next().unwrap().trim())
        .filter(|l| !l.is_empty());
    let mut head = lines.next().unwrap_or("").to_string();
    if let Some(r) = head.strip_prefix("OFF") {
        head = if r.trim().is_empty() {
            lines.next().unwrap_or("").into()
        } else {
            r.trim().into()
        };
    }
    let n: Vec<usize> = head.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    if n.len() < 2 {
        return Err("off: bad header".into());
    }
    let mut v: Vec<V3> = vec![];
    for l in lines.by_ref().take(n[0]) {
        let c: Vec<f32> = l.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        v.push([
            *c.first().ok_or("off: bad vertex")?,
            *c.get(1).ok_or("off: bad vertex")?,
            *c.get(2).ok_or("off: bad vertex")?,
        ]);
    }
    let mut m = Mesh {
        mats: vec![Material::default()],
        ..Default::default()
    };
    let mut colors: HashMap<[u32; 3], u32> = HashMap::new();
    for l in lines.take(n[1]) {
        let c: Vec<f32> = l.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        let k = c.first().copied().unwrap_or(0.0) as usize;
        if c.len() < k + 1 {
            return Err("off: bad face".into());
        }
        let idx: Vec<usize> = c[1..=k].iter().map(|&x| x as usize).collect();
        let mat = if c.len() >= k + 4 {
            let s = if c[k + 1..k + 4].iter().any(|&x| x > 1.0) {
                255.0
            } else {
                1.0
            };
            let q = [c[k + 1] / s, c[k + 2] / s, c[k + 3] / s];
            *colors.entry(q.map(f32::to_bits)).or_insert_with(|| {
                m.mats.push(Material {
                    color: [q[0], q[1], q[2], 1.0],
                    ..Default::default()
                });
                m.mats.len() as u32 - 1
            })
        } else {
            0
        };
        fan(&mut m, &v, &idx, mat, None, None);
    }
    Ok(m)
}

fn ply(b: &[u8]) -> Result<Mesh> {
    #[derive(Clone)]
    struct Prop {
        name: String,
        ty: String,
        count: Option<String>,
    }
    let tag = b"end_header";
    let end = b.windows(tag.len()).position(|w| w == tag).ok_or("ply: header has no end")?;
    let body = end + b[end..].iter().position(|&c| c == b'\n').ok_or("ply: header has no end")? + 1;
    let head = String::from_utf8_lossy(&b[..end]).to_string();
    let mut fmt = String::new();
    let mut els: Vec<(String, usize, Vec<Prop>)> = vec![];
    for l in head.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        match w.as_slice() {
            ["format", f, ..] => fmt = f.to_string(),
            ["element", n, c] => els.push((n.to_string(), c.parse().map_err(|_| "ply: bad element count")?, vec![])),
            ["property", "list", c, t, n] => els.last_mut().ok_or("ply: bad header")?.2.push(Prop {
                name: n.to_string(),
                ty: t.to_string(),
                count: Some(c.to_string()),
            }),
            ["property", t, n] => els.last_mut().ok_or("ply: bad header")?.2.push(Prop {
                name: n.to_string(),
                ty: t.to_string(),
                count: None,
            }),
            _ => {}
        }
    }
    let be = fmt == "binary_big_endian";
    let ascii = fmt == "ascii";
    let text = if ascii {
        String::from_utf8_lossy(&b[body..]).to_string()
    } else {
        String::new()
    };
    let mut words = text.split_ascii_whitespace();
    let mut o = body;
    let mut next = |ty: &str| -> Result<f64> {
        if ascii {
            return words
                .next()
                .and_then(|w| w.parse().ok())
                .ok_or_else(|| "ply: file is truncated".into());
        }
        let n = match ty {
            "char" | "uchar" | "int8" | "uint8" => 1,
            "short" | "ushort" | "int16" | "uint16" => 2,
            "double" | "float64" => 8,
            _ => 4,
        };
        let mut r = [0u8; 8];
        r[..n].copy_from_slice(b.get(o..o + n).ok_or("ply: file is truncated")?);
        o += n;
        if be {
            r[..n].reverse();
        }
        let q = [r[0], r[1], r[2], r[3]];
        Ok(match ty {
            "char" | "int8" => r[0] as i8 as f64,
            "uchar" | "uint8" => r[0] as f64,
            "short" | "int16" => i16::from_le_bytes([r[0], r[1]]) as f64,
            "ushort" | "uint16" => u16::from_le_bytes([r[0], r[1]]) as f64,
            "int" | "int32" => i32::from_le_bytes(q) as f64,
            "uint" | "uint32" => u32::from_le_bytes(q) as f64,
            "float" | "float32" => f32::from_le_bytes(q) as f64,
            "double" | "float64" => f64::from_le_bytes(r),
            _ => return Err(format!("ply: unknown type {ty}")),
        })
    };
    let mut m = Mesh {
        mats: vec![Material::default()],
        ..Default::default()
    };
    let (mut v, mut c): (Vec<V3>, Vec<V3>) = Default::default();
    let mut colored = false;
    for (name, count, props) in &els {
        for _ in 0..*count {
            let (mut p, mut q) = ([0.0f32; 3], [1.0f32; 3]);
            for pr in props {
                if let Some(ct) = &pr.count {
                    let n = next(ct)? as usize;
                    let mut idx = Vec::with_capacity(n.min(64));
                    for _ in 0..n {
                        idx.push(next(&pr.ty)? as usize);
                    }
                    if name == "face" && pr.name.starts_with("vert") {
                        fan(&mut m, &v, &idx, 0, colored.then_some(&c[..]), None);
                    }
                    continue;
                }
                let x = next(&pr.ty)? as f32;
                let s = if pr.ty.contains("char") || pr.ty.ends_with("int8") {
                    255.0
                } else {
                    1.0
                };
                match pr.name.as_str() {
                    "x" => p[0] = x,
                    "y" => p[1] = x,
                    "z" => p[2] = x,
                    "red" | "r" | "diffuse_red" => (q[0], colored) = (x / s, colored || name == "vertex"),
                    "green" | "g" | "diffuse_green" => q[1] = x / s,
                    "blue" | "b" | "diffuse_blue" => q[2] = x / s,
                    _ => {}
                }
            }
            if name == "vertex" {
                v.push(p);
                c.push(q);
            }
        }
    }
    if colored {
        m.mats[0].color = [1.0; 4];
    }
    if m.tris.is_empty() && !v.is_empty() {
        return Err("ply: this file is a point cloud; a mesh with faces is needed".into());
    }
    Ok(m)
}

// ---------------------------------------------------------------- 3MF

fn threemf(b: &[u8]) -> Result<Mesh> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(b)).map_err(|e| format!("3mf: {e}"))?;
    let name = z
        .file_names()
        .filter(|n| n.to_lowercase().ends_with(".model"))
        .min_by_key(|n| (!n.to_lowercase().contains("3dmodel.model"), n.len()))
        .ok_or("3mf: no model inside")?
        .to_string();
    let mut text = String::new();
    let f = z.by_name(&name).map_err(|e| format!("3mf: {e}"))?;
    f.take(1 << 30).read_to_string(&mut text).map_err(|e| format!("3mf: {e}"))?;
    let doc = roxmltree::Document::parse(&text).map_err(|e| format!("3mf: {e}"))?;
    let mut m = Mesh {
        mats: vec![Material::default()],
        ..Default::default()
    };
    // property groups: (group id, index) -> material
    let mut props: HashMap<(String, usize), u32> = HashMap::new();
    for g in doc
        .descendants()
        .filter(|n| matches!(n.tag_name().name(), "basematerials" | "colorgroup"))
    {
        for (i, c) in g.children().filter(|c| c.is_element()).enumerate() {
            let hex = c.attribute("displaycolor").or(c.attribute("color")).unwrap_or("#cccccc");
            let q = hex.get(..7).and_then(parse_hex).unwrap_or([0.8; 3]);
            props.insert((g.attribute("id").unwrap_or("").into(), i), m.mats.len() as u32);
            m.mats.push(Material {
                color: [q[0], q[1], q[2], 1.0],
                ..Default::default()
            });
        }
    }
    let objs: HashMap<&str, roxmltree::Node> = doc
        .descendants()
        .filter(|n| n.has_tag_name_local("object"))
        .filter_map(|n| Some((n.attribute("id")?, n)))
        .collect();
    fn xform(n: &roxmltree::Node) -> M4 {
        let t: Vec<f32> = n
            .attribute("transform")
            .unwrap_or("")
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .collect();
        if t.len() != 12 {
            return ID;
        }
        std::array::from_fn(|r| if r == 3 { ID[3] } else { [t[r], t[3 + r], t[6 + r], t[9 + r]] })
    }
    let mut todo: Vec<(&str, M4, u8)> = doc
        .descendants()
        .filter(|n| n.has_tag_name_local("item"))
        .filter_map(|n| Some((n.attribute("objectid")?, xform(&n), 0)))
        .collect();
    while let Some((id, w, depth)) = todo.pop() {
        let Some(ob) = objs.get(id) else { continue };
        if depth > 16 {
            return Err("3mf: components are nested too deeply".into());
        }
        for c in ob.descendants().filter(|n| n.has_tag_name_local("component")) {
            if let Some(i) = c.attribute("objectid") {
                todo.push((i, mul(&w, &xform(&c)), depth + 1));
            }
        }
        let at = |n: &roxmltree::Node, k: &str| n.attribute(k).and_then(|x| x.parse::<f32>().ok()).unwrap_or(0.0);
        let v: Vec<V3> = ob
            .descendants()
            .filter(|n| n.has_tag_name_local("vertex"))
            .map(|n| apply(&w, [at(&n, "x"), at(&n, "y"), at(&n, "z")]))
            .collect();
        for t in ob.descendants().filter(|n| n.has_tag_name_local("triangle")) {
            let pid = t.attribute("pid").or(ob.attribute("pid")).unwrap_or("");
            let pi = t
                .attribute("p1")
                .or(ob.attribute("pindex"))
                .and_then(|x| x.parse().ok())
                .unwrap_or(0);
            let mat = props.get(&(pid.to_string(), pi)).copied().unwrap_or(0);
            fan(&mut m, &v, &["v1", "v2", "v3"].map(|k| at(&t, k) as usize), mat, None, None);
        }
    }
    Ok(m)
}

trait LocalName {
    fn has_tag_name_local(&self, n: &str) -> bool;
}
impl LocalName for roxmltree::Node<'_, '_> {
    fn has_tag_name_local(&self, n: &str) -> bool {
        self.is_element() && self.tag_name().name() == n
    }
}

// ---------------------------------------------------------------- MagicaVoxel

fn vox(b: &[u8]) -> Result<Mesh> {
    if !b.starts_with(b"VOX ") {
        return Err("vox: not a MagicaVoxel file".into());
    }
    fn dict(b: &[u8], o: &mut usize) -> Result<HashMap<String, String>> {
        let n = u32le(b, *o)?;
        *o += 4;
        let mut d = HashMap::new();
        for _ in 0..n {
            let mut s = || -> Result<String> {
                let k = u32le(b, *o)? as usize;
                let r = String::from_utf8_lossy(b.get(*o + 4..*o + 4 + k).ok_or("vox: truncated")?).into();
                *o += 4 + k;
                Ok(r)
            };
            let (k, v) = (s()?, s()?);
            d.insert(k, v);
        }
        Ok(d)
    }
    enum Node {
        Move(u32, M4),
        Group(Vec<u32>),
        Shape(Vec<u32>),
    }
    let mut size = [0u32; 3];
    let mut models: Vec<([u32; 3], &[u8])> = vec![];
    let mut nodes: HashMap<u32, Node> = HashMap::new();
    let mut pal: Vec<[f32; 3]> = (0..256).map(|i| [i as f32 / 255.0; 3]).collect();
    let mut o = 20;
    while o + 12 <= b.len() {
        let n = u32le(b, o + 4)? as usize;
        let c = b.get(o + 12..(o + 12).saturating_add(n)).ok_or("vox: truncated")?;
        let mut q = 4;
        match &b[o..o + 4] {
            b"SIZE" => size = [u32le(c, 0)?, u32le(c, 4)?, u32le(c, 8)?],
            b"XYZI" => models.push((size, c.get(4..).unwrap_or(&[]))),
            b"RGBA" => {
                pal = c
                    .chunks_exact(4)
                    .map(|p| [p[0], p[1], p[2]].map(|v| v as f32 / 255.0))
                    .collect()
            }
            b"nTRN" => {
                dict(c, &mut q)?;
                let child = u32le(c, q)?;
                q += 16;
                let f = dict(c, &mut q)?;
                let mut w = ID;
                if let Some(r) = f.get("_r").and_then(|r| r.parse::<u32>().ok()) {
                    let (a, bb) = ((r & 3) as usize, (r >> 2 & 3) as usize);
                    if a < 3 && bb < 3 && a != bb {
                        w = [[0.0; 4]; 4];
                        w[3][3] = 1.0;
                        for (row, col) in [a, bb, 3 - a - bb].into_iter().enumerate() {
                            w[row][col] = if r >> (4 + row) & 1 == 1 { -1.0 } else { 1.0 };
                        }
                    }
                }
                for (i, t) in f.get("_t").map_or("", |s| s).split_whitespace().take(3).enumerate() {
                    w[i][3] = t.parse().unwrap_or(0.0);
                }
                nodes.insert(u32le(c, 0)?, Node::Move(child, w));
            }
            b"nGRP" | b"nSHP" => {
                dict(c, &mut q)?;
                let n = u32le(c, q)?;
                q += 4;
                let mut k = vec![];
                for _ in 0..n {
                    k.push(u32le(c, q)?);
                    q += 4;
                    if &b[o..o + 4] == b"nSHP" {
                        dict(c, &mut q)?;
                    }
                }
                nodes.insert(
                    u32le(c, 0)?,
                    if &b[o..o + 4] == b"nGRP" {
                        Node::Group(k)
                    } else {
                        Node::Shape(k)
                    },
                );
            }
            _ => {}
        }
        o += 12 + n;
    }
    let mut m = Mesh {
        mats: pal
            .iter()
            .map(|c| Material {
                color: [c[0], c[1], c[2], 1.0],
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let mut placed: Vec<(usize, M4)> = vec![];
    let mut todo = if nodes.contains_key(&0) { vec![(0u32, ID, 0)] } else { vec![] };
    while let Some((i, w, d)) = todo.pop() {
        if d > 64 {
            return Err("vox: scene is nested too deeply".into());
        }
        match nodes.get(&i) {
            Some(Node::Move(c, t)) => todo.push((*c, mul(&w, t), d + 1)),
            Some(Node::Group(k)) => todo.extend(k.iter().map(|&c| (c, w, d + 1))),
            Some(Node::Shape(k)) => placed.extend(k.first().map(|&c| (c as usize, w))),
            None => {}
        }
    }
    if placed.is_empty() {
        placed.extend((0..models.len()).map(|i| (i, ID)));
    }
    for (i, w) in placed {
        let Some((s, vx)) = models.get(i) else { continue };
        let half = s.map(|v| (v / 2) as f32);
        let occ: std::collections::HashSet<[i32; 3]> =
            vx.chunks_exact(4).map(|v| [v[0] as i32, v[1] as i32, v[2] as i32]).collect();
        for v in vx.chunks_exact(4) {
            let p = [v[0] as i32, v[1] as i32, v[2] as i32];
            let mat = (v[3].max(1) as u32 - 1).min(m.mats.len() as u32 - 1);
            for a in 0..3 {
                for s in [0, 1] {
                    let mut n = p;
                    n[a] += 2 * s - 1;
                    if occ.contains(&n) {
                        continue;
                    }
                    let corner = |u: i32, v: i32| {
                        let mut c = [0.0; 3];
                        c[a] = (p[a] + s) as f32;
                        c[(a + 1) % 3] = (p[(a + 1) % 3] + u) as f32;
                        c[(a + 2) % 3] = (p[(a + 2) % 3] + v) as f32;
                        apply(&w, sub(c, half))
                    };
                    let q = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)];
                    m.push([q[0], q[1], q[2]], mat);
                    m.push([q[0], q[2], q[3]], mat);
                }
            }
        }
    }
    Ok(m)
}
