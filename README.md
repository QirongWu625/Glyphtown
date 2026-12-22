<p align="center"><img src="media/hero.gif" alt="Glyphtown, a typeface whose letters are 3D buildings. Four lines of text set as a town that turns from night to day." width="820"></p>

<p align="center">
<a href="#try-it">Try it</a> ·
<a href="#how-it-differs-from-sprite-stacking">vs. sprite stacking</a> ·
<a href="#vocabulary">Vocabulary</a> ·
<a href="#add-your-own-model">Add a model</a> ·
<a href="#how-it-works">How it works</a>
</p>

<p align="center"><a href="https://qirongwu625.github.io/Glyphtown/"><b>Live demo</b></a> (Chrome or Edge)</p>

**Glyphtown** is a colour variable font with 3D models in its glyphs. Letters are buildings, words such as `river`, `castle` or `tower40` are landmarks, and neighbouring characters join into one town that turns as a single piece. There is no canvas, no WebGL and no image. The page holds text.

<p align="center"><img src="media/typing.gif" alt="Text typed on the left sets as a town on the right. The letters r, i, v, e, r are five buildings until the word is complete, then they become a river." width="820"><br>
<sub>Watch <code>r i v e r</code>: five buildings, then one river when the word is complete. That is a ligature.</sub></p>

<p align="center"><img src="media/axes.png" alt="Specimen of the four controls: YAWW rotates, TILT raises the camera, GROW raises the buildings, and the palette goes from day to night." width="820"></p>

## Try it

Open the [live demo](https://qirongwu625.github.io/Glyphtown/) in Chrome or Edge and type your own text. You can also open `docs/index.html` from a copy of this repository, or use the font on any page:

```html
<style>
  @font-face { font-family: Glyphtown; src: url(fonts/Glyphtown.woff2); }
  .town { font: 96px/1 Glyphtown; font-variation-settings: "YAWW" -35, "TILT" 32; }
</style>
<p class="town">river bridge sea</p>
```

That is the whole integration for one line of text. Rotation is the `YAWW` axis, the camera angle is `TILT`, `GROW` raises the buildings from the ground and `TIME` moves the traffic.

## How it differs from sprite stacking

Glyphtown started from [sprite stacking](https://github.com/danielwh2/ply2d): slice a model, draw the slices with an offset. Engines such as ply2d do that with a renderer on a 2D canvas. Glyphtown moves the model into the font and lets the browser's text engine draw it.

| | Sprite stacking (ply2d and others) | Glyphtown |
| --- | --- | --- |
| A model is | a PNG strip of slices | a character in a font |
| Drawn by | a JavaScript renderer on a canvas | the browser's text engine |
| Code needed to show one | a render loop | one CSS rule |
| Rotation | redraw every frame in script | a variable-font axis, animatable in CSS |
| Edges | pixels | vector outlines, sharp at any size |
| Neighbouring models | independent sprites | joined by the font: water connects, lines turn as one |
| Content is chosen by | the program | the text itself: `tower40`, `river`, 山 |
| Day and night | a second set of sprites | a second palette in the same file |
| Runs in | any browser, plus Godot, Unity, Phaser | Chrome and other Chromium browsers |
| Best at | games, many moving sprites | text-driven scenes on web pages |

Glyphtown is not a game engine and does not replace one. If you need hundreds of moving objects or Safari, use sprite stacking.

## Vocabulary

| You type | You get |
| --- | --- |
| `a` … `z` | a building, 2 floors for A up to 52 for Z |
| `tower`, `tower40` | a landmark, or a tower with that many floors (1 to 99) |
| `river` `sea` `lake` `bridge` `island` | water that joins with the water next to it |
| `mountain` `volcano` `forest` `beach` `sun` `moon` `cloud` | landscape |
| `castle` `church` `lighthouse` `pagoda` `monument` `wheel` `windmill` | landmarks |
| `house` `farm` `shop` `school` `hospital` `museum` `station` `factory` `stadium` `circus` `hotel` | town tiles |
| `avocado` `fish` `radio` `boombox` `streetlamp` `lantern` | models converted from 3D files |
| any Chinese character | a building of its own, 4 to 40 floors |
| 山 河 海 桥 岛 日 月 云 塔 城 田, 灯塔 火山 教堂 车站, 牛油果 鱼 收音机 路灯 … | drawn as themselves |

## Add your own model

A model is a JSON file of simple solids, or a 3D file that the generator converts. No code changes are needed. There is no prebuilt download yet, so install [Rust](https://rustup.rs) and build the tool in the root of this repository:

```bash
cargo install --path generator
```

To convert a `glb`, `gltf`, `obj`, `stl`, `ply`, `off`, `3mf` or `vox` file:

```bash
glyphstack add model.glb --char X --word name --author NAME --license CC0-1.0
```

To describe a model yourself, put one JSON file in `models/`:

```json
{
  "name": "water tower",
  "words": ["watertower", "tank"],
  "chars": ["水塔"],
  "ground": "land",
  "author": "NAME",
  "license": "CC0-1.0",
  "parts": [
    { "type": "cylinder", "at": [0, 0, 330], "radius": 160, "height": 190, "color": "white" },
    { "type": "cone",     "at": [0, 0, 520], "radius": 172, "height": 90,  "color": "red" }
  ]
}
```

Then check the models and rebuild the font:

```bash
glyphstack check
glyphstack town
```

The build adds the tile to the font, registers its words, and updates the demo page. See [CONTRIBUTING.md](CONTRIBUTING.md) for the part types and the coordinate system, and [generator/README.md](generator/README.md) for all commands.

## How it works

1. **Faces are glyphs.** Every wall, roof and ground plane is an ordinary outline. A COLRv1 paint graph places it with a transform whose values vary along the `YAWW` and `TILT` axes, which gives an orthographic 3D view.
2. **Characters chain in space.** Each tile has cursive attachment anchors in GPOS that also vary with the axes, so the next character lands where the next tile belongs, at any angle.
3. **Text picks the content.** Ligatures turn `tower40` into one tile. Contextual alternates give water tiles a bank only where the water ends.
4. **Paint order follows the camera.** Each tile has four variants, one per quarter turn, swapped by a feature variation so near faces are painted last.
5. **Night is a palette.** CPAL holds two palettes and CSS `font-palette` mixes them.

The page script does three things: it positions each line, passes the angle to the font, and reverses a line when the camera is behind it.

## Limits

- Chromium only for now. Safari has no COLRv1 support, and other engines draw the tiles apart.
- A font only knows the characters on the same line, so lines are placed by script.
- Text that mixes Chinese, Latin and emoji in one line breaks into steps unless the page splits the line where the scripts meet and positions the pieces, as `docs/index.html` does.
- Every frame re-shapes the text. Scenes above about 60 tiles get slow.

## Credits

- Sprite stacking as popularised by [ply2d](https://github.com/danielwh2/ply2d) by Daniel White and the community before it.

## License

The fonts in `fonts/` and `docs/fonts/` are licensed under the [SIL Open Font License 1.1](OFL.txt). The generator in `generator/` and the demo page are under the [MIT License](LICENSE). Models in `models/` are CC0 or CC BY, as stated in [CONTRIBUTING.md](CONTRIBUTING.md).
