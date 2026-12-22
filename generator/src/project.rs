//! A folder of models: one `model.json` each, turned into one font.
use crate::font::{self, Glyph, Meta};
use crate::mesh::{orient, Up};
use crate::stack::{self, Layer, Options, Stack};
use crate::{load, parts, Result};
use rayon::prelude::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub struct Model {
    pub file: PathBuf,
    pub doc: Value,
}

/// Licences that allow a converted glyph to be shipped in a public font.
const LICENSES: [&str; 8] = [
    "CC0-1.0",
    "CC-BY-3.0",
    "CC-BY-4.0",
    "CC-BY-SA-4.0",
    "MIT",
    "Apache-2.0",
    "OFL-1.1",
    "Unlicense",
];

impl Model {
    fn list(&self, k: &str) -> Vec<String> {
        self.doc[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .map(str::to_string)
            .collect()
    }
    pub fn name(&self) -> String {
        self.doc["name"].as_str().unwrap_or("").to_string()
    }
    /// `chars` holds characters and phrases; anything longer than one character is a word.
    pub fn triggers(&self) -> (Vec<char>, Vec<String>) {
        let (mut c, mut w) = (vec![], self.list("words"));
        for s in self.list("chars") {
            let core: Vec<char> = s.chars().filter(|&c| c != '\u{fe0f}').collect();
            match core[..] {
                [] => {}
                [one] => c.push(one),
                _ => w.push(core.iter().collect()),
            }
        }
        (c, w)
    }

    pub fn problems(&self) -> Vec<String> {
        let mut e = vec![];
        if self.name().is_empty() {
            e.push("\"name\" is missing".into());
        }
        let (c, w) = self.triggers();
        if c.is_empty() && w.is_empty() {
            e.push("add at least one entry to \"chars\" or \"words\"".into());
        }
        if self.doc["author"].as_str().unwrap_or("").is_empty() {
            e.push("\"author\" is missing".into());
        }
        match self.doc["license"].as_str() {
            None | Some("") => e.push("\"license\" is missing".into()),
            Some(l) if !LICENSES.contains(&l) => {
                e.push(format!("license \"{l}\" is not accepted; use one of {}", LICENSES.join(", ")))
            }
            _ => {}
        }
        if self.doc["source"].is_null() && self.doc["parts"].is_null() {
            e.push("needs \"source\" (a model file) or \"parts\"".into());
        }
        e
    }

    pub fn stack(&self, o: &Options) -> Result<Stack> {
        let mut o = o.clone();
        if let Some(n) = self.doc["layers"].as_u64() {
            o.layers = n as usize;
        }
        if let Some(n) = self.doc["exposure"].as_f64() {
            o.exposure = n as f32;
        }
        let up = match self.doc["up"].as_str() {
            Some("y") => Some(Up::Y),
            Some("z") => Some(Up::Z),
            _ => None,
        };
        let yaw = self.doc["yaw"].as_f64().unwrap_or(0.0) as f32;
        let s = match self.doc["source"].as_str() {
            Some(src) => {
                let p = Path::new(src);
                if p.is_absolute() || p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
                    return Err("\"source\" must be a file next to model.json".into());
                }
                let p = self.file.parent().unwrap().join(p);
                if src.ends_with(".json") {
                    read_stack(&p)?
                } else {
                    convert(&p, up, yaw, &o)?
                }
            }
            None => {
                let mut m = parts::build(&self.doc)?;
                orient(&mut m, Up::Z, yaw);
                stack::build(&m, &o)?
            }
        };
        Ok(s)
    }
}

pub fn convert(p: &Path, up: Option<Up>, yaw: f32, o: &Options) -> Result<Stack> {
    let (mut m, native) = load::load(p)?;
    orient(&mut m, up.unwrap_or(native), yaw);
    stack::build(&m, o)
}

/// Finds `*.json` and `*/model.json`.
pub fn scan(dir: &Path) -> Result<Vec<Model>> {
    let mut files = vec![];
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.is_dir() && p.join("model.json").is_file() {
            files.push(p.join("model.json"));
        } else if p.extension().is_some_and(|e| e == "json") {
            files.push(p);
        }
    }
    files.sort();
    if files.is_empty() {
        return Err(format!("no models in {}", dir.display()));
    }
    files
        .into_iter()
        .map(|file| {
            let b = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let doc = serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", file.display()))?;
            Ok(Model { file, doc })
        })
        .collect()
}

