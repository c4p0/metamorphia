# Run by Nuke through smoke.sh: builds the script and saves it.
import os

import nuke

work = os.environ["MM_WORK"]
a = nuke.nodes.Read(file=work + "/a.exr", raw=True)
b = nuke.nodes.Read(file=work + "/b.exr", raw=True)
morph = nuke.createNode("OFXio.github.c4p0.metamorphia_v0", inpanel=False)
morph.setInput(0, a)
morph.setInput(1, b)
morph["projectFile"].setValue(work + "/points.mmph.json")
morph["import"].execute()
print("MM points %d, a32 %s, extra %d characters" % (
    morph["points"].value(), morph["a32"].value(), len(morph["extraPoints"].value())))


def animate(knob, keys, index=0):
    knob.setAnimated(index)
    curve = knob.animation(index)
    curve.clear()
    curve.addKey([nuke.AnimationKey(frame, value) for frame, value in keys])
    curve.changeInterpolation(curve.keys(), nuke.LINEAR)


animate(morph["shape"], ((1, 0.0), (5, 1.0)))
# One point is out of place until frame 3, so only frame 2 may differ from the command line.
right = morph["a1"].value(0)
animate(morph["a1"], ((1, right + 60), (3, right)))

nuke.nodes.Write(name="Out", file=work + "/host.####.exr", file_type="exr", datatype="32 bit float",
                 channels="rgba", raw=True, inputs=[morph])
nuke.scriptSaveAs(work + "/saved.nk")
