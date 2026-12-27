"""LinStitch application entrypoint."""

import sys
import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk

from .window import LinStitchWindow


def main(argv=None) -> int:
    argv = list(sys.argv[1:] if argv is None else argv)
    win = LinStitchWindow(initial_files=argv)
    win.show_all()
    Gtk.main()
    return 0
