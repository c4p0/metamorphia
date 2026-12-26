#!/bin/sh
# Makes demo.mp4 and demo.webp from the images and points in this folder. Needs a GPU and ffmpeg.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$here/../..
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$root"

# The interface at work.
MM_DEMO_OUT="$work/interface.mkv" cargo test --release -q -p metamorphia --test demo -- --ignored
# The result: there and back, with a rest at each end.
cargo run --release -q -p metamorphia-cli -- render "$here/cat.jpg" "$here/lion.jpg" \
  --points "$here/cat-lion.mmph.json" --frames 61 --out "$work/frames" >/dev/null
ffmpeg -y -loglevel error -framerate 30 -i "$work/frames/frame.%04d.png" -filter_complex "
  [0]scale=-2:660,format=yuv444p,split[a][b]; [b]reverse[r];
  [a]tpad=start_duration=0.4:stop_duration=0.5:start_mode=clone:stop_mode=clone[f];
  [r]tpad=stop_duration=0.5:stop_mode=clone[g];
  [f][g]concat,pad=1180:660:(ow-iw)/2:0:0x1b1b1b" -c:v ffv1 "$work/result.mkv"
ffmpeg -y -loglevel error -i "$work/interface.mkv" -i "$work/result.mkv" -filter_complex "
  [0]format=yuv444p[a]; [1]format=yuv444p[b]; [a][b]concat" -c:v ffv1 "$work/all.mkv"

ffmpeg -y -loglevel error -i "$work/all.mkv" -c:v libx264 -preset slow -crf 23 -pix_fmt yuv420p \
  -movflags +faststart "$here/demo.mp4"
# GitHub plays animated images in a README, but not a video file of the repository.
# Below quality 85 the encoder leaves visible blocks in the backgrounds.
ffmpeg -y -loglevel error -i "$work/all.mkv" -vf "fps=10,scale=760:-2:flags=lanczos" \
  -c:v libwebp_anim -quality 85 -compression_level 6 -loop 0 "$here/demo.webp"
ls -l "$here"
