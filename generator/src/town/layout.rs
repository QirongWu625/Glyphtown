//! Text rules of the city font: words become places, water joins up, neighbours stay connected while turning.
use super::space::Store;
use crate::sfnt::{coverage, offsets, W};
use std::collections::BTreeMap;

const SCRIPTS: [&str; 3] = ["DFLT", "hani", "latn"];

pub struct Rules {
    /// Glyph sequence and the place it turns into.
    pub words: Vec<(Vec<usize>, usize)>,
    /// Per water glyph: joined on neither, left, right and both sides.
    pub water: Vec<[usize; 4]>,
    /// Per place: its glyph for each quarter turn.
    pub turns: Vec<[usize; 4]>,
}

fn scripts(features: usize) -> Vec<u8> {
    let mut w = W::default();
    w.u16(SCRIPTS.len());
    for s in SCRIPTS {
        w.tag(s).u16(2 + 6 * SCRIPTS.len());
    }
    w.u16(4).u16(0).u16(0).u16(0xffff).u16(features);
    (0..features).for_each(|i| {
        w.u16(i);
    });
    w.0
}

fn feature(lookups: &[usize]) -> Vec<u8> {
    let mut w = W::default();
    w.u16(0).u16(lookups.len());
    lookups.iter().for_each(|&i| {
        w.u16(i);
    });
    w.0
}

fn features(all: &[(&str, &[usize])]) -> Vec<u8> {
    let mut w = W::default();
    w.u16(all.len());
    let mut body = vec![];
    for (tag, l) in all {
        w.tag(tag).u16(2 + 6 * all.len() + body.len());
        body.extend(feature(l));
    }
    w.0.extend(body);
    w.0
}

fn lookup(ty: usize, sub: Vec<u8>) -> Vec<u8> {
    let mut h = W::default();
    h.u16(ty).u16(0).u16(1);
    offsets(h, vec![sub], &[])
}

fn single(mut m: Vec<(usize, usize)>) -> Vec<u8> {
    m.sort();
    let mut w = W::default();
    w.u16(2).u16(6 + 2 * m.len()).u16(m.len());
    m.iter().for_each(|p| {
        w.u16(p.1);
    });
    w.0.extend(coverage(&m.iter().map(|p| p.0).collect::<Vec<_>>()));
    lookup(1, w.0)
}

