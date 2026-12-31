# DriveCraft app icon

`app-icon.svg` is an engraved **pelican** on a full-bleed DriveCraft lilac field, in the framing of the Crafting Apps icons. A pelican carries its food in the pouch under its bill, as DriveCraft carries files between a computer and the cloud.

## Palette

Exactly three colours:

| Colour | Hex | Use |
|---|---|---|
| Ink | `#0b0b0c` | Line work and contours |
| Paper | `#efe9dc` | The pelican |
| DriveCraft lilac | `#9D90FA` | The field (the light end of the old icon gradient) |

FilmCraft (`#8B5CF6`), LoopCraft (`#8A4DEA`), and the community app NoteCraft (`#8849CA`) also have a violet field. The DriveCraft lilac is bluer and lighter, so the icons are different in a row.

## Geometry

A 1024-unit canvas. The tile is 864 units at 80, 80, with `rx` 189: this is the 512-unit Crafting Apps tile with `rx=112`, on the macOS icon grid. macOS uses the file with this margin. Windows, Linux, the website, and the ArtCraft Launcher use the tile without the margin, as the Crafting Apps do: `art::app_icon_tile` gives the same file with the view box on the tile.

## Provenance

1. The image model Nano Banana Pro (through NanoGPT) made the picture. The prompt gave three Crafting Apps icons as a style reference: FontCraft, LoopCraft, and PdfCraft (MIT OR Apache-2.0). No part of them is in the picture.
2. ImageMagick keyed the picture to the three colours: the field where blue minus red is more than 0.18, the ink where the luminance is less than 0.4, the paper everywhere else.
3. VectorCraft traced it (`vectorcraft-cli run`, `imageTrace.makeAndExpand`: mode `color`, palette `limited`, 3 colours, paths 85, corners 50, noise 2, method `overlapping`) and exported an SVG with 1 decimal.
4. The tile clip and the transform make the art fit the tile.

The art is MIT OR Apache-2.0, like the rest of DriveCraft.

## Update the other files

After a change to `app-icon.svg`:

```
cargo test -p drivecraft app_icon -- --include-ignored
iconutil -c icns target/DriveCraft.iconset -o crates/app/assets/DriveCraft.icns
T=target/DriveCraft-tile
magick $T/16.png $T/32.png $T/48.png $T/64.png $T/128.png $T/256.png crates/app/assets/DriveCraft.ico
for s in 64 128 256 512; do cp $T/$s.png packaging/linux/icons/hicolor/${s}x${s}/apps/io.github.fballiano.drivecraft.png; done
cp $T/256.png docs/icon.png
```

`app_icon_set` writes the macOS icon set (with the margin), and `app_icon_tiles` writes the full tile in `target/DriveCraft-tile`. Then run `scripts/store-screenshots.sh`, `scripts/demo-animation.sh`, and `scripts/social-preview.sh`: the sidebar of the app shows the icon. The ArtCraft Launcher catalog (`storytold/craft-launcher-assets`) has a copy of the 128 px Linux icon: send the new file there too.

The tray icons are the Lucide clouds in `icons/`. They do not change with the app icon.
