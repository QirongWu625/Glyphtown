use glyphstack::mesh::Up;
use glyphstack::{load, project, stack, town, Result};
use std::path::{Path, PathBuf};
use std::time::Instant;

const HELP: &str = "glyphstack: turns 3D models into font glyphs you can rotate

  glyphstack font fox.glb=🦊 cup.stl=☕ -o MyFont   convert files straight into a font
  glyphstack add fox.glb --char 🦊 --word fox --author NAME --license CC0-1.0
                                                   add a model to the models/ folder
  glyphstack build models -o fonts/MyFont          build one font from every model in a folder
  glyphstack town                                  build the Glyphtown city font; run it in the project folder
  glyphstack check models                          check a folder before you send it

Output of font and build: MyFont.ttf, MyFont.woff2 and MyFont.html, a page to try it.

Options
  -o PATH            output path without extension
  --name NAME        font name (font, build) or model name (add)
  --letters FILE     TTF or OTF that supplies letters, needed for --word triggers
  --layers N         layers along the longest side; more is smoother and slower;
                     default 120, or 56 for add, which suits the city
  --colors N         most colours per model, default 12
  --up y|z           which way is up, if the model comes out lying down
  --yaw DEG          turn the model so that its front faces the reader
  --exposure X       brightness, 1 = as is; default automatic
  --size X           scale of the glyph, default 1
  --credit URL       where the model comes from (add)
  --dir DIR          models folder for add, default models
";

#[derive(Default)]
struct Args {
    free: Vec<String>,
    opt: Vec<(String, String)>,
}

