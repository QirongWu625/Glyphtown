use glyphstack::mesh::{Material, Mesh, Texture, Tri, Up};
use glyphstack::project::{self, Model};
use glyphstack::stack::{self, Options, Stack};
use glyphstack::{contour, load, town, voxel};
use std::path::PathBuf;

/// Eight corners and twelve triangles of a 2 x 1 x 1 box, z up.
const V: [[f32; 3]; 8] =
    [[0., 0., 0.], [2., 0., 0.], [2., 1., 0.], [0., 1., 0.], [0., 0., 1.], [2., 0., 1.], [2., 1., 1.], [0., 1., 1.]];
const F: [[usize; 3]; 12] = [
    [0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7], [0, 1, 5], [0, 5, 4], [1, 2, 6], [1, 6, 5], [2, 3, 7], [2, 7, 6], [3, 0, 4], [3, 4, 7],
];

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("glyphstack-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn quick() -> Options {
    Options { layers: 48, ..Default::default() }
}

fn cuboid(s: [f32; 3]) -> Mesh {
    let mut m = Mesh { mats: vec![Material::default()], ..Default::default() };
    for f in F {
        m.push(f.map(|i| [V[i][0] / 2.0 * s[0], V[i][1] * s[1], V[i][2] * s[2]]), 0);
    }
    m
}

