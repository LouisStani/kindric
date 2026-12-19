"""The clipboard of the test's screen as another program sees it: `set TEXT` holds TEXT until
stopped, `get` prints the text held. GTK through ctypes: the image has it for the app itself."""
from __future__ import annotations

import ctypes
import sys

gtk = ctypes.CDLL("libgtk-3.so.0")
gdk = ctypes.CDLL("libgdk-3.so.0")
gdk.gdk_atom_intern.restype = ctypes.c_void_p
gtk.gtk_clipboard_get.restype = ctypes.c_void_p
gtk.gtk_clipboard_get.argtypes = [ctypes.c_void_p]
gtk.gtk_clipboard_set_text.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
gtk.gtk_clipboard_wait_for_text.restype = ctypes.c_char_p
gtk.gtk_clipboard_wait_for_text.argtypes = [ctypes.c_void_p]

gtk.gtk_init(None, None)
clipboard = gtk.gtk_clipboard_get(gdk.gdk_atom_intern(b"CLIPBOARD", 0))
if sys.argv[1] == "set":
    gtk.gtk_clipboard_set_text(clipboard, sys.argv[2].encode(), -1)
    gtk.gtk_main()
else:
    sys.stdout.write((gtk.gtk_clipboard_wait_for_text(clipboard) or b"").decode())
