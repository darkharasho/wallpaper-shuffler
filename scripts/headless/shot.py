#!/usr/bin/python3 -I
"""Capture the whole virtual workspace through KWin ScreenShot2: shot.py <out.png>"""
import os
import sys

import dbus
from PIL import Image

RAW_MODES = {4: "BGRX", 5: "BGRA", 6: "BGRA", 16: "RGBX", 17: "RGBA", 18: "RGBA"}


def main():
    out = sys.argv[1]
    bus = dbus.SessionBus()
    obj = bus.get_object("org.kde.KWin", "/org/kde/KWin/ScreenShot2")
    iface = dbus.Interface(obj, "org.kde.KWin.ScreenShot2")
    r, w = os.pipe()
    res = iface.CaptureWorkspace({"native-resolution": True}, dbus.types.UnixFd(w))
    os.close(w)
    chunks = []
    with os.fdopen(r, "rb") as f:
        while True:
            c = f.read(1 << 20)
            if not c:
                break
            chunks.append(c)
    data = b"".join(chunks)
    width, height, stride = int(res["width"]), int(res["height"]), int(res["stride"])
    fmt = int(res["format"])
    mode = RAW_MODES.get(fmt)
    if mode is None:
        sys.exit(f"unsupported QImage format {fmt}")
    img = Image.frombuffer("RGBA", (width, height), data, "raw", mode, stride, 1)
    img.convert("RGB").save(out)


main()