fn ligatures(words: &[(Vec<usize>, usize)]) -> Vec<u8> {
    let mut by: BTreeMap<usize, Vec<(&[usize], usize)>> = BTreeMap::new();
    for (w, to) in words {
        by.entry(w[0]).or_default().push((&w[1..], *to));
    }
    let mut blocks = vec![coverage(&by.keys().copied().collect::<Vec<_>>())];
    for v in by.values_mut() {
        v.sort_by_key(|l| std::cmp::Reverse(l.0.len())); // longest match wins
        let ligs = v
            .iter()
            .map(|(rest, to)| {
                let mut w = W::default();
                w.u16(*to).u16(rest.len() + 1);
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
    let mut w = W::default();
    let mut at = 6 + 2 * by.len();
    w.u16(1).u16(at).u16(by.len());
    at += blocks[0].len();
    for b in &blocks[1..] {
        w.u16(at);
        at += b.len();
    }
    w.0.extend(blocks.concat());
    lookup(4, w.0)
}

/// Applies `act` to one glyph of `input` next to a glyph of `beside`.
fn next_to(before: bool, beside: &[usize], input: &[usize], act: usize) -> Vec<u8> {
    let (a, b) = (coverage(beside), coverage(input));
    let mut w = W::default();
    let end = 18;
    let (near, own) = (end, end + a.len());
    w.u16(3);
    if before {
        w.u16(1).u16(near).u16(1).u16(own).u16(0);
    } else {
        w.u16(0).u16(1).u16(own).u16(1).u16(near);
    }
    w.u16(1).u16(0).u16(act);
    w.0.extend(a);
    w.0.extend(b);
    lookup(6, w.0)
}

fn table(version: usize, parts: [Vec<u8>; 3], tail: Option<Vec<u8>>) -> crate::Result<Vec<u8>> {
    let mut at = if tail.is_some() { 14 } else { 10 };
    let mut w = W::default();
    w.u32(version);
    for p in &parts {
        w.u16(at);
        at += p.len();
    }
    if at > 0xffff {
        return Err("too many words and models for one font".into());
    }
    if tail.is_some() {
        w.u32(at);
    }
    w.0.extend(parts.concat());
    w.0.extend(tail.into_iter().flatten());
    Ok(w.0)
}

impl Rules {
    pub fn gsub(&self) -> crate::Result<Vec<u8>> {
        let pick = |k: usize| self.water.iter().map(|w| w[k]).collect::<Vec<_>>();
        let pair = |a: usize, b: usize| self.water.iter().map(move |w| (w[a], w[b]));
        let any = self.water.concat();
        let turn = |q: usize| single(self.turns.iter().map(|t| (t[0], t[q])).collect());
        let lookups = vec![
            ligatures(&self.words),
            single(pair(0, 1).collect()),
            single(pair(0, 2).chain(pair(1, 3)).collect()),
            next_to(true, &any, &pick(0), 1),
            next_to(false, &any, &[pick(0), pick(1)].concat(), 2),
            turn(1),
            turn(2),
            turn(3),
        ];
        let mut h = W::default();
        h.u16(lookups.len());
        let l = offsets(h, lookups, &[]);
        // One record per quarter turn away from the front, on the yaw axis from -1 to 1.
        let half = 8192;
        let ranges = [(1, half, 5), (half + 1, 16384, 6), (-16384, -half - 1, 7)];
        let mut v = W::default();
        v.u16(1).u16(0).u32(ranges.len());
        const SET: usize = 6 + 8;
        const SUB: usize = 6 + 6 + 6;
        let head = 8 + 8 * ranges.len();
        for i in 0..ranges.len() {
            v.u32(head + i * (SET + SUB)).u32(head + i * (SET + SUB) + SET);
        }
        for (lo, hi, l) in ranges {
            v.u16(1).u32(6).u16(1).u16(0).i16(lo).i16(hi);
            v.u16(1).u16(0).u16(1).u16(2).u32(12);
            v.0.extend(feature(&[l]));
        }
        table(
            0x10001,
            [scripts(3), features(&[("calt", &[3, 4]), ("ccmp", &[0]), ("rclt", &[])]), l],
            Some(v.0),
        )
    }

    /// GPOS, and the GDEF table with the variations of its anchors.
    pub fn joints(&self, advance: f64) -> crate::Result<(Vec<u8>, Vec<u8>)> {
        let mut store = Store::default();
        let mut anchors = vec![];
        for x in [-advance / 2.0, advance / 2.0] {
            let (d, v) = store.add(&[&|p| x * p.cos, &|p| p.tilt_sin * (x * p.sin)], 1.0);
            let v = v.unwrap() as usize;
            let mut w = W::default();
            w.u16(3).i16((advance / 2.0 + d[0]) as i32).i16(d[1] as i32).u16(10).u16(16);
            w.u16(v >> 16).u16(v & 0xffff).u16(0x8000);
            w.u16(v >> 16).u16((v & 0xffff) + 1).u16(0x8000);
            anchors.push(w.0);
        }
        // Seen from the back, the street runs the other way.
        let mut all: Vec<(usize, bool)> = self.turns.iter().flat_map(|t| [(t[0], true), (t[1], false), (t[2], false), (t[3], true)]).collect();
        all.sort();
        let cov = coverage(&all.iter().map(|a| a.0).collect::<Vec<_>>());
        let (left, right) = (6 + 4 * all.len(), 6 + 4 * all.len() + anchors[0].len());
        let mut w = W::default();
        w.u16(1).u16(right + anchors[1].len()).u16(all.len());
        for (_, front) in &all {
            let (a, b) = if *front { (left, right) } else { (right, left) };
            w.u16(a).u16(b);
        }
        w.0.extend(anchors.concat());
        w.0.extend(cov);
        let mut h = W::default();
        h.u16(1);
        let l = offsets(h, vec![lookup(3, w.0)], &[]);
        let gpos = table(0x10000, [scripts(1), features(&[("curs", &[0])]), l], None)?;
        let mut g = W::default();
        g.u32(0x10003).u16(0).u16(0).u16(0).u16(0).u16(0).u32(18);
        g.0.extend(store.write()?);
        Ok((gpos, g.0))
    }
}
