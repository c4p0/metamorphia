# MetaMorphia

Point-driven image morphing in Rust: mark matching features in two images and render the
in-between frames. Early development: a desktop app, a command-line renderer and an OpenFX loading test.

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
- `crates/metamorphia-ofx`: OpenFX plug-in. Build its bundle with `cargo xtask bundle-ofx` and test
  it in a real host with `tests/natron/smoke.sh <Natron folder>`.
- `docs/adr`: design decisions. `docs/rendimiento.md`: benchmark results.

The licence is not decided yet: all rights reserved for now.
