#!/bin/sh
# Renders the plug-in in a real Natron and checks the pixels.
# Usage: tests/natron/smoke.sh <folder with NatronRenderer>. Needs python3 with Pillow and numpy.
set -eu
natron=$1
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(cd "$root" && cargo xtask bundle-ofx "$work/ofx")
export OFX_PLUGIN_PATH="$work/ofx" MM_IN="$work/in.png" MM_OUT="$work/out.png"

python3 - <<'PY'
import os
from PIL import Image
im = Image.new("RGB", (320, 180))
im.putdata([(x * 255 // 319, y * 255 // 179, (x * 7 + y * 3) % 256) for y in range(180) for x in range(320)])
im.save(os.environ["MM_IN"])
PY

# The exit code is no use: Natron 2.5.0 crashes on exit after any script. The pixels decide.
timeout 100 "$natron/NatronRenderer" -t "$root/tests/natron/smoke.py" </dev/null >"$work/log" 2>&1 || true
[ -f "$MM_OUT" ] || { tail -40 "$work/log"; echo "FAIL: nothing was rendered"; exit 1; }

python3 - <<'PY'
import os
import numpy as np
from PIL import Image
load = lambda p: np.asarray(Image.open(p).convert("RGB")) / 255.0
decode = lambda v: np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)
encode = lambda v: np.where(v <= 0.0031308, v * 12.92, 1.055 * np.maximum(v, 0) ** (1 / 2.4) - 0.055)
source = load(os.environ["MM_IN"])
# The writer uses the project's size; the image sits at the bottom left.
output = load(os.environ["MM_OUT"])[-180:, :320]
worst = np.abs(output - encode(1 - decode(source))).max() * 255
print(f"largest difference: {worst:.2f} of 255")
raise SystemExit("FAIL" if worst > 1.5 else 0)
PY
echo PASS
