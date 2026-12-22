# Contributing a model

Add one JSON file to `models/` and run `python tools/build_glyphtown.py`. Open `docs/index.html` in Chrome and type one of your words to check it.

## File format

| Field | Meaning |
| --- | --- |
| `name` | Unique name of the tile. |
| `words` | English words that produce the tile. Case does not matter. |
| `chars` | Chinese characters or words that produce the tile. |
| `ground` | `"land"` for grass, `"town"` for paving. |
| `footprint` | `[width, depth]` of the shadow on the ground. Optional. |
| `colors` | Extra named colours as hex, for example `{ "brick": "#b5523b" }`. The night colour is derived for you. |
| `parts` | The solids that make up the model. |
| `author`, `license` | Shown in credits. Please use CC0 or CC BY. |

## Coordinates

A tile is 1000 by 1000 units. `at` is `[x, y, z]` measured from the centre of the building plot: `x` runs along the line of text, `y` away from the road, `z` up. Keep parts within about ±300 in `x` and `y`. One floor is 46 units high.

## Parts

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

## Limits

Parts are sorted back to front by their centre, so a part should not pass through another. Curved or organic shapes need a mesh importer, which does not exist yet.
