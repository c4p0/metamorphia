# Run by NatronRenderer through smoke.sh: inverts a PNG with the plug-in and writes another.
import os

reader = app.createReader(os.environ["MM_IN"])
invert = app.createNode("io.github.c4p0.metamorphia.spike-invert")
if invert is None:
    raise SystemExit("the plug-in did not load")
invert.connectInput(0, reader)
writer = app.createWriter(os.environ["MM_OUT"])
writer.connectInput(0, invert)
app.render(writer, 1, 1)
