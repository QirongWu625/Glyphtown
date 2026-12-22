//! Writes a variable COLRv1 TrueType font. Tables are written directly so that paints can be shared.
use crate::sfnt::{coverage, finish, notdef, offsets, Font, Info, Outlines, W};
use crate::stack::{Shape, Stack};
use std::collections::{BTreeMap, HashMap};

pub struct Glyph<'a> {
    pub stack: &'a Stack,
    /// Final scale; 1.0 makes the longest side one em.
    pub scale: f32,
    /// Single characters shown as this model.
    pub chars: Vec<char>,
    /// Longer triggers: English words or Chinese phrases.
    pub words: Vec<String>,
}

pub struct Meta {
    pub family: String,
    pub copyright: String,
}

const TILTS: [f32; 7] = [15.0, 20.0, 25.0, 35.0, 45.0, 55.0, 75.0];
const HOME: f32 = 35.0;
/// Outlines sit on this grid, in 1/1000 em. A coarser grid compresses better; 2 is under a pixel up to 300 px text.
const GRID: f32 = 2.0;
const ONE: f32 = 16384.0;

/// Scale at which a model can turn freely inside its advance and still fit on a line.
pub fn fit(s: &Stack, size: f32) -> f32 {
    let (r, h) = extent(s);
    size * (1050.0 / (2.0 * r)).min(1250.0 / (h * 0.82 + 2.0 * r * 0.57))
}

/// Largest distance from the turning axis, and height.
fn extent(s: &Stack) -> (f32, f32) {
    let r = s
        .shapes
        .iter()
        .flatten()
        .flatten()
        .map(|p| (p.0 as f32).hypot(p.1 as f32))
        .fold(1.0, f32::max);
    (r, s.layers.iter().map(|l| l.z).fold(0.0, f32::max))
}

/// Item variation store with one data block per kind of value.
#[derive(Default)]
struct Vars {
    lifts: Vec<Vec<i32>>,
    ids: HashMap<Vec<i32>, usize>,
}

impl Vars {
    /// Variation index of a vertical offset `h` that follows the camera tilt.
    fn lift(&mut self, h: f32) -> usize {
        let cot = |t: f32| 1.0 / t.to_radians().tan();
        let base = (h * cot(HOME)).round();
        let row: Vec<i32> = TILTS
            .iter()
            .filter(|&&t| t != HOME)
            .map(|&t| ((h * cot(t)).round() - base) as i32)
            .collect();
        let n = self.lifts.len();
        let id = *self.ids.entry(row.clone()).or_insert(n);
        if id == n {
            self.lifts.push(row);
        }
        (1 << 16) + 2 * id
    }

    fn write(&self) -> Vec<u8> {
        let norm = |t: f32| {
            if t < HOME {
                (t - HOME) / (HOME - TILTS[0])
            } else {
                (t - HOME) / (TILTS[6] - HOME)
            }
        };
        let mut regions = vec![[(-1.0, -1.0, 0.0), (0.0, 0.0, 0.0)], [(0.0, 1.0, 1.0), (0.0, 0.0, 0.0)]];
        for i in (0..TILTS.len()).filter(|&i| TILTS[i] != HOME) {
            let a = norm(TILTS[i.saturating_sub(1)]);
            let b = norm(TILTS[(i + 1).min(6)]);
            regions.push([(0.0, 0.0, 0.0), (a, norm(TILTS[i]), b)]);
        }
        let mut r = W::default();
        r.u16(2).u16(regions.len());
        for ax in regions.iter().flatten() {
            for v in [ax.0, ax.1, ax.2] {
                r.i16((v * ONE).round() as i32);
            }
        }
        let tilt: Vec<usize> = (2..regions.len()).collect();
        let sin = |t: f32| (t.to_radians().sin() * ONE).round() as i32;
        let zero = vec![0; tilt.len()];
        let scale = TILTS.iter().filter(|&&t| t != HOME).map(|&t| sin(t) - sin(HOME)).collect();
        let datas: Vec<(Vec<usize>, Vec<Vec<i32>>)> = vec![
            (vec![0, 1], vec![vec![-ONE as i32, ONE as i32]]),
            (
                tilt.clone(),
                self.lifts.iter().flat_map(|l| [zero.clone(), l.clone()]).collect(),
            ),
            (tilt, vec![zero.clone(), scale]),
        ];
        let mut w = W::default();
        let head = 8 + 4 * datas.len();
        w.u16(1).u32(head).u16(datas.len());
        let mut body = W::default();
        for (reg, rows) in &datas {
            w.u32(head + r.len() + body.len());
            body.u16(rows.len()).u16(reg.len()).u16(reg.len());
            reg.iter().for_each(|&i| {
                body.u16(i);
            });
            rows.iter().flatten().for_each(|&v| {
                body.i16(v);
            });
        }
        w.0.extend(r.0);
        w.0.extend(body.0);
        w.0
    }
}

