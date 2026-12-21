#!/usr/bin/python3 -I
"""Reads/drives the first registered StatusNotifierItem on the private session bus.

  sni.py layout            one line per dbusmenu entry: label|type|toggle-type|toggle-state|enabled
  sni.py event <label>     send a dbusmenu `clicked` event to the entry with that label
  sni.py activate          StatusNotifierItem.Activate(0, 0)
  sni.py props             Id, Title, ToolTip title, icon pixmap sizes, Category, Status
"""
import sys

import dbus

bus = dbus.SessionBus()
watcher = bus.get_object("org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher")
items = watcher.Get(
    "org.kde.StatusNotifierWatcher", "RegisteredStatusNotifierItems",
    dbus_interface=dbus.PROPERTIES_IFACE,
)
if not items:
    print("no item registered", file=sys.stderr)
    sys.exit(3)
raw = str(items[0])
svc, _, path = raw.partition("/")
path = "/" + path if path else "/StatusNotifierItem"
item = bus.get_object(svc, path)
prop = lambda name: item.Get("org.kde.StatusNotifierItem", name, dbus_interface=dbus.PROPERTIES_IFACE)


def menu():
    return bus.get_object(svc, str(prop("Menu")))


def walk(node, out):
    nid, props, kids = node
    out.append((int(nid), {str(k): v for k, v in props.items()}))
    for k in kids:
        walk(k, out)


def entries():
    m = menu()
    try:
        m.AboutToShow(0, dbus_interface="com.canonical.dbusmenu")
    except dbus.DBusException:
        pass  # Chromium rejects it
    _, root = m.GetLayout(0, -1, dbus.Array([], signature="s"), dbus_interface="com.canonical.dbusmenu")
    out = []
    walk(root, out)
    return [e for e in out if e[0] != 0]


cmd = sys.argv[1]
if cmd == "layout":
    for _, p in entries():
        print("|".join([
            str(p.get("label", "")), str(p.get("type", "standard")),
            str(p.get("toggle-type", "")), str(p.get("toggle-state", "")),
            str(bool(p.get("enabled", True))),
        ]))
elif cmd == "event":
    for nid, p in entries():
        if str(p.get("label", "")) == sys.argv[2]:
            menu().Event(nid, "clicked", dbus.String("", variant_level=1), dbus.UInt32(0),
                         dbus_interface="com.canonical.dbusmenu")
            break
    else:
        print("no such entry", file=sys.stderr)
        sys.exit(4)
elif cmd == "activate":
    item.Activate(0, 0, dbus_interface="org.kde.StatusNotifierItem")
elif cmd == "props":
    tip = prop("ToolTip")
    print("Id", prop("Id"))
    print("Title", prop("Title"))
    print("Category", prop("Category"), "Status", prop("Status"))
    print("ToolTip title", tip[2])
    print("IconPixmap sizes", [(int(w), int(h)) for w, h, _ in prop("IconPixmap")])
