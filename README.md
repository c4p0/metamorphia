# MetaMorphia

Point-driven image morphing in Rust: mark matching features in two images and render the
in-between frames. Early development: a desktop app, a command-line renderer and an OpenFX plug-in.

![A cat turns into a lion: points are marked on both photos in the app, then the Shape slider moves](docs/demo/demo.webp)

[The same demo as a sharper MP4](docs/demo/demo.mp4). [Sources and how to make it again](docs/demo/README.md).

```sh
cargo run --release -p metamorphia                 # or: ... -- a.png b.png
```

Click on either image to add a pair of points, drag the points onto matching features, and move the
Shape slider. Right-click removes a point, the arrow keys nudge the selected one, the wheel zooms
and dragging the background pans. File ▸ Export Sequence writes the frames.

From the command line:

```sh
cargo run --release -p metamorphia-cli -- render a.png b.png --points points.mmph.json --frames 25 --out out
```

A points file, in pixels from the top left of each image:

```json
{
  "schema_version": 1,
  "spec": { "pairs": [{ "id": 0, "a": [210, 190], "b": [330, 220] }] }
}
```

- `apps/metamorphia`: the desktop app. `apps/metamorphia-cli`: the command-line renderer.
- `crates/metamorphia-core`: control points, thin-plate-spline warp, blend.
- `crates/metamorphia-gpu`: the same render on the GPU, for previews.
- `crates/metamorphia-io`: PNG, JPEG, TIFF and EXR files, project files.
- `crates/metamorphia-ofx`: the OpenFX plug-in, tried in Natron 2.5.0 and 2.6, Nuke 17.0 and
  DaVinci Resolve Studio 21.1 (see below).
- `docs/adr`: design decisions. `docs/rendimiento.md`: benchmark results.

## OpenFX plug-in

```sh
cargo xtask bundle-ofx ~/OFX                          # Linux x86-64
OFX_PLUGIN_PATH=~/OFX <Natron folder>/Natron
```

Connect the images to A and B, raise Points, drag the handles in the viewer and animate Shape. Or
choose a project file of the desktop app and press Import. Up to 32 pairs can be edited and
animated; an imported project may have more.

Natron draws the handles itself; in hosts that don't, such as Nuke and Resolve, the plug-in does:
orange for A, blue for B. Where the two lie on top of each other, the first drag moves A's.

Known limit: Natron 2.5 can't undo the dragging of a handle, of this or any other plug-in that lets
Natron draw them. Natron 2.6 can.

`tests/natron/smoke.sh <Natron folder>` compares Natron's frames with the command line's.
`tests/nuke/smoke.sh <Nuke executable>` does the same in Nuke, with your licence.
`tests/natron/gui.py` tries the handles in Natron 2.6's window.

## Licence

Copyright (C) 2026 c4p0

MetaMorphia is free software: you can redistribute it and/or modify it under the terms of the GNU Affero
General Public License as published by the Free Software Foundation, either version 3 of the License,
or (at your option) any later version. It comes without any warranty. See [LICENSE](LICENSE).

Not covered by it: the OpenFX headers in `crates/metamorphia-ofx/openfx-1.5.1` (BSD 3-Clause, see their
`LICENSE.md`) and the photos in `docs/demo` (public domain, see [their sources](docs/demo/README.md)).
