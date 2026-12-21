#!/usr/bin/python3 -I
"""Stand-in for plasmashell and the StatusNotifierWatcher on the private session bus."""
import os
import sys

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

OUT = os.environ.get("WS_OUT", "/tmp")
DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()


class PlasmaShell(dbus.service.Object):
    @dbus.service.method("org.kde.PlasmaShell", in_signature="s", out_signature="s")
    def evaluateScript(self, script):
        with open(os.path.join(OUT, "plasma-scripts.log"), "a") as f:
            f.write(script + "\n")
        return "2" if script.strip() == "print(desktops().length)" else ""


class Watcher(dbus.service.Object):
    items = []

    @dbus.service.method("org.kde.StatusNotifierWatcher", in_signature="s")
    def RegisterStatusNotifierItem(self, service):
        self.items.append(str(service))
        self.PropertiesChanged(
            "org.kde.StatusNotifierWatcher",
            {"RegisteredStatusNotifierItems": dbus.Array(self.items, signature="s")},
            [],
        )
        self.StatusNotifierItemRegistered(str(service))

    @dbus.service.method("org.kde.StatusNotifierWatcher", in_signature="s")
    def RegisterStatusNotifierHost(self, service):
        pass

    @dbus.service.signal("org.kde.StatusNotifierWatcher", signature="s")
    def StatusNotifierItemRegistered(self, service):
        pass

    @dbus.service.signal(dbus.PROPERTIES_IFACE, signature="sa{sv}as")
    def PropertiesChanged(self, iface, changed, invalidated):
        pass

    @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="ss", out_signature="v")
    def Get(self, iface, prop):
        return self.GetAll(iface)[prop]

    @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="s", out_signature="a{sv}")
    def GetAll(self, iface):
        return {
            "RegisteredStatusNotifierItems": dbus.Array(self.items, signature="s"),
            "IsStatusNotifierHostRegistered": dbus.Boolean(True),
            "ProtocolVersion": dbus.Int32(0),
        }


class Notifications(dbus.service.Object):
    """Records every Notify call (app, summary, body, icon) in $WS_OUT/notifications.log."""

    next_id = 1

    @dbus.service.method("org.freedesktop.Notifications", in_signature="susssasa{sv}i", out_signature="u")
    def Notify(self, app, replaces, icon, summary, body, actions, hints, timeout):
        with open(os.path.join(OUT, "notifications.log"), "a") as f:
            f.write("|".join([str(app), str(summary), str(body), str(icon)]) + "\n")
        Notifications.next_id += 1
        return dbus.UInt32(Notifications.next_id - 1)

    @dbus.service.method("org.freedesktop.Notifications", out_signature="as")
    def GetCapabilities(self):
        return ["body"]

    @dbus.service.method("org.freedesktop.Notifications", in_signature="u")
    def CloseNotification(self, nid):
        pass

    @dbus.service.method("org.freedesktop.Notifications", out_signature="ssss")
    def GetServerInformation(self):
        return ("fake-notifications", "ws", "1", "1.2")


names = [
    dbus.service.BusName("org.freedesktop.Notifications", bus),
    dbus.service.BusName("org.kde.plasmashell", bus),
    dbus.service.BusName("org.kde.StatusNotifierWatcher", bus),
]
PlasmaShell(bus, "/PlasmaShell")
Watcher(bus, "/StatusNotifierWatcher")
Notifications(bus, "/org/freedesktop/Notifications")
open(os.path.join(OUT, "fake-plasma.ready"), "w").close()
print("fake-plasma ready", flush=True)
GLib.MainLoop().run()
