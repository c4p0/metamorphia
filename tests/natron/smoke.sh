#!/bin/sh
# Imports a project in a real Natron, animates it, saves it, reopens it in a second process,
# renders it, and compares the frames with those of the command-line renderer.
# Usage: tests/natron/smoke.sh <folder with NatronRenderer>. Needs python3 with OpenCV and numpy.
set -eu
natron=$(cd "$1" && pwd)
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(cd "$root" && cargo xtask bundle-ofx "$work/ofx" && cargo build --release -q -p metamorphia-cli)
target=${CARGO_TARGET_DIR:-$root/target}
export MM_WORK="$work" OPENCV_IO_ENABLE_OPENEXR=1

python3 "$root/tests/natron/check.py" prepare
"$target/release/metamorphia-cli" render "$work/a.exr" "$work/b.exr" --points "$work/points.mmph.json" \
  --frames 5 --format exr --out "$work/cli" >/dev/null 2>&1

# Natron keeps its settings and caches in the home folder: use another one.
mkdir "$work/home"
run() { HOME="$work/home" OFX_PLUGIN_PATH="$work/ofx" timeout 100 "$natron/NatronRenderer" "$@" </dev/null; }

# The exit code is no use: Natron 2.5.0 crashes on exit after any script. The results decide.
run -t "$root/tests/natron/build.py" >"$work/build.log" 2>&1 || true
grep '^MM ' "$work/build.log" || true
[ -f "$work/saved.ntp" ] || { tail -40 "$work/build.log"; echo "FAIL: the project wasn't saved"; exit 1; }
run -w Out 1-5 "$work/saved.ntp" >"$work/render.log" 2>&1 || true
python3 "$root/tests/natron/check.py" compare || { tail -40 "$work/render.log"; echo FAIL; exit 1; }
echo PASS
