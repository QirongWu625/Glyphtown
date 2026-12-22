//! WOFF2 with the glyf transform, which stores outlines about 10% smaller than compressing the raw table.
use crate::stack::Shape;

const TAGS: &str = "cmap head hhea hmtx maxp name OS/2 post cvt  fpgm glyf loca prep CFF  VORG EBDT EBLC gasp hdmx kern LTSH \
PCLT VDMX vhea vmtx BASE GDEF GPOS GSUB EBSC JSTF MATH CBDT CBLC COLR CPAL SVG  sbix acnt avar bdat bloc bsln cvar fdsc feat fmtx fvar";

fn base128(out: &mut Vec<u8>, v: usize) {
    for k in (0..5).rev() {
        let s = v >> (7 * k);
        if s > 0 || k == 0 {
            out.push((s & 127) as u8 | if k > 0 { 128 } else { 0 });
        }
    }
}

fn short(out: &mut Vec<u8>, v: usize) {
    match v {
        0..=252 => out.push(v as u8),
        253..=505 => out.extend([255, (v - 253) as u8]),
        506..=761 => out.extend([254, (v - 506) as u8]),
        _ => out.extend([253, (v >> 8) as u8, v as u8]),
    }
}

fn glyf(shapes: &[Shape]) -> Vec<u8> {
    let (mut contours, mut points, mut flags, mut data) = (vec![], vec![], vec![], vec![]);
    for s in shapes {
        contours.extend((s.len() as i16).to_be_bytes());
        let mut at = (0, 0);
        for c in s {
            short(&mut points, c.len());
            for &(x, y, on) in c {
                let (dx, dy) = (x - at.0, y - at.1);
                at = (x, y);
                let (ax, ay) = (dx.unsigned_abs(), dy.unsigned_abs());
                let (sx, sy) = ((dx >= 0) as u32, (dy >= 0) as u32);
                let sign = sx + 2 * sy;
                let f = if dx == 0 && ay < 1280 {
                    data.push(ay as u8);
                    ((ay & 0xf00) >> 7) + sy
                } else if dy == 0 && ax < 1280 {
                    data.push(ax as u8);
                    10 + ((ax & 0xf00) >> 7) + sx
                } else if ax < 65 && ay < 65 {
                    data.push(((((ax.wrapping_sub(1)) & 15) << 4) | (ay.wrapping_sub(1) & 15)) as u8);
                    20 + ((ax - 1) & 0x30) + (((ay - 1) & 0x30) >> 2) + sign
                } else if (1..769).contains(&ax) && (1..769).contains(&ay) {
                    data.extend([(ax - 1) as u8, (ay - 1) as u8]);
                    84 + 12 * (((ax - 1) & 0x300) >> 8) + (((ay - 1) & 0x300) >> 6) + sign
                } else if ax < 4096 && ay < 4096 {
                    data.extend([(ax >> 4) as u8, ((ax & 15) << 4 | ay >> 8) as u8, ay as u8]);
                    120 + sign
                } else {
                    data.extend([(ax >> 8) as u8, ax as u8, (ay >> 8) as u8, ay as u8]);
                    124 + sign
                };
                flags.push(f as u8 | if on { 0 } else { 128 });
            }
        }
        if !s.is_empty() {
            data.push(0); // no instructions
        }
    }
    let bbox = vec![0u8; 4 * shapes.len().div_ceil(32)]; // every box equals the extent of its points
    let mut out = vec![0, 0, 0, 0];
    out.extend((shapes.len() as u16).to_be_bytes());
    out.extend([0, 1]);
    for n in [contours.len(), points.len(), flags.len(), data.len(), 0, bbox.len(), 0] {
        out.extend((n as u32).to_be_bytes());
    }
    [out, contours, points, flags, data, bbox].concat()
}

/// `tables` in tag order, as in the TrueType file; `shapes` are the outlines behind its glyf table.
pub fn encode(tables: &[(&str, Vec<u8>)], shapes: &[Shape], sfnt_size: usize) -> crate::Result<Vec<u8>> {
    let known: Vec<&[u8]> = (0..TAGS.len().div_ceil(5)).map(|i| &TAGS.as_bytes()[5 * i..5 * i + 4]).collect();
    let (mut dir, mut body) = (vec![], vec![]);
    for (tag, d) in tables {
        match known.iter().position(|k| *k == tag.as_bytes()) {
            Some(i) => dir.push(i as u8),
            None => {
                dir.push(63);
                dir.extend(tag.as_bytes());
            }
        }
        base128(&mut dir, d.len());
        match *tag {
            "glyf" => {
                let t = glyf(shapes);
                base128(&mut dir, t.len());
                body.extend(t);
            }
            "loca" => base128(&mut dir, 0),
            _ => body.extend(d),
        }
    }
    let mut z = vec![];
    let params = brotli::enc::BrotliEncoderParams {
        quality: 11,
        lgwin: 22,
        mode: brotli::enc::backward_references::BrotliEncoderMode::BROTLI_MODE_FONT,
        size_hint: body.len(),
        ..Default::default()
    };
    brotli::BrotliCompress(&mut &body[..], &mut z, &params).map_err(|e| format!("woff2: {e}"))?;
    let total = (48 + dir.len() + z.len()).next_multiple_of(4);
    let mut out = b"wOF2\0\x01\0\0".to_vec();
    out.extend((total as u32).to_be_bytes());
    out.extend((tables.len() as u16).to_be_bytes());
    out.extend([0, 0]);
    out.extend((sfnt_size as u32).to_be_bytes());
    out.extend((z.len() as u32).to_be_bytes());
    out.extend([0, 1, 0, 0]);
    out.extend([0; 20]);
    out.extend(dir);
    out.extend(z);
    out.resize(total, 0);
    Ok(out)
}
