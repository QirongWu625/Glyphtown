# glyphstack

A command line tool that turns 3D models into colour font glyphs you can rotate. It also builds the Glyphtown font.

A model is cut into flat layers. The layers become outlines in a COLRv1 variable font, and the font's axes turn and tilt them.

## Build

You need [Rust](https://rustup.rs). In this folder:

```bash
cargo build --release
```

The program is `target/release/glyphstack` (`glyphstack.exe` on Windows). Put it on your `PATH`, or type its full path in the commands below. Run the tests with `cargo test --release`.

## Commands

**`font`** makes a font straight from model files. It writes `MyFont.ttf`, `MyFont.woff2` and `MyFont.html`, a page to try the font.

```bash
glyphstack font fox.glb=🦊 cup.stl=☕ -o MyFont
```

**`add`** converts one model and stores it in `models/<name>/`.

```bash
glyphstack add fox.glb --char 🦊 --word fox --name fox --author "Jane Doe" --license CC0-1.0
```

**`check`** looks for missing fields, licences that are not accepted, words used twice and models that cannot be read.

```bash
glyphstack check models
```

**`build`** makes one font from every model in a folder. Words need `--letters`, a font that supplies ordinary letters.

```bash
glyphstack build models -o MyFont --letters SomeFont.ttf
```

**`town`** builds the Glyphtown font from `models/`. Run it in the root of this repository. It rewrites `fonts/`, `docs/fonts/` and the word list in `docs/index.html`.

```bash
glyphstack town
```

`glyphstack --help` lists all options. The most useful ones:

- `--layers N`: more layers are smoother and slower to draw. The default is 120, and 56 for `add`, which suits the city.
- `--yaw DEG`: turns the model so that its front faces the reader.
- `--up y` or `--up z`: for a model that comes out lying down.
- `--size X`: scales the glyph.

## Formats

Reads `glb`, `gltf`, `obj`, `stl`, `ply`, `off`, `3mf` and `vox`.

## Limits

- No `fbx` and no `dae`. Export to `glb` instead.
- No glTF files compressed with Draco, Meshopt or Basis Universal. Export without compression.
- Colour fonts with axes need a Chromium-type browser such as Chrome or Edge.
- Models have no animation, and each has at most 12 colours unless you set `--colors`.