struct Plan {
    gid: usize,
    /// (height, index into `looks`)
    layers: Vec<(f32, usize)>,
    cx: i32,
    base: i32,
    clip: [i32; 4],
}

pub fn build(glyphs: &[Glyph], letters: Option<&[u8]>, meta: &Meta) -> crate::Result<Font> {
    let mut out = Outlines::default();
    out.add(&notdef(), 500);
    out.add(&[], 300);
    let zero = out.add(&[], 0);
    let mut cmap: BTreeMap<u32, usize> = BTreeMap::from([(32, 1), (0xa0, 1), (0x3000, 1), (0xfe0f, zero)]);

    // Colour glyphs first: their ids must be in ascending order in COLR.
    let mut plans = vec![];
    for g in glyphs {
        let (r, h) = extent(g.stack);
        let (r, h) = (r * g.scale, h * g.scale);
        let adv = (2.0 * r).max(400.0).round() as usize;
        let cx = adv as i32 / 2;
        let base = (r * HOME.to_radians().sin() - 80.0).round() as i32;
        let gid = out.add(&[], adv);
        let up = r.hypot(h) + 12.0;
        plans.push(Plan {
            gid,
            layers: vec![],
            cx,
            base,
            clip: [cx - r as i32 - 12, base - r as i32 - 12, cx + r as i32 + 12, base + up as i32],
        });
        for c in &g.chars {
            if cmap.insert(*c as u32, gid).is_some() {
                return Err(format!("'{c}' is used by two models"));
            }
        }
    }
    let words = words(glyphs, &plans, letters, &mut out, &mut cmap)?;

    // Palette shared by all models.
    let mut pal: Vec<[u8; 3]> = vec![];
    let mut looks: Vec<Vec<(usize, usize)>> = vec![]; // (shape glyph, colour)
    let mut look_ids: HashMap<Vec<(usize, usize)>, usize> = HashMap::new();
    for (g, p) in glyphs.iter().zip(&mut plans) {
        let ink: Vec<usize> = g
            .stack
            .palette
            .iter()
            .map(|c| {
                pal.iter().position(|q| q == c).unwrap_or_else(|| {
                    pal.push(*c);
                    pal.len() - 1
                })
            })
            .collect();
        let ids: Vec<usize> = g
            .stack
            .shapes
            .iter()
            .map(|s| {
                let k = |v: i32| ((v as f32 * g.scale / GRID).round() * GRID) as i32;
                out.shape(s.iter().map(|c| c.iter().map(|q| (k(q.0), k(q.1), q.2)).collect()).collect())
            })
            .collect();
        for l in &g.stack.layers {
            let look: Vec<(usize, usize)> = l.paints.iter().map(|&(c, s)| (ids[s as usize], ink[c as usize])).collect();
            let n = looks.len();
            let id = *look_ids.entry(look.clone()).or_insert(n);
            if id == n {
                looks.push(look);
            }
            p.layers.push((l.z * g.scale, id));
        }
    }
    let mut t: Vec<(&'static str, Vec<u8>)> = vec![("COLR", colr(&plans, &looks, pal.len())?)];
    let mut w = W::default();
    w.u16(0).u16(pal.len()).u16(1).u16(pal.len()).u32(14).u16(0);
    pal.iter().for_each(|c| w.0.extend([c[2], c[1], c[0], 255]));
    t.push(("CPAL", w.0));
    if !words.is_empty() {
        t.push(("GSUB", gsub(&words, &cmap)));
    }
    let ps: String = meta.family.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let ps = if ps.is_empty() { "Glyphstack".into() } else { ps };
    let info = Info {
        names: vec![
            (0, meta.copyright.clone()),
            (1, meta.family.clone()),
            (2, "Regular".into()),
            (3, format!("{ps} 1.0")),
            (4, meta.family.clone()),
            (5, "Version 1.000".into()),
            (6, ps),
        ],
        axes: vec![("YAWW", -180.0, 0.0, 180.0, "Yaw"), ("TILT", TILTS[0], HOME, TILTS[6], "Tilt")],
        ascent: 1000,
        descent: 200,
        win: [1250, 300],
        caps: [500, 700],
    };
    finish(out, &cmap, info, t)
}

fn colr(plans: &[Plan], looks: &[Vec<(usize, usize)>], inks_used: usize) -> crate::Result<Vec<u8>> {
    let mut vars = Vars::default();
    // Fixed-size sections, parents before children, because offsets can only point forward.
    let mut inks: Vec<(usize, usize)> = looks.iter().flatten().copied().collect();
    inks.sort();
    inks.dedup();
    let ink_at: HashMap<_, _> = inks.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    // Layer list: one run per look, then per model its layers in runs of up to 255.
    let looks_start: Vec<usize> = looks
        .iter()
        .scan(0, |a, l| {
            Some(std::mem::replace(a, *a + if l.len() > 1 { l.len() } else { 0 }))
        })
        .collect();
    let look_layers: usize = looks.iter().map(|l| if l.len() > 1 { l.len() } else { 0 }).sum();

    const ROOT: usize = 8 + 12 + 6; // translate, scale, layers
    const STEP: usize = 12; // translate
    const LOOK: usize = 10 + 6; // rotate + layers
    let chunks: Vec<usize> = plans.iter().map(|p| p.layers.len().div_ceil(255)).collect();
    let total_layers: usize = plans.iter().map(|p| p.layers.len()).sum();
    let total_chunks: usize = chunks.iter().sum();
    let chunk_at = plans.len() * ROOT;
    let step_at = chunk_at + total_chunks * 6;
    let look_at = step_at + total_layers * STEP;
    let ink_base = look_at + looks.len() * LOOK;
    let solid_at = ink_base + inks.len() * 6;

    let mut p = W::default();
    let mut list: Vec<usize> = vec![];
    for (l, _) in looks.iter().zip(&looks_start).filter(|(l, _)| l.len() > 1) {
        list.extend(l.iter().map(|k| ink_base + 6 * ink_at[k]));
    }
    let first_chunk_layer = look_layers + total_layers;
    let (mut done_chunks, mut done_layers) = (0, 0);
    let home = HOME.to_radians();
    for (g, &c) in plans.iter().zip(&chunks) {
        if c > 255 {
            return Err("a model has more than 65025 layers".into());
        }
        p.u8(14).u24(8).i16(g.cx).i16(g.base);
        p.u8(17)
            .u24(12)
            .i16(ONE as i32)
            .i16((home.sin() * ONE).round() as i32)
            .u32(2 << 16);
        if c == 1 {
            p.u8(1).u8(g.layers.len()).u32(look_layers + done_layers);
        } else {
            p.u8(1).u8(c).u32(first_chunk_layer + done_chunks);
        }
        done_chunks += c;
        done_layers += g.layers.len();
    }
    let mut from = look_layers;
    let mut chunk_list = vec![];
    for (g, &c) in plans.iter().zip(&chunks) {
        for i in 0..c {
            let n = (g.layers.len() - 255 * i).min(255);
            chunk_list.push(p.len());
            p.u8(1).u8(n).u32(from + 255 * i);
        }
        from += g.layers.len();
    }
    let cot = 1.0 / home.tan();
    for g in plans {
        for &(h, look) in &g.layers {
            let at = p.len();
            list.push(at);
            p.u8(15)
                .u24(look_at + look * LOOK - at)
                .i16(0)
                .i16((h * cot).round() as i32)
                .u32(vars.lift(h));
        }
    }
    list.extend(chunk_list);
    for (l, s) in looks.iter().zip(&looks_start) {
        let at = p.len();
        if l.len() > 1 {
            p.u8(25).u24(10).i16(0).u32(0).u8(1).u8(l.len()).u32(*s);
        } else {
            let k = l.first().map_or(0, |k| ink_at[k]);
            p.u8(25).u24(ink_base + 6 * k - at).i16(0).u32(0);
            p.0.resize(at + LOOK, 0);
        }
    }
    for (shape, ink) in &inks {
        let at = p.len();
        p.u8(10).u24(solid_at + 5 * ink - at).u16(*shape);
    }
    for i in 0..inks_used {
        p.u8(2).u16(i).i16(ONE as i32);
    }
    if p.len() >= 1 << 24 {
        return Err("too many paints for one font; split the models".into());
    }

    let mut w = W::default();
    let glyph_list = 34;
    let layer_list = glyph_list + 4 + 6 * plans.len();
    let paints = layer_list + 4 + 4 * list.len();
    let clips = paints + p.len();
    let store = clips + 5 + 7 * plans.len() + 9 * plans.len();
    w.u16(1)
        .u16(0)
        .u32(0)
        .u32(0)
        .u16(0)
        .u32(glyph_list)
        .u32(layer_list)
        .u32(clips)
        .u32(0)
        .u32(store);
    w.u32(plans.len());
    for (i, g) in plans.iter().enumerate() {
        w.u16(g.gid).u32(paints + i * ROOT - glyph_list);
    }
    w.u32(list.len());
    list.iter().for_each(|&o| {
        w.u32(paints + o - layer_list);
    });
    w.0.extend(p.0);
    w.u8(1).u32(plans.len());
    for (i, g) in plans.iter().enumerate() {
        w.u16(g.gid).u16(g.gid).u24(5 + 7 * plans.len() + 9 * i);
    }
    for g in plans {
        w.u8(1);
        g.clip.iter().for_each(|&v| {
            w.i16(v);
        });
    }
    w.0.extend(vars.write());
    Ok(w.0)
}

// ---------------------------------------------------------------- words

struct Word {
    /// Accepted spellings as glyph sequences.
    spellings: Vec<Vec<usize>>,
    target: usize,
    /// Only replace whole words.
    bounded: bool,
}

fn words(
    glyphs: &[Glyph],
    plans: &[Plan],
    letters: Option<&[u8]>,
    out: &mut Outlines,
    cmap: &mut BTreeMap<u32, usize>,
) -> crate::Result<Vec<Word>> {
    if letters.is_none() {
        return Ok(vec![]);
    }
    let face = ttf_parser::Face::parse(letters.unwrap(), 0).map_err(|e| format!("letters font: {e}"))?;
    let k = 1000.0 / face.units_per_em() as f32;
    let mut need: Vec<char> = (33u8..127).map(|c| c as char).collect();
    need.extend(glyphs.iter().flat_map(|g| &g.words).flat_map(|w| w.chars()));
    for c in need {
        if cmap.contains_key(&(c as u32)) {
            continue;
        }
        let Some(g) = face.glyph_index(c) else { continue };
        let mut p = Pen { k, ..Default::default() };
        face.outline_glyph(g, &mut p);
        let adv = (face.glyph_hor_advance(g).unwrap_or(500) as f32 * k).round() as usize;
        cmap.insert(c as u32, out.add(&p.out, adv));
    }
    let mut seen: HashMap<String, ()> = HashMap::new();
    let mut r: Vec<Word> = vec![];
    for (g, p) in glyphs.iter().zip(plans) {
        for w in &g.words {
            let low = w.to_lowercase();
            if seen.insert(low.clone(), ()).is_some() {
                return Err(format!("the word \"{w}\" is used by two models"));
            }
            let title: String = low.chars().take(1).flat_map(char::to_uppercase).chain(low.chars().skip(1)).collect();
            let mut s: Vec<Vec<usize>> = vec![];
            for v in [low.clone(), title, low.to_uppercase()] {
                let ids: Option<Vec<usize>> = v.chars().map(|c| cmap.get(&(c as u32)).copied()).collect();
                s.extend(ids.filter(|i| i.len() == low.chars().count() && !s.contains(i)));
            }
            if s.is_empty() {
                eprintln!("warning: \"{w}\" is skipped, the letters font cannot spell it");
                continue;
            }
            r.push(Word {
                spellings: s,
                target: p.gid,
                bounded: low.is_ascii(),
            });
        }
    }
    r.sort_by_key(|w| std::cmp::Reverse(w.spellings[0].len()));
    Ok(r)
}

#[derive(Default)]
struct Pen {
    k: f32,
    out: Shape,
    at: (f32, f32),
}
impl Pen {
    fn put(&mut self, x: f32, y: f32, on: bool) {
        let p = ((x * self.k).round() as i32, (y * self.k).round() as i32, on);
        self.out.last_mut().unwrap().push(p);
        self.at = (x, y);
    }
}
impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.out.push(vec![]);
        self.put(x, y, true);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.put(x, y, true);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.put(a, b, false);
        self.put(x, y, true);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        // four quadratics stay within a unit of any letter-sized cubic
        let p = self.at;
        let at = |t: f32| {
            let u = 1.0 - t;
            let f = |p: f32, a: f32, c: f32, x: f32| u * u * u * p + 3.0 * u * u * t * a + 3.0 * u * t * t * c + t * t * t * x;
            (f(p.0, a, c, x), f(p.1, b, d, y))
        };
        for i in 0..4 {
            let (s, m, e) = (at(i as f32 / 4.0), at((i as f32 + 0.5) / 4.0), at((i + 1) as f32 / 4.0));
            self.put(2.0 * m.0 - (s.0 + e.0) / 2.0, 2.0 * m.1 - (s.1 + e.1) / 2.0, false);
            self.put(e.0, e.1, true);
        }
    }
    fn close(&mut self) {
        let c = self.out.last_mut().unwrap();
        if c.len() > 1 && c[0] == c[c.len() - 1] {
            c.pop();
        }
    }
}

