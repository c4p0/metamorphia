# Demo

`demo.webp` (for the project's README) and `demo.mp4` show the desktop app, driven by
`apps/metamorphia/tests/demo.rs`, and then the frames of the command-line renderer. The pointer and
the pace are scripted; the pictures are what the app shows. `./make.sh` makes both files again; it needs a
GPU and ffmpeg.

`social.jpg` is the repository's social preview; `social.py` makes it. GitHub only takes it by hand, in
Settings, General, Social preview.

Open the project with `cargo run --release -p metamorphia -- docs/demo/cat-lion.mmph.json`.

| File | Photo | Author | Terms |
|---|---|---|---|
| `cat.jpg` | [Black and white cat face frontal](https://www.flickr.com/photos/96780967@N06/27000753557) | Emma_Alfa_London | [Public Domain Mark 1.0](https://creativecommons.org/publicdomain/mark/1.0/) |
| `lion.jpg` | [Lion](https://www.flickr.com/photos/mathiasappel/51647902253/) | Mathias Appel | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) |

Both were resized to 750 x 1000; the lion was cropped too. Checked on 2026-12-25.