/// Problems that would stop the folder from being published.
pub fn check(models: &[Model]) -> Vec<String> {
    let mut e = vec![];
    let mut seen = std::collections::HashMap::new();
    for m in models {
        let at = m.file.display();
        e.extend(m.problems().into_iter().map(|p| format!("{at}: {p}")));
        let (c, w) = m.triggers();
        for t in c.iter().map(|c| c.to_string()).chain(w.iter().map(|w| w.to_lowercase())) {
            if let Some(o) = seen.insert(t.clone(), at.to_string()) {
                e.push(format!("{at}: \"{t}\" is already used by {o}"));
            }
        }
    }
    e
}

pub fn build(models: &[Model], o: &Options, letters: Option<&[u8]>, family: &str) -> Result<crate::sfnt::Font> {
    let stacks: Vec<Stack> = models
        .par_iter()
        .map(|m| m.stack(o).map_err(|e| format!("{}: {e}", m.file.display())))
        .collect::<Result<_>>()?;
    let glyphs: Vec<Glyph> = models
        .iter()
        .zip(&stacks)
        .map(|(m, s)| {
            let (chars, words) = m.triggers();
            Glyph {
                stack: s,
                scale: font::fit(s, m.doc["size"].as_f64().unwrap_or(1.0) as f32),
                chars,
                words,
            }
        })
        .collect();
    let credit = |m: &Model| {
        let f = |k: &str| m.doc[k].as_str().unwrap_or("").to_string();
        format!("{}: {} ({}) {}", m.name(), f("author"), f("license"), f("credit_url"))
            .trim()
            .to_string()
    };
    let copyright = format!(
        "Models converted to glyphs. {}",
        models.iter().map(credit).collect::<Vec<_>>().join("; ")
    );
    font::build(
        &glyphs,
        letters,
        &Meta {
            family: family.into(),
            copyright,
        },
    )
}

// ---------------------------------------------------------------- baked slices

pub fn write_stack(s: &Stack) -> String {
    let shapes: Vec<Vec<Vec<i32>>> = s
        .shapes
        .iter()
        .map(|s| {
            s.iter()
                .map(|c| c.iter().flat_map(|p| [p.0, p.1, p.2 as i32]).collect())
                .collect()
        })
        .collect();
    let layers: Vec<Value> = s
        .layers
        .iter()
        .map(|l| {
            let mut v = vec![json!((l.z * 10.0).round() / 10.0)];
            v.extend(l.paints.iter().flat_map(|p| [json!(p.0), json!(p.1)]));
            Value::Array(v)
        })
        .collect();
    let pal: Vec<String> = s
        .palette
        .iter()
        .map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]))
        .collect();
    json!({"format": "glyphstack-slices", "version": 1, "palette": pal, "shapes": shapes, "layers": layers}).to_string()
}

pub fn read_stack(p: &Path) -> Result<Stack> {
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let j: Value = serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", p.display()))?;
    if j["format"] != "glyphstack-slices" || j["version"] != 1 {
        return Err(format!("{}: not a slices file this version can read", p.display()));
    }
    let bad = || format!("{}: damaged slices file", p.display());
    let arr = |v: &Value| v.as_array().cloned().ok_or_else(bad);
    let mut s = Stack::default();
    for c in arr(&j["palette"])? {
        let c = c.as_str().and_then(crate::mesh::parse_hex).ok_or_else(bad)?;
        s.palette.push(c.map(|v| (v * 255.0).round() as u8));
    }
    for sh in arr(&j["shapes"])? {
        let mut shape = vec![];
        for c in arr(&sh)? {
            let v: Vec<i32> = arr(&c)?
                .iter()
                .map(|v| v.as_i64().filter(|v| v.abs() <= 4000).map(|v| v as i32))
                .collect::<Option<_>>()
                .ok_or_else(bad)?;
            if v.len() < 9 || v.len() % 3 != 0 {
                return Err(bad());
            }
            shape.push(v.chunks_exact(3).map(|p| (p[0], p[1], p[2] != 0)).collect());
        }
        s.shapes.push(shape);
    }
    for l in arr(&j["layers"])? {
        let l = arr(&l)?;
        let z = l
            .first()
            .and_then(|z| z.as_f64())
            .filter(|z| (0.0..=4000.0).contains(z))
            .ok_or_else(bad)? as f32;
        let mut paints = vec![];
        for p in l[1..].chunks(2) {
            let (Some(c), Some(i)) = (p[0].as_u64(), p.get(1).and_then(|v| v.as_u64())) else {
                return Err(bad());
            };
            if c as usize >= s.palette.len() || i as usize >= s.shapes.len() {
                return Err(bad());
            }
            paints.push((c as u8, i as u32));
        }
        if paints.is_empty() || paints.len() > 255 {
            return Err(bad());
        }
        s.layers.push(Layer { z, paints });
    }
    if s.layers.is_empty() {
        return Err(bad());
    }
    Ok(s)
}
