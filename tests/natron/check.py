"""Makes the inputs of the smoke.sh for Natron and for Nuke, and compares their results."""
import json
import os
import sys

import cv2
import numpy as np

work = os.environ["MM_WORK"] + "/"
A, B = (320, 180), (300, 230)


def picture(size, phase):
    """Premultiplied BGRA with detail, highlights above 1 and a transparent part."""
    x, y = np.meshgrid(np.arange(size[0]), np.arange(size[1]))
    alpha = np.where((x + y) % 97 < 12, 0.5, 1.0)
    waves = [2 * alpha * (0.5 + 0.5 * np.sin(x * fx + y * fy + phase)) for fx, fy in ((0.1, 0.03), (0.04, 0.12), (0.2, 0.1))]
    return np.dstack([*waves, alpha]).astype(np.float32)


def prepare():
    cv2.imwrite(work + "a.exr", picture(A, 0))
    cv2.imwrite(work + "b.exr", picture(B, 2))
    # 40 pairs: more than the plug-in's 32 editable ones.
    pairs = []
    for i in range(40):
        u, v = (i % 8 + 0.5) / 8, (i // 8 + 0.5) / 5
        a = [u * A[0], v * A[1]]
        b = [u * B[0] + 7 * np.sin(i * 2.4), v * B[1] + 7 * np.cos(i * 2.4)]
        pairs.append({"id": i, "a": a, "b": b})
    with open(work + "points.mmph.json", "w") as f:
        json.dump({"schema_version": 1, "spec": {"pairs": pairs, "lambda": 0.01, "fit": "fit", "edge": "transparent"}}, f)


def compare():
    good = True
    for frame in range(1, 6):
        cli = cv2.imread(work + f"cli/frame.{frame:04}.exr", cv2.IMREAD_UNCHANGED)
        ofx = cv2.imread(work + f"host.{frame:04}.exr", cv2.IMREAD_UNCHANGED)
        if cli is None or ofx is None:
            sys.exit(f"frame {frame} is missing")
        if ofx.shape[2] != 4:
            sys.exit(f"frame {frame} has no alpha")
        # The writer may use the project's size; the image sits at the bottom left.
        ofx = ofx[-A[1]:, :A[0]]
        worst = np.abs(cli - ofx).max()
        same = worst < 2e-3  # a half-float step just below 2 is 1e-3
        good &= same != (frame == 2)
        print(f"frame {frame}: largest difference {worst:.6f}" + (" (one point moved)" if frame == 2 else ""))
    if not good:
        sys.exit("the frames aren't as expected")


prepare() if sys.argv[1] == "prepare" else compare()