fn gsub(words: &[Word], cmap: &BTreeMap<u32, usize>) -> Vec<u8> {
    let ligatures = |bounded: bool| -> Vec<u8> {
        let mut by: BTreeMap<usize, Vec<(&[usize], usize)>> = BTreeMap::new();
        for w in words.iter().filter(|w| w.bounded == bounded) {
            for s in &w.spellings {
                by.entry(s[0]).or_default().push((&s[1..], w.target));
            }
        }
        let mut blocks = vec![coverage(&by.keys().copied().collect::<Vec<_>>())];
        for v in by.values() {
            let ligs = v
                .iter()
                .map(|(rest, target)| {
                    let mut w = W::default();
                    w.u16(*target).u16(rest.len() + 1);
                    rest.iter().for_each(|&i| {
                        w.u16(i);
                    });
                    w.0
                })
                .collect::<Vec<_>>();
            let mut h = W::default();
            h.u16(ligs.len());
            blocks.push(offsets(h, ligs, &[]));
        }
        // coverage offset, set count, set offsets
        let mut w = W::default();
        let mut at = 6 + 2 * by.len();
        w.u16(1).u16(at).u16(by.len());
        at += blocks[0].len();
        for b in &blocks[1..] {
            w.u16(at);
            at += b.len();
        }
        w.0.extend(blocks.concat());
        w.0
    };
    let lookup = |ty: usize, subs: Vec<Vec<u8>>| {
        let mut h = W::default();
        h.u16(ty).u16(0).u16(subs.len());
        offsets(h, subs, &[])
    };
    let alpha: Vec<usize> = cmap
        .iter()
        .filter(|(c, _)| char::from_u32(**c).is_some_and(|c| c.is_ascii_alphabetic()))
        .map(|x| *x.1)
        .collect();
    let chain = |back: bool, w: &Word, ahead: bool, act: bool| {
        let n = w.spellings[0].len();
        let input = (0..n).map(|i| coverage(&w.spellings.iter().map(|s| s[i]).collect::<Vec<_>>()));
        let mut blocks: Vec<Vec<u8>> = vec![];
        blocks.extend(back.then(|| coverage(&alpha)));
        blocks.extend(input);
        blocks.extend(ahead.then(|| coverage(&alpha)));
        // counts sit between the offset arrays, so lay them out by hand
        let size = 2 + 2 + 2 + 2 + 2 + 2 * blocks.len() + 4 * act as usize;
        let mut at = size;
        let mut o = W::default();
        o.u16(3).u16(back as usize);
        for (i, b) in blocks.iter().enumerate() {
            if i == back as usize {
                o.u16(n);
            }
            if i == back as usize + n {
                o.u16(1);
            }
            o.u16(at);
            at += b.len();
        }
        if !ahead {
            o.u16(0);
        }
        o.u16(act as usize);
        if act {
            o.u16(0).u16(1);
        }
        o.0.extend(blocks.concat());
        o.0
    };
    let plain = words.iter().any(|w| !w.bounded);
    let bounded: Vec<&Word> = words.iter().filter(|w| w.bounded).collect();
    // lookup 0: phrases, 1: ligatures reached through the word-boundary rules, 2..: those rules
    let mut lookups = vec![lookup(4, vec![ligatures(false)]), lookup(4, vec![ligatures(true)])];
    let mut active: Vec<usize> = if plain { vec![0] } else { vec![] };
    for part in bounded.chunks(24) {
        active.push(lookups.len());
        let subs = part
            .iter()
            .flat_map(|w| {
                [
                    chain(true, w, false, false),
                    chain(false, w, true, false),
                    chain(false, w, false, true),
                ]
            })
            .collect();
        lookups.push(lookup(6, subs));
    }
    let mut f = W::default();
    f.u16(1).tag("ccmp").u16(8).u16(0).u16(active.len());
    active.iter().for_each(|&i| {
        f.u16(i);
    });
    let mut s = W::default();
    s.u16(1).tag("DFLT").u16(8).u16(4).u16(0).u16(0).u16(0xffff).u16(1).u16(0);
    let mut h = W::default();
    h.u16(lookups.len());
    let l = offsets(h, lookups, &[]);
    let mut w = W::default();
    w.u32(0x10000).u16(10).u16(10 + s.len()).u16(10 + s.len() + f.len());
    w.0.extend([s.0, f.0, l].concat());
    w.0
}
