//! Shared colour paints and the COLR table.
use crate::sfnt::W;
use std::collections::HashMap;

/// A paint in the graph. Equal paints share one number, children are always made before their parents.
pub type P = u32;

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Paint {
    Solid(u16),
    /// Colour stops at 0 and 1, then x0 y0 r0 x1 y1 r1.
    Radial([u16; 2], [i32; 6]),
    /// Outline filled with a paint.
    Fill(u16, P),
    /// Another colour glyph.
    Use(u16),
    Layers(Vec<P>),
    /// xx yx xy yy in 1/65536.
    Affine([i32; 4], Option<u32>, P),
    Shift(i32, i32, Option<u32>, P),
    /// Rotation and scale that are zero by default.
    Rotate(u32, P),
    Scale(u32, P),
}
use Paint::*;

#[derive(Default)]
pub struct Paints {
    all: Vec<Paint>,
    ids: HashMap<Paint, P>,
}

pub struct Root {
    pub glyph: usize,
    pub paint: P,
    pub clip: [i32; 4],
}

impl Paint {
    fn child(&self) -> Option<P> {
        match self {
            Fill(_, p) | Affine(_, _, p) | Shift(_, _, _, p) | Rotate(_, p) | Scale(_, p) => Some(*p),
            _ => None,
        }
    }
    fn size(&self) -> usize {
        match self {
            Solid(_) => 5,
            Radial(..) => 16 + 15,
            Fill(..) | Layers(_) => 6,
            Use(_) => 3,
            Affine(..) => 7,
            Shift(_, _, None, _) => 8,
            Rotate(..) => 10,
            Shift(..) | Scale(..) => 12,
        }
    }
    fn rank(&self) -> usize {
        match self {
            Use(_) => 0,
            Layers(_) => 1,
            Shift(..) => 2,
            Affine(..) => 3,
            Rotate(..) => 4,
            Scale(..) => 5,
            Fill(..) => 6,
            Radial(..) => 7,
            Solid(_) => 8,
        }
    }
}

impl Paints {
    pub fn add(&mut self, p: Paint) -> P {
        let n = self.all.len() as P;
        let id = *self.ids.entry(p.clone()).or_insert(n);
        if id == n {
            self.all.push(p);
        }
        id
    }

    pub fn layers(&mut self, l: Vec<P>) -> P {
        match l.len() {
            1 => l[0],
            0..=255 => self.add(Layers(l)),
            _ => {
                let parts = l.chunks(255).map(|c| self.layers(c.to_vec())).collect();
                self.layers(parts)
            }
        }
    }

