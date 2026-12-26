# Uses the plug-in in Natron's window as a user would. Needs Natron 2.6 and a display:
# MM_WORK=<folder with a.exr and b.exr> OFX_PLUGIN_PATH=<bundle folder> Natron --test tests/natron/gui.py
import os

import NatronGuiTest
from qtpy import QtWidgets

work = os.environ["MM_WORK"]
a = app.createReader(work + "/a.exr")
b = app.createReader(work + "/b.exr")
morph = app.createNode("io.github.c4p0.metamorphia")
morph.connectInput(0, a)
morph.connectInput(1, b)
a.setPosition(-150, -200)
b.setPosition(150, -200)
morph.setPosition(0, 0)
viewer = app.getNode("Viewer1") or app.createNode("fr.inria.built-in.Viewer")
viewer.connectInput(0, morph)
viewer.setPosition(0, 200)
assert NatronGuiTest.waitIdle()


def value(name):
    return tuple(round(morph.getParam(name).getValue(i), 2) for i in (0, 1))


def screenshot(name):
    assert NatronGuiTest.waitIdle()
    assert app.saveScreenshot(f"{work}/{name}.png")


# Open the settings.
x, y = morph.getPosition()
w, h = morph.getSize()
for kind in ("press", "release", "doubleclick", "release"):
    NatronGuiTest.penEvent("nodeGraph", kind, x + w / 2, y + h / 2)
assert NatronGuiTest.waitIdle()
NatronGuiTest.sendKey("Viewer1", "F")

# Type the number of points.
box = next(w for w in QtWidgets.QApplication.allWidgets() if w.objectName() == "points" and w.isVisible())
field = box.findChild(QtWidgets.QLineEdit)
field.setObjectName("pointsField")  # sendKey finds widgets by name
field.setText("3")
NatronGuiTest.sendKey("pointsField", "Return")
morph.getParam("shape").setValue(0.5)
screenshot("points")
print("MM points", morph.getParam("points").get(), *(f"{n} {value(n)}" for n in ("a1", "b1", "a2", "b2", "a4")))
assert morph.getParam("points").get() == 3
# New pairs start in the middle of both images, apart from each other.
assert value("a1") == (160.0, 90.0) and value("b1") == (150.0, 115.0), "a new pair isn't in the middle"
assert value("a2") != value("a1")
assert value("a4") == (0.0, 0.0)
assert morph.getParam("a3").getIsVisible() and not morph.getParam("a4").getIsVisible()

# Drag the handle of a point in the viewer, and undo it.
NatronGuiTest.drag("Viewer1", 160, 90, 200, 60)
assert NatronGuiTest.waitIdle()
print("MM dragged", value("a1"))
assert max(abs(p - q) for p, q in zip(value("a1"), (200, 60))) < 2
screenshot("dragged")
NatronGuiTest.sendKey("Viewer1", "Ctrl+Z")
assert NatronGuiTest.waitIdle()
print("MM undone", value("a1"))
assert value("a1") == (160.0, 90.0)

# Only B's points.
show = morph.getParam("showPoints")
show.set("B")
assert NatronGuiTest.waitIdle()
assert morph.getParam("b1").getIsVisible() and not morph.getParam("a1").getIsVisible()
screenshot("only-b")
print("MM PASS")