#[test]
fn every_format_gives_the_same_box() {
    let d = dir("formats");
    let vs = |sep: &str| V.iter().map(|v| format!("{sep}{} {} {}\n", v[0], v[1], v[2])).collect::<String>();
    let fs = |p: &str, o: usize| F.iter().map(|f| format!("{p}{} {} {}\n", f[0] + o, f[1] + o, f[2] + o)).collect::<String>();
    let mut files: Vec<(&str, Vec<u8>)> = vec![
        ("a.obj", format!("{}{}", vs("v "), fs("f ", 1)).into()),
        ("a.off", format!("OFF\n8 12 0\n{}{}", vs(""), fs("3 ", 0)).into()),
        (
            "a.ply",
            format!(
                "ply\nformat ascii 1.0\nelement vertex 8\nproperty float x\nproperty float y\nproperty float z\n\
                 element face 12\nproperty list uchar int vertex_indices\nend_header\n{}{}",
                vs(""),
                fs("3 ", 0)
            )
            .into(),
        ),
    ];
    let mut stl = vec![0u8; 80];
    stl.extend(12u32.to_le_bytes());
    for f in F {
        stl.extend([0; 12]);
        f.iter().flat_map(|&i| V[i]).for_each(|c| stl.extend(c.to_le_bytes()));
        stl.extend([0; 2]);
    }
    files.push(("a.stl", stl));
    let mut be = b"ply\nformat binary_big_endian 1.0\nelement vertex 8\nproperty float x\nproperty float y\nproperty float z\nelement face 12\nproperty list uchar int vertex_indices\nend_header\n".to_vec();
    V.iter().flatten().for_each(|c| be.extend(c.to_be_bytes()));
    for f in F {
        be.push(3);
        f.iter().for_each(|&i| be.extend((i as u32).to_be_bytes()));
    }
    files.push(("b.ply", be));
    let mut bin: Vec<u8> = V.iter().flatten().flat_map(|c| c.to_le_bytes()).collect();
    F.iter().flatten().for_each(|&i| bin.extend((i as u16).to_le_bytes()));
    let json = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],"buffers":[{"byteLength":168}],
        "bufferViews":[{"buffer":0,"byteLength":96},{"buffer":0,"byteOffset":96,"byteLength":72}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3"},{"bufferView":1,"componentType":5123,"count":36,"type":"SCALAR"}]}"#;
    let json = format!("{json:<width$}", width = json.len().next_multiple_of(4));
    let mut glb = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
    glb.extend((json.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(json.bytes());
    glb.extend((bin.len() as u32).to_le_bytes());
    glb.extend(b"BIN\0");
    glb.extend(bin);
    files.push(("a.glb", glb));
    // two voxels side by side
    let mut vox = b"VOX \x96\0\0\0MAIN\0\0\0\0\0\0\0\0".to_vec();
    vox.extend(b"SIZE\x0c\0\0\0\0\0\0\0\x02\0\0\0\x01\0\0\0\x01\0\0\0XYZI\x0c\0\0\0\0\0\0\0\x02\0\0\0\0\0\0\x01\x01\0\0\x01");
    files.push(("a.vox", vox));

    for (name, bytes) in files {
        let p = d.join(name);
        std::fs::write(&p, &bytes).unwrap();
        let (m, _) = load::load(&p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (lo, hi) = m.bounds();
        assert_eq!([hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]], [2.0, 1.0, 1.0], "{name}");
        // a file cut short must give an error or a smaller mesh, never a crash
        for cut in [bytes.len() / 3, bytes.len() / 2, bytes.len() - 5] {
            std::fs::write(&p, &bytes[..cut]).unwrap();
            let _ = load::load(&p);
        }
    }
}

#[test]
fn models_cannot_read_files_outside_their_folder() {
    let d = dir("escape");
    let j = r#"{"buffers":[{"uri":"../../etc/passwd","byteLength":4}]}"#;
    std::fs::write(d.join("a.gltf"), j).unwrap();
    let Err(e) = load::load(&d.join("a.gltf")) else { panic!("loaded") };
    assert!(e.contains("outside"), "{e}");
}

#[test]
fn solids_are_filled_and_open_shells_too() {
    let closed = voxel::voxelize(&cuboid([1.0, 1.0, 1.0]), 40, 0.0);
    let count = |g: &voxel::Grid| g.solid.iter().filter(|&&v| v == 1).count();
    let full = count(&closed);
    assert!((60_000..70_000).contains(&full), "{full}");
    // without its bottom the box is hollow, but nobody can look in from above
    let mut open = cuboid([1.0, 1.0, 1.0]);
    open.tris.drain(..2);
    assert!(count(&voxel::voxelize(&open, 40, 0.0)) > full * 9 / 10);
    // without its lid it is a tray, which must stay hollow
    let mut tray = cuboid([1.0, 1.0, 0.3]);
    tray.tris.drain(2..4);
    let g = voxel::voxelize(&tray, 40, 0.0);
    let middle = (g.d / 2 * g.h + g.h / 2) * g.w + g.w / 2;
    assert_eq!(g.solid[middle], 0);
}

#[test]
fn outlines_are_smooth_and_compact() {
    let (w, r) = (100usize, 30.0f32);
    let f: Vec<f32> =
        (0..w * w).map(|i| r + 0.5 - ((i % w) as f32 + 0.5 - 50.0).hypot((i / w) as f32 + 0.5 - 50.0)).map(|v| v.clamp(0.0, 1.0)).collect();
    let b = contour::Box2 { x0: 15, y0: 15, x1: 85, y1: 85 };
    let loops = contour::trace(&f, w, b, 0.5);
    assert_eq!(loops.len(), 1);
    let c = contour::fit(&loops[0], 0.5, |p| [(p[0] - 50.0) * 100.0, (p[1] - 50.0) * 100.0]).unwrap();
    assert!(c.len() <= 32, "{} points", c.len());
    // walk the quadratic curve and measure its distance from the true circle
    let n = c.len();
    let p = |i: usize| (c[i % n].0 as f32 / 100.0, c[i % n].1 as f32 / 100.0);
    for i in 0..n {
        assert!(!c[i].2, "a circle has no corners");
        let (a, q, z) = (p(i + n - 1), p(i), p(i + 1));
        let (s, e) = (((a.0 + q.0) / 2.0, (a.1 + q.1) / 2.0), ((q.0 + z.0) / 2.0, (q.1 + z.1) / 2.0));
        for k in 0..=8 {
            let t = k as f32 / 8.0;
            let g = |s: f32, q: f32, e: f32| (1.0 - t) * (1.0 - t) * s + 2.0 * t * (1.0 - t) * q + t * t * e;
            let d = g(s.0, q.0, e.0).hypot(g(s.1, q.1, e.1));
            assert!((d - r).abs() < 0.5, "off by {}", d - r);
        }
    }
}

/// For every wall point between two layers, some layer must cover the line of sight.
#[test]
fn thin_poles_have_no_gaps() {
    let s = stack::build(&cuboid([0.03, 0.03, 1.0]), &Options { layers: 96, ..Default::default() }).unwrap();
    let mut z: Vec<f32> = s.layers.iter().map(|l| l.z).collect();
    z.dedup();
    let depth = s.shapes[0][0].iter().map(|p| p.1).max().unwrap() - s.shapes[0][0].iter().map(|p| p.1).min().unwrap();
    let t = 20f32.to_radians();
    let gap = z.windows(2).map(|w| w[1] - w[0]).fold(0.0, f32::max) * t.cos();
    assert!(gap <= depth as f32 * t.sin() * 1.1, "step {gap} on screen, layer covers {}", depth as f32 * t.sin());
}

/// The same for a needle, where neighbouring layers of slightly different size share an outline.
#[test]
fn needles_have_no_gaps() {
    let mut m = cuboid([0.08, 0.02, 1.0]);
    for t in &mut m.tris {
        t.p = t.p.map(|p| [p[0] * (1.0 - 0.7 * p[2]), p[1] * (1.0 - 0.7 * p[2]), p[2]]);
    }
    m.tris.extend(cuboid([0.6, 0.3, 0.3]).tris);
    let s = stack::build(&m, &Options { layers: 56, ..Default::default() }).unwrap();
    let t = 20f32.to_radians();
    for l in s.layers.windows(2) {
        let y: Vec<i32> = s.shapes[l[0].paints[0].1 as usize].iter().flatten().map(|p| p.1).collect();
        let depth = (y.iter().max().unwrap() - y.iter().min().unwrap()) as f32;
        let step = l[1].z - l[0].z;
        assert!(step * t.cos() <= depth * t.sin() * 1.1, "at {}: step {step}, layer {depth} deep", l[0].z);
    }
}

#[test]
fn textures_and_hidden_colours() {
    let red = Texture::new(2, 2, vec![[255, 0, 0, 255]; 4]);
    let mut m = cuboid([1.0, 1.0, 1.0]);
    m.mats[0] = Material { color: [1.0; 4], texture: Some(red.into()), ..Default::default() };
    // a green block sealed inside must leave no trace
    m.mats.push(Material { color: [0.0, 1.0, 0.0, 1.0], ..Default::default() });
    let inner: Vec<Tri> = m.tris.iter().map(|t| Tri { p: t.p.map(|p| p.map(|v| 0.25 + v * 0.5)), mat: 1, ..*t }).collect();
    m.tris.extend(inner);
    let s = stack::build(&m, &Options { light: 0.0, ..quick() }).unwrap();
    assert_eq!(s.palette.len(), 1, "{:?}", s.palette);
    assert!(s.palette[0][0] > 240 && s.palette[0][1] < 10);
}

#[test]
fn degenerate_models_do_not_crash() {
    for s in [[1.0, 1.0, 0.0], [1.0, 0.0, 1.0], [1e-9, 1e-9, 1e-9], [1e6, 1e6, 1e6]] {
        assert!(stack::build(&cuboid(s), &quick()).is_ok_and(|s| !s.layers.is_empty()), "{s:?}");
    }
    assert!(stack::build(&cuboid([1.0, 1e-4, 1e-4]), &quick()).is_err_and(|e| e.contains("thinner")));
    let mut m = Mesh::default();
    assert!(m.clean().is_err());
}

fn model(doc: serde_json::Value) -> Model {
    Model { file: "models/model.json".into(), doc }
}

#[test]
fn font_is_valid_and_words_need_letters() {
    let box_ = serde_json::json!([{"type": "box", "size": [200, 100, 300], "color": "red", "top": "#ffffff"}]);
    let ms = [
        model(serde_json::json!({"name": "a", "chars": ["🦊", "山"], "words": ["fox"], "parts": box_, "author": "x", "license": "MIT"})),
        model(serde_json::json!({"name": "b", "chars": ["❤️"], "parts": box_, "author": "x", "license": "MIT"})),
    ];
    assert_eq!(project::check(&ms), Vec::<String>::new());
    let f = project::build(&ms, &quick(), None, "Test").unwrap();
    let ttf = f.ttf();
    let face = ttf_parser::Face::parse(&ttf, 0).unwrap();
    assert!(face.is_variable() && face.tables().colr.is_some());
    let g = face.glyph_index('🦊').unwrap();
    assert_eq!(face.glyph_index('山'), Some(g));
    assert!(face.is_color_glyph(g) && face.glyph_index('❤').is_some() && face.glyph_index('f').is_none());
    let w = f.woff2().unwrap();
    assert_eq!(&w[..4], b"wOF2");
    assert!(w.len() % 4 == 0 && w.len() < ttf.len());
}

#[test]
fn check_finds_what_reviewers_would() {
    let ms = [
        model(serde_json::json!({"name": "a", "chars": ["a"], "source": "a.glb", "author": "x", "license": "CC0-1.0"})),
        model(serde_json::json!({"name": "b", "chars": ["a"], "source": "b.glb", "author": "x", "license": "CC-BY-NC-4.0"})),
        model(serde_json::json!({})),
    ];
    let e = project::check(&ms).join("\n");
    for t in ["already used", "not accepted", "\"name\" is missing", "\"author\" is missing", "needs \"source\""] {
        assert!(e.contains(t), "{t} not in {e}");
    }
    let bad = model(serde_json::json!({"source": "../secret.stl"}));
    assert!(bad.stack(&quick()).is_err());
}

#[test]
fn slices_survive_saving() {
    let s = stack::build(&cuboid([1.0, 0.5, 0.7]), &quick()).unwrap();
    let p = dir("slices").join("slices.json");
    std::fs::write(&p, project::write_stack(&s)).unwrap();
    let r: Stack = project::read_stack(&p).unwrap();
    assert_eq!((s.palette, s.shapes, s.layers.len()), (r.palette, r.shapes, r.layers.len()));
    std::fs::write(&p, r##"{"format":"glyphstack-slices","version":1,"palette":["#fff000"],"shapes":[],"layers":[[0,0,9]]}"##).unwrap();
    assert!(project::read_stack(&p).is_err());
}

#[test]
fn up_axis_is_respected() {
    let mut m = cuboid([1.0, 3.0, 1.0]);
    glyphstack::mesh::orient(&mut m, Up::Y, 0.0);
    let (lo, hi) = m.bounds();
    assert_eq!(hi[2] - lo[2], 3.0);
}

#[test]
fn city_takes_sliced_models() {
    let d = dir("city");
    let pole = stack::build(&cuboid([0.03, 0.03, 1.0]), &quick()).unwrap();
    std::fs::write(d.join("slices.json"), project::write_stack(&pole)).unwrap();
    let mut m = model(serde_json::json!({"name": "pole", "chars": ["🏮", "路灯"], "words": ["streetlamp"], "source": "slices.json", "author": "x", "license": "MIT"}));
    m.file = d.join("model.json");
    let city = town::build(&[m], &Options::default()).unwrap();
    assert!(["路灯", "streetlamp", "摩天轮", "tower"].iter().all(|w| city.tokens.iter().any(|t| t == w)));
    let ttf = city.font.ttf();
    let face = ttf_parser::Face::parse(&ttf, 0).unwrap();
    assert!("🏮山a".chars().all(|c| face.glyph_index(c).is_some_and(|g| face.is_color_glyph(g))));
    // Different clip boxes would make browsers draw the tiles of a line out of order.
    let colr = face.raw_face().table(ttf_parser::Tag::from_bytes(b"COLR")).unwrap();
    let int = |at: usize, n: usize| colr[at..at + n].iter().fold(0, |v, &b| v << 8 | b as usize);
    let clips = int(22, 4);
    let boxes: std::collections::BTreeSet<_> = (0..int(clips + 1, 4)).map(|i| int(clips + 5 + 7 * i + 4, 3)).collect();
    assert_eq!(boxes.len(), 1);
    let page = town::update_page("a/*TOK*/old/*END*/b", &city.tokens).unwrap();
    assert!(page.contains("|streetlamp|") && page.contains("路灯|") && !page.contains("old"));
}
