#!/bin/sh
# The same as ../natron/smoke.sh, in Nuke and with its licence.
# Usage: tests/nuke/smoke.sh <Nuke executable>. Needs python3 with OpenCV and numpy.
set -eu
nuke=$1
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(cd "$root" && cargo xtask bundle-ofx "$work/ofx" && cargo build --release -q -p metamorphia-cli)
target=${CARGO_TARGET_DIR:-$root/target}
export MM_WORK="$work" OPENCV_IO_ENABLE_OPENEXR=1

python3 "$root/tests/natron/check.py" prepare
"$target/release/metamorphia-cli" render "$work/a.exr" "$work/b.exr" --points "$work/points.mmph.json" \
  --frames 5 --format exr --out "$work/cli" >/dev/null 2>&1

# Nuke keeps its settings, plug-in cache and scripts in the home folder: use another one.
mkdir "$work/home" "$work/temp"
run() { HOME="$work/home" NUKE_TEMP_DIR="$work/temp" NUKE_PATH= OFX_PLUGIN_PATH="$work/ofx" timeout 100 "$nuke" "$@" </dev/null; }

run -t "$root/tests/nuke/build.py" >"$work/build.log" 2>&1 || true
grep -o 'MM points.*' "$work/build.log" || true
[ -f "$work/saved.nk" ] || { tail -40 "$work/build.log"; echo "FAIL: the script wasn't saved"; exit 1; }
run -X Out -F 1-5 "$work/saved.nk" >"$work/render.log" 2>&1 || true
python3 "$root/tests/natron/check.py" compare || { tail -40 "$work/render.log"; echo FAIL; exit 1; }
echo PASS
