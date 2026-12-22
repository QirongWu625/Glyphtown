# Contributing a model

There are two ways: convert a 3D model file, or describe simple solids in JSON. Both need the `glyphstack` tool. Install [Rust](https://rustup.rs), then build the tool in the root of this repository:

```bash
cargo install --path generator
```

## Convert a 3D model

1. Add the model. Use your own work, or a model whose licence allows it.

   ```bash
   glyphstack add model.glb --char X --word name --author NAME --license CC0-1.0
   ```

   `--char` takes a character, an emoji or a Chinese word, and `--word` an English word. You can repeat both. Add `--credit URL` if the model comes from a web page. If the front points the wrong way, delete the new folder in `models/` and add the model again with `--yaw 90`, `180` or `270`.

2. Check it, build the font, and look at the result:

   ```bash
   glyphstack check
   glyphstack town
   ```

   Open `docs/index.html` in Chrome and type your word.

3. Send a pull request with the new folder in `models/` and the changed files in `fonts/` and `docs/`.

The tool reads `glb`, `gltf`, `obj`, `stl`, `ply`, `off`, `3mf` and `vox`. See [generator/README.md](generator/README.md) for all commands and limits.

## Describe solids in JSON

Add one JSON file to `models/`, then continue with step 2 above.

### File format

| Field | Meaning |
| --- | --- |
| `name` | Unique name of the tile. |
| `words` | English words that produce the tile. Case does not matter. |
| `chars` | Chinese characters or words that produce the tile. |
| `ground` | `"land"` for grass, `"town"` for paving. |
| `footprint` | `[width, depth]` of the shadow on the ground. Optional. |
| `colors` | Extra named colours as hex, for example `{ "brick": "#b5523b" }`. The night colour is derived for you. |
| `parts` | The solids that make up the model. |
| `author`, `license` | Both are required. Please use `CC0-1.0` or `CC-BY-4.0`. |

### Coordinates

A tile is 1000 by 1000 units. `at` is `[x, y, z]` measured from the centre of the building plot: `x` runs along the line of text, `y` away from the road, `z` up. Keep parts within about ±300 in `x` and `y`. One floor is 46 units high.

### Parts

| `type` | Fields |
| --- | --- |
| `box` | `size: [w, d, h]`, `color`, optional `top` colour, optional `windows: [columns, floors]` |
| `cylinder` | `radius`, `height`, `color` |
| `cone` | `radius`, `height`, `color`, optional `top_radius`, optional `cap` colour |
| `sphere` | `radius`, `color`, optional `shade`, optional `glow: true` |
| `house` | `size: [w, d, h]`, `color`, `roof` colour, optional `roof_height` |
| `tree` | `scale`, `kind: "pine"` or `"round"` |
| `pole` | `height`, `color`, optional `flag` colour |

Built-in colours: `white grey dark rock brown red coral mustard gold cream pink plum blue teal pine leaf grass sand water foam snow`.

### Limits

Parts are sorted back to front by their centre, so a part should not pass through another. For curved or organic shapes, convert a 3D model instead.