impl Args {
    fn all(&self, k: &str) -> Vec<String> {
        self.opt.iter().filter(|o| o.0 == k).map(|o| o.1.clone()).collect()
    }
    fn get(&self, k: &str) -> Option<String> {
        self.all(k).pop()
    }
    fn num(&self, k: &str) -> Result<Option<f64>> {
        self.get(k)
            .map(|v| v.parse().map_err(|_| format!("--{k} needs a number, not {v}")))
            .transpose()
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut it = std::env::args().skip(1);
    let cmd = it.next().unwrap_or_default();
    let mut a = Args::default();
    let known = [
        "o", "name", "letters", "layers", "colors", "up", "yaw", "exposure", "size", "credit", "dir", "char", "word", "author",
        "license",
    ];
    while let Some(x) = it.next() {
        match x.strip_prefix("--").or(x.strip_prefix('-')) {
            Some("help" | "h") => {
                print!("{HELP}");
                return Ok(());
            }
            Some(k) if known.contains(&k) => a.opt.push((k.into(), it.next().ok_or(format!("{x} needs a value"))?)),
            Some(_) => return Err(format!("unknown option {x}; see glyphstack --help")),
            None => a.free.push(x),
        }
    }
    let mut o = stack::Options::default();
    if let Some(n) = a.num("layers")? {
        o.layers = n as usize;
    }
    if let Some(n) = a.num("colors")? {
        o.colors = n as usize;
    }
    if let Some(n) = a.num("exposure")? {
        o.exposure = n as f32;
    }
    let t = Instant::now();
    match cmd.as_str() {
        "font" => {
            let mut models = vec![];
            for (i, f) in a.free.iter().enumerate() {
                let (p, c) = f.rsplit_once('=').unwrap_or((f, ""));
                let c = if c.is_empty() {
                    char::from_u32('A' as u32 + i as u32).unwrap().to_string()
                } else {
                    c.into()
                };
                let p = std::path::absolute(p).map_err(|e| e.to_string())?;
                let name = p.file_name().ok_or("bad file name")?.to_string_lossy().to_string();
                let mut doc = serde_json::json!({"name": name, "chars": [c], "source": name});
                for k in ["yaw", "size"] {
                    if let Some(v) = a.num(k)? {
                        doc[k] = v.into();
                    }
                }
                if let Some(u) = a.get("up") {
                    doc["up"] = u.into();
                }
                models.push(project::Model {
                    file: p.with_file_name("model.json"),
                    doc,
                });
            }
            if models.is_empty() {
                return Err("name at least one model file".into());
            }
            emit(&models, &a, &o, t)
        }
        "build" => {
            let models = project::scan(Path::new(a.free.first().map_or("models", |s| s)))?;
            for p in project::check(&models) {
                eprintln!("warning: {p}");
            }
            emit(&models, &a, &o, t)
        }
        "check" => {
            let models = project::scan(Path::new(a.free.first().map_or("models", |s| s)))?;
            let mut e = project::check(&models);
            for m in &models {
                if let Err(x) = m.stack(&o) {
                    e.push(format!("{}: {x}", m.file.display()));
                }
            }
            if e.is_empty() {
                println!("{} models, all good", models.len());
                return Ok(());
            }
            Err(format!("{} problems\n{}", e.len(), e.join("\n")))
        }
        "add" => {
            if a.get("layers").is_none() {
                o.layers = town::LAYERS;
            }
            add(&a, &o, t)
        }
        "town" => city(&a, &o, t),
        "" | "help" | "--help" | "-h" => {
            print!("{HELP}\nReads: {}\n", load::FORMATS);
            Ok(())
        }
        c => Err(format!("unknown command {c}; see glyphstack --help")),
    }
}

fn write(p: &Path, b: &[u8]) -> Result<()> {
    if let Some(d) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(p, b).map_err(|e| format!("{}: {e}", p.display()))
}

fn emit(models: &[project::Model], a: &Args, o: &stack::Options, t: Instant) -> Result<()> {
    let out = a.get("o").unwrap_or("Glyphstack".into());
    let stem = Path::new(&out)
        .file_name()
        .ok_or("-o needs a file name")?
        .to_string_lossy()
        .to_string();
    let family = a.get("name").unwrap_or(stem.clone());
    let letters = a
        .get("letters")
        .map(|p| std::fs::read(&p).map_err(|e| format!("{p}: {e}")))
        .transpose()?;
    if letters.is_none() && models.iter().any(|m| !m.triggers().1.is_empty()) {
        eprintln!("note: words and phrases only work with --letters FONT.ttf; building single characters only");
    }
    let font = project::build(models, o, letters.as_deref(), &family)?;
    let made = t.elapsed();
    let (ttf, woff) = (font.ttf(), font.woff2()?);
    let path = |e: &str| PathBuf::from(format!("{out}.{e}"));
    write(&path("ttf"), &ttf)?;
    write(&path("woff2"), &woff)?;
    let mut text = String::new();
    for m in models {
        let (c, w) = m.triggers();
        match (c.first(), w.first().filter(|_| letters.is_some())) {
            (Some(c), _) => text.push(*c),
            (_, Some(w)) => text += &format!(" {w} "),
            _ => {}
        }
    }
    write(
        &path("html"),
        include_str!("page.html")
            .replace("FONT", &stem)
            .replace("TEXT", &text)
            .as_bytes(),
    )?;
    println!(
        "{} models in {:.2} s: {out}.ttf {} KB, {out}.woff2 {} KB, {out}.html",
        models.len(),
        made.as_secs_f32(),
        ttf.len().div_ceil(1000),
        woff.len().div_ceil(1000)
    );
    Ok(())
}

/// Builds fonts/Glyphtown from models/ and refreshes the demo page in docs/, all inside one project folder.
fn city(a: &Args, o: &stack::Options, t: Instant) -> Result<()> {
    let root = PathBuf::from(a.free.first().map_or(".", |s| s));
    let models = project::scan(&root.join("models"))?;
    let made = town::build(&models, o)?;
    let (ttf, woff) = (made.font.ttf(), made.font.woff2()?);
    write(&root.join("fonts/Glyphtown.ttf"), &ttf)?;
    write(&root.join("fonts/Glyphtown.woff2"), &woff)?;
    let page = root.join("docs/index.html");
    if page.is_file() {
        let html = std::fs::read_to_string(&page).map_err(|e| format!("{}: {e}", page.display()))?;
        let new = town::update_page(&html, &made.tokens).ok_or(format!("{}: the word list marks are missing", page.display()))?;
        if new != html {
            write(&page, new.as_bytes())?;
        }
        write(&root.join("docs/fonts/Glyphtown.woff2"), &woff)?;
    }
    println!(
        "{} models, {} glyphs, {} characters in {:.2} s: Glyphtown.ttf {} KB, Glyphtown.woff2 {} KB",
        models.len(),
        made.glyphs,
        made.chars,
        t.elapsed().as_secs_f32(),
        ttf.len().div_ceil(1000),
        woff.len().div_ceil(1000)
    );
    Ok(())
}

fn add(a: &Args, o: &stack::Options, t: Instant) -> Result<()> {
    let [src] = &a.free[..] else {
        return Err("add takes one model file".into());
    };
    let src = Path::new(src);
    let stem = src.file_stem().ok_or("bad file name")?.to_string_lossy().to_string();
    let name = a.get("name").unwrap_or(stem);
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        return Err("--name needs at least one letter or digit".into());
    }
    let up = match a.get("up").as_deref() {
        None => None,
        Some("y") => Some(Up::Y),
        Some("z") => Some(Up::Z),
        Some(u) => return Err(format!("--up is y or z, not {u}")),
    };
    let mut doc = serde_json::json!({
        "name": name, "chars": a.all("char"), "words": a.all("word"),
        "source": "slices.json", "author": a.get("author").unwrap_or_default(), "license": a.get("license").unwrap_or_default(),
    });
    if let Some(c) = a.get("credit") {
        doc["credit_url"] = c.into();
    }
    if let Some(s) = a.num("size")? {
        doc["size"] = s.into();
    }
    let root = PathBuf::from(a.get("dir").unwrap_or("models".into()));
    let dir = root.join(slug);
    if dir.exists() {
        return Err(format!(
            "{} already exists; choose another --name or delete it first",
            dir.display()
        ));
    }
    let m = project::Model {
        file: dir.join("model.json"),
        doc,
    };
    let mut all = if root.is_dir() {
        project::scan(&root).unwrap_or_default()
    } else {
        vec![]
    };
    let before = project::check(&all).len();
    all.push(m);
    let e = project::check(&all);
    if e.len() > before {
        return Err(e[before..].join("\n"));
    }
    let m = all.pop().unwrap();
    let s = project::convert(src, up, a.num("yaw")?.unwrap_or(0.0) as f32, o)?;
    let slices = project::write_stack(&s);
    write(&dir.join("slices.json"), slices.as_bytes())?;
    write(&m.file, (serde_json::to_string_pretty(&m.doc).unwrap() + "\n").as_bytes())?;
    println!(
        "{} added in {:.2} s: {} layers, {} colours, {} KB\nNext: {}",
        dir.display(),
        t.elapsed().as_secs_f32(),
        s.layers.len(),
        s.palette.len(),
        slices.len().div_ceil(1000),
        if Path::new("docs/index.html").is_file() && root == Path::new("models") {
            "glyphstack town, then open docs/index.html".into()
        } else {
            format!("glyphstack build {} -o MyFont, then open MyFont.html", root.display())
        }
    );
    Ok(())
}
