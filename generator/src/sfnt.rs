//! Low-level pieces of an OpenType font file, shared by both kinds of font.
use crate::contour::Contour;
use crate::stack::Shape;
use std::collections::{BTreeMap, HashMap};

/// A finished font, ready to be written in either format.
pub struct Font {
    tables: Vec<(&'static str, Vec<u8>)>,
    shapes: Vec<Shape>,
}

impl Font {
    pub fn ttf(&self) -> Vec<u8> {
        assemble(&self.tables)
    }
    pub fn woff2(&self) -> crate::Result<Vec<u8>> {
        crate::woff2::encode(&self.tables, &self.shapes, self.ttf().len())
    }
}

#[derive(Default)]
pub struct W(pub Vec<u8>);
impl W {
    pub fn u8(&mut self, v: usize) -> &mut Self {
        self.0.push(v as u8);
        self
    }
    pub fn u16(&mut self, v: usize) -> &mut Self {
        self.0.extend((v as u16).to_be_bytes());
        self
    }
    pub fn i16(&mut self, v: i32) -> &mut Self {
        self.0.extend((v.clamp(-32768, 32767) as i16).to_be_bytes());
        self
    }
    pub fn u24(&mut self, v: usize) -> &mut Self {
        self.0.extend(&(v as u32).to_be_bytes()[1..]);
        self
    }
    pub fn u32(&mut self, v: usize) -> &mut Self {
        self.0.extend((v as u32).to_be_bytes());
        self
    }
    pub fn tag(&mut self, t: &str) -> &mut Self {
        self.0.extend(t.as_bytes());
        self
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

#[derive(Default)]
pub struct Outlines {
    shapes: Vec<Shape>,
    glyf: Vec<u8>,
    loca: Vec<usize>,
    metrics: Vec<(usize, i32)>,
    ids: HashMap<Shape, usize>,
    bbox: Option<[i32; 4]>,
    max_points: usize,
    max_contours: usize,
}

impl Outlines {
    pub fn count(&self) -> usize {
        self.loca.len()
    }

    pub fn add(&mut self, s: &[Contour], advance: usize) -> usize {
        self.loca.push(self.glyf.len());
        self.shapes.push(s.to_vec());
        let id = self.loca.len() - 1;
        if s.is_empty() {
            self.metrics.push((advance, 0));
            return id;
        }
        let pts: Vec<(i32, i32, bool)> = s.iter().flatten().copied().collect();
        let lo = |f: fn(&(i32, i32, bool)) -> i32| pts.iter().map(f).min().unwrap();
        let hi = |f: fn(&(i32, i32, bool)) -> i32| pts.iter().map(f).max().unwrap();
        let b = [lo(|p| p.0), lo(|p| p.1), hi(|p| p.0), hi(|p| p.1)];
        let t = self.bbox.unwrap_or(b);
        self.bbox = Some([t[0].min(b[0]), t[1].min(b[1]), t[2].max(b[2]), t[3].max(b[3])]);
        self.metrics.push((advance, b[0]));
        self.max_points = self.max_points.max(pts.len());
        self.max_contours = self.max_contours.max(s.len());
        let mut w = W::default();
        w.i16(s.len() as i32);
        b.iter().for_each(|&v| {
            w.i16(v);
        });
        let mut end = 0;
        for c in s {
            end += c.len();
            w.u16(end - 1);
        }
        w.u16(0);
        let (mut flags, mut xs, mut ys) = (vec![], W::default(), W::default());
        let mut at = (0, 0);
        for p in &pts {
            let mut f = p.2 as u8;
            for (d, out, short, same) in [(p.0 - at.0, &mut xs, 2u8, 16u8), (p.1 - at.1, &mut ys, 4, 32)] {
                match d {
                    0 => f |= same,
                    -255..=255 => {
                        f |= short | if d > 0 { same } else { 0 };
                        out.u8(d.unsigned_abs() as usize);
                    }
                    _ => {
                        out.i16(d);
                    }
                }
            }
            at = (p.0, p.1);
            flags.push(f);
        }
        let mut i = 0;
        while i < flags.len() {
            let n = flags[i..].iter().take(256).take_while(|&&f| f == flags[i]).count();
            if n > 1 {
                w.u8(flags[i] as usize | 8).u8(n - 1);
            } else {
                w.u8(flags[i] as usize);
            }
            i += n;
        }
        w.0.extend(xs.0);
        w.0.extend(ys.0);
        w.0.resize(w.len().next_multiple_of(4), 0);
        self.glyf.extend(w.0);
        id
    }

    pub fn shape(&mut self, s: Shape) -> usize {
        if let Some(&i) = self.ids.get(&s) {
            return i;
        }
        let i = self.add(&s, 0);
        self.ids.insert(s, i);
        i
    }
}

pub fn notdef() -> Shape {
    let r = |a: i32, b: i32, c: i32, d: i32| vec![(a, b, true), (a, d, true), (c, d, true), (c, b, true)];
    let mut inner = r(90, 40, 410, 660);
    inner.reverse();
    vec![r(50, 0, 450, 700), inner]
}

/// What differs between the fonts this crate writes.
pub struct Info {
    pub names: Vec<(usize, String)>,
    /// tag, minimum, default, maximum, name
    pub axes: Vec<(&'static str, f32, f32, f32, &'static str)>,
    pub ascent: i32,
    pub descent: i32,
    pub win: [usize; 2],
    /// Height of small letters and of capitals.
    pub caps: [i32; 2],
}

/// Adds the tables every font needs to the colour and layout tables in `t`.
pub fn finish(
    mut out: Outlines,
    cmap: &BTreeMap<u32, usize>,
    mut info: Info,
    mut t: Vec<(&'static str, Vec<u8>)>,
) -> crate::Result<Font> {
    let n = out.loca.len();
    if n > 65535 {
        return Err(format!(
            "{n} outlines do not fit in one font (limit 65535); split the models or use fewer layers"
        ));
    }
    out.loca.push(out.glyf.len());
    let b = out.bbox.unwrap_or([0, 0, 1000, 1000]);
    let mut w = W::default();
    w.u16(4).i16(500).u16(400).u16(5).u16(0);
    [650, 600, 0, 75, 650, 600, 0, 350, 50, 300, 0].iter().for_each(|&v| {
        w.i16(v);
    });
    w.0.extend([0; 10]);
    w.0.extend([0; 16]);
    w.tag("GLST")
        .u16(0x40)
        .u16(*cmap.keys().next().unwrap_or(&32) as usize)
        .u16((*cmap.keys().last().unwrap_or(&32)).min(0xffff) as usize);
    w.i16(info.ascent)
        .i16(-info.descent)
        .i16(0)
        .u16(info.win[0])
        .u16(info.win[1])
        .u32(1)
        .u32(0)
        .i16(info.caps[0])
        .i16(info.caps[1])
        .u16(0)
        .u16(32)
        .u16(12);
    t.push(("OS/2", w.0));
    t.push(("cmap", write_cmap(cmap)));
    let mut w = W::default();
    w.u32(0x10000).u16(16).u16(2).u16(info.axes.len()).u16(20).u16(0).u16(4 + 4 * info.axes.len());
    for (i, (tag, lo, df, hi, name)) in info.axes.iter().enumerate() {
        w.tag(tag);
        [lo, df, hi].iter().for_each(|v| {
            w.u32((*v * 65536.0) as i32 as u32 as usize);
        });
        w.u16(0).u16(256 + i);
        info.names.push((256 + i, name.to_string()));
    }
    t.push(("fvar", w.0));
    let mut w = W::default();
    w.u32(0x10000).u32(0x10000).u32(0).u32(0x5f0f3cf5).u16(0x80b).u16(1000);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as usize
        + 2_082_844_800;
    w.u32(0).u32(now).u32(0).u32(now);
    b.iter().for_each(|&v| {
        w.i16(v);
    });
    w.u16(0).u16(8).i16(2).u16(1).u16(0);
    t.push(("head", w.0));
    let mut w = W::default();
    let adv = out.metrics.iter().map(|m| m.0).max().unwrap_or(0);
    w.u32(0x10000)
        .i16(info.ascent)
        .i16(-info.descent)
        .i16(0)
        .u16(adv)
        .i16(b[0])
        .i16(0)
        .i16(b[2])
        .i16(1)
        .i16(0)
        .i16(0);
    w.0.extend([0; 10]);
    w.u16(n);
    t.push(("hhea", w.0));
    let mut w = W::default();
    out.metrics.iter().for_each(|m| {
        w.u16(m.0).i16(m.1);
    });
    t.push(("hmtx", w.0));
    let mut w = W::default();
    out.loca.iter().for_each(|&v| {
        w.u32(v);
    });
    t.push(("loca", w.0));
    t.push(("glyf", out.glyf));
    let mut w = W::default();
    w.u32(0x10000)
        .u16(n)
        .u16(out.max_points)
        .u16(out.max_contours)
        .u16(0)
        .u16(0)
        .u16(2);
    w.0.extend([0; 16]);
    t.push(("maxp", w.0));
    t.push(("name", names(&info.names)));
    let mut w = W::default();
    w.u32(0x30000);
    w.0.extend([0; 28]);
    t.push(("post", w.0));
    t.sort_by_key(|x| x.0);
    Ok(Font { tables: t, shapes: out.shapes })
}

pub fn coverage(ids: &[usize]) -> Vec<u8> {
    let mut v = ids.to_vec();
    v.sort();
    v.dedup();
    let mut w = W::default();
    w.u16(1).u16(v.len());
    v.iter().for_each(|&i| {
        w.u16(i);
    });
    w.0
}

/// Header of 16-bit offsets followed by the blocks they point to.
pub fn offsets(head: W, blocks: Vec<Vec<u8>>, tail: &[u8]) -> Vec<u8> {
    let mut w = head;
    let mut at = w.len() + 2 * blocks.len() + tail.len();
    for b in &blocks {
        w.u16(at);
        at += b.len();
    }
    w.0.extend(tail);
    w.0.extend(blocks.concat());
    w.0
}

// ---------------------------------------------------------------- plain tables

fn write_cmap(m: &BTreeMap<u32, usize>) -> Vec<u8> {
    let mut runs: Vec<(u32, u32, usize)> = vec![];
    for (&c, &g) in m {
        match runs.last_mut() {
            Some(r) if r.1 + 1 == c && r.2 + (c - r.0) as usize == g && c != 0x10000 => r.1 = c,
            _ => runs.push((c, c, g)),
        }
    }
    // Short runs of neighbouring characters share one segment that lists its glyphs; long runs need no list.
    let mut seg: Vec<(u32, u32, bool)> = vec![];
    for r in runs.iter().filter(|r| r.1 < 0xffff) {
        let list = r.1 - r.0 < 8;
        match seg.last_mut() {
            Some(s) if s.2 && list && s.1 + 1 == r.0 => s.1 = r.1,
            _ => seg.push((r.0, r.1, list)),
        }
    }
    seg.push((0xffff, 0xffff, false));
    let n = seg.len();
    let p = 1usize << n.ilog2();
    let (mut ends, mut starts, mut deltas, mut places, mut list) = <(W, W, W, W, W)>::default();
    for (i, &(a, b, listed)) in seg.iter().enumerate() {
        ends.u16(b as usize);
        starts.u16(a as usize);
        if listed {
            deltas.u16(0);
            places.u16(2 * (n - i) + list.len());
            (a..=b).for_each(|c| {
                list.u16(m[&c]);
            });
        } else {
            deltas.u16(m.get(&a).filter(|_| a < 0xffff).map_or(1, |g| g.wrapping_sub(a as usize)));
            places.u16(0);
        }
    }
    let size = 16 + 8 * n + list.len();
    let mut f4 = W::default();
    f4.u16(4).u16(size).u16(0).u16(2 * n).u16(2 * p).u16(n.ilog2() as usize).u16(2 * (n - p));
    f4.0.extend([ends.0, vec![0; 2], starts.0, deltas.0, places.0, list.0].concat());
    let mut f12 = W::default();
    f12.u16(12).u16(0).u32(16 + 12 * runs.len()).u32(0).u32(runs.len());
    runs.iter().for_each(|r| {
        f12.u32(r.0 as usize).u32(r.1 as usize).u32(r.2);
    });
    // The small table cannot be longer than 64 KB or hold characters such as emoji; the large one is only for those.
    let fits = size <= 0xffff;
    let mut all = vec![];
    if fits {
        all.push((1, f4.0));
    }
    if !fits || m.keys().any(|&c| c > 0xffff) {
        all.push((10, f12.0));
    }
    let mut w = W::default();
    w.u16(0).u16(all.len());
    let mut at = 4 + 8 * all.len();
    for (kind, t) in &all {
        w.u16(3).u16(*kind).u32(at);
        at += t.len();
    }
    all.into_iter().for_each(|t| w.0.extend(t.1));
    w.0
}

fn names(all: &[(usize, String)]) -> Vec<u8> {
    let mut w = W::default();
    let mut data = vec![];
    w.u16(0).u16(all.len()).u16(6 + 12 * all.len());
    for (id, s) in all {
        let b: Vec<u8> = s.encode_utf16().take(16000).flat_map(|u| u.to_be_bytes()).collect();
        w.u16(3).u16(1).u16(0x409).u16(*id).u16(b.len()).u16(data.len());
        data.extend(b);
    }
    w.0.extend(data);
    w.0
}

fn assemble(t: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let sum = |b: &[u8]| {
        b.chunks(4).fold(0u32, |a, c| {
            let mut q = [0; 4];
            q[..c.len()].copy_from_slice(c);
            a.wrapping_add(u32::from_be_bytes(q))
        })
    };
    let n = t.len();
    let p = 1usize << n.ilog2();
    let mut w = W::default();
    w.u32(0x10000).u16(n).u16(16 * p).u16(n.ilog2() as usize).u16(16 * (n - p));
    let mut at = 12 + 16 * n;
    let mut head = 0;
    for (tag, d) in t {
        if *tag == "head" {
            head = at;
        }
        w.tag(tag).u32(sum(d) as usize).u32(at).u32(d.len());
        at += d.len().next_multiple_of(4);
    }
    for (_, d) in t {
        w.0.extend(d);
        w.0.resize(w.len().next_multiple_of(4), 0);
    }
    let adj = 0xB1B0AFBAu32.wrapping_sub(sum(&w.0));
    w.0[head + 8..head + 12].copy_from_slice(&adj.to_be_bytes());
    w.0
}

#[test]
fn cmap_holds_thousands_of_scattered_characters() {
    use ttf_parser::{cmap::Table, PlatformId};
    // every third run is long, the others jump about as Han characters do
    let han = (0x4e00..0x9fffu32).map(|c| (c, if c % 300 < 100 { c as usize % 300 + 7 } else { c as usize * 7919 % 4001 + 1 }));
    let mut m: BTreeMap<u32, usize> = (0x20..0x7f).map(|c| (c, c as usize - 29)).chain(han).collect();
    for emoji in [false, true] {
        if emoji {
            m.insert(0x1f98a, 5);
        }
        let b = write_cmap(&m);
        let t = Table::parse(&b).unwrap();
        assert_eq!(t.subtables.len(), 1 + emoji as u16);
        for s in t.subtables {
            assert!(s.platform_id == PlatformId::Windows && s.is_unicode());
            let small = s.encoding_id == 1;
            for (&c, &g) in m.iter().filter(|x| !small || *x.0 < 0xffff) {
                assert_eq!(s.glyph_index(c).map(|i| i.0 as usize), Some(g), "{c:x}");
            }
            assert_eq!(s.glyph_index(0x3000), None);
        }
    }
}