    /// `roots` must be sorted by glyph.
    pub fn colr(&self, roots: &[Root], store: &[u8]) -> crate::Result<Vec<u8>> {
        // Only what the roots reach.
        let mut used = vec![false; self.all.len()];
        roots.iter().for_each(|r| used[r.paint as usize] = true);
        for i in (0..self.all.len()).rev().filter(|&i| i < self.all.len()) {
            if used[i] {
                self.all[i].child().into_iter().for_each(|c| used[c as usize] = true);
                if let Layers(l) = &self.all[i] {
                    l.iter().for_each(|&c| used[c as usize] = true);
                }
            }
        }
        // Offsets only point forward: parents first, and equal kinds together because that compresses best.
        let mut depth = vec![0usize; self.all.len()];
        for (i, p) in self.all.iter().enumerate() {
            depth[i] = p.child().map_or(0, |c| depth[c as usize] + 1);
        }
        let mut order: Vec<usize> = (0..self.all.len()).filter(|&i| used[i]).collect();
        order.sort_by_key(|&i| (std::cmp::Reverse(depth[i]), self.all[i].rank(), i));
        let mut at = vec![0usize; self.all.len()];
        let mut end = 0;
        for &i in &order {
            at[i] = end;
            end += self.all[i].size();
        }
        let mut list: Vec<P> = vec![];
        let mut runs: HashMap<&[P], usize> = HashMap::new();
        let mut mats = W::default();
        let mut mat_ids: HashMap<([i32; 4], Option<u32>), usize> = HashMap::new();
        let mut w = W::default();
        for &i in &order {
            let here = at[i];
            let to = |c: P| at[c as usize] - here;
            match &self.all[i] {
                Solid(c) => {
                    w.u8(2).u16(*c as usize).i16(16384);
                }
                Radial(c, p) => {
                    w.u8(6).u24(16);
                    p.iter().for_each(|&v| {
                        w.i16(v);
                    });
                    w.u8(0).u16(2);
                    for (k, &c) in c.iter().enumerate() {
                        w.i16(16384 * k as i32).u16(c as usize).i16(16384);
                    }
                }
                Fill(g, c) => {
                    w.u8(10).u24(to(*c)).u16(*g as usize);
                }
                Use(g) => {
                    w.u8(11).u16(*g as usize);
                }
                Layers(l) => {
                    let start = *runs.entry(l).or_insert_with(|| {
                        list.extend(l);
                        list.len() - l.len()
                    });
                    w.u8(1).u8(l.len()).u32(start);
                }
                Affine(m, v, c) => {
                    let o = *mat_ids.entry((*m, *v)).or_insert_with(|| {
                        let o = mats.len();
                        m.iter().chain(&[0, 0]).for_each(|&x| {
                            mats.u32(x as u32 as usize);
                        });
                        v.iter().for_each(|&v| {
                            mats.u32(v as usize);
                        });
                        o
                    });
                    w.u8(if v.is_some() { 13 } else { 12 }).u24(to(*c)).u24(end + o - here);
                }
                Shift(x, y, v, c) => {
                    w.u8(if v.is_some() { 15 } else { 14 }).u24(to(*c)).i16(*x).i16(*y);
                    v.iter().for_each(|&v| {
                        w.u32(v as usize);
                    });
                }
                Rotate(v, c) => {
                    w.u8(25).u24(to(*c)).i16(0).u32(*v as usize);
                }
                Scale(v, c) => {
                    w.u8(17).u24(to(*c)).i16(0).i16(0).u32(*v as usize);
                }
            }
            debug_assert_eq!(w.len(), here + self.all[i].size());
        }
        w.0.extend(mats.0);
        if w.len() >= 1 << 24 {
            return Err("too many paints for one font; use fewer or simpler models".into());
        }
        // Neighbouring glyphs with the same clip box share one record.
        let mut clips: Vec<(usize, usize, [i32; 4])> = vec![];
        for r in roots {
            match clips.last_mut() {
                Some(c) if c.1 + 1 == r.glyph && c.2 == r.clip => c.1 = r.glyph,
                _ => clips.push((r.glyph, r.glyph, r.clip)),
            }
        }
        let mut boxes: Vec<[i32; 4]> = clips.iter().map(|c| c.2).collect();
        boxes.sort();
        boxes.dedup();
        let glyphs = 34;
        let layers = glyphs + 4 + 6 * roots.len();
        let paints = layers + 4 + 4 * list.len();
        let clip = paints + w.len();
        let vars = clip + 5 + 7 * clips.len() + 9 * boxes.len();
        let mut o = W::default();
        o.u16(1).u16(0).u32(0).u32(0).u16(0).u32(glyphs).u32(layers).u32(clip).u32(0).u32(vars);
        o.u32(roots.len());
        for r in roots {
            o.u16(r.glyph).u32(paints + at[r.paint as usize] - glyphs);
        }
        o.u32(list.len());
        for p in &list {
            o.u32(paints + at[*p as usize] - layers);
        }
        o.0.extend(w.0);
        o.u8(1).u32(clips.len());
        for c in &clips {
            let k = boxes.binary_search(&c.2).unwrap();
            o.u16(c.0).u16(c.1).u24(5 + 7 * clips.len() + 9 * k);
        }
        for b in &boxes {
            o.u8(1);
            b.iter().for_each(|&v| {
                o.i16(v);
            });
        }
        o.0.extend(store);
        Ok(o.0)
    }
}
