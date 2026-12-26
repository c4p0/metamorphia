# Run by NatronRenderer through smoke.sh: builds the project and saves it.
import os
import NatronEngine

work = os.environ["MM_WORK"]
a = app.createReader(work + "/a.exr")
b = app.createReader(work + "/b.exr")
morph = app.createNode("io.github.c4p0.metamorphia")
if morph is None:
    raise SystemExit("the plug-in did not load")
morph.connectInput(0, a)
morph.connectInput(1, b)
morph.getParam("projectFile").setValue(work + "/points.mmph.json")
morph.getParam("import").trigger()
last = morph.getParam("a32")
print("MM points %d, a32 (%.1f, %.1f), extra %d characters" % (
    morph.getParam("points").get(), last.getValue(0), last.getValue(1), len(morph.getParam("extraPoints").get())))

linear = NatronEngine.Natron.KeyframeTypeEnum.eKeyframeTypeLinear
shape = morph.getParam("shape")
for frame, value in ((1, 0.0), (5, 1.0)):
    shape.setValueAtTime(value, frame)
    shape.setInterpolationAtTime(frame, linear)
# One point is out of place until frame 3, so only frame 2 may differ from the command line.
point = morph.getParam("a1")
right = point.getValue(0)
for frame, value in ((1, right + 60), (3, right)):
    point.setValueAtTime(value, frame, 0)
    point.setInterpolationAtTime(frame, linear, 0)

out = app.createWriter(work + "/natron.####.exr")
out.setScriptName("Out")
out.connectInput(0, morph)
app.saveProjectAs(work + "/saved.ntp")
