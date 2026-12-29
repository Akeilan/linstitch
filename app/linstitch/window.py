"""Main GTK3 window for LinStitch Essentials embroidery studio."""

import os
import time
from typing import List, Optional, Tuple

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, GLib, Gtk

from . import VERSION
from .canvas import HoopCanvas
from .core import CMD_COLOR_CHANGE, CMD_STITCH, PatternHandle, StitchParams, Thread
from .digitize_ui import DigitizeDialog, params_to_dict, rebuild_layer_pattern
from .hoops import DEFAULT_HOOP_ID, HOOPS, hoop_by_id
from .project import STITCH_TYPE_LABELS, STITCH_TYPES, DesignLayer, load_project, save_project

EMBROIDERY_EXTS = ("*.dst", "*.pes", "*.pec", "*.jef", "*.exp", "*.vp3", "*.DST", "*.PES", "*.JEF", "*.EXP", "*.VP3")

DARK_CSS = b"""
window, .studio-bg {
    background-color: #1c1f24;
    color: #e4e7ec;
}
.panel-box {
    background-color: #23272e;
    border-color: #323842;
}
.card {
    background-color: #282d36;
    border: 1px solid #353b45;
    border-radius: 6px;
    padding: 8px;
}
list, list row {
    background-color: #1e2228;
    color: #e4e7ec;
}
list row:selected {
    background-color: #275852;
    color: #f4f7f6;
}
button, combobox button {
    background-image: none;
    background-color: #303640;
    color: #e6ebf2;
    border: 1px solid #414856;
    border-radius: 4px;
    padding: 4px 8px;
}
button:hover, combobox button:hover {
    background-color: #3a414d;
}
button:checked {
    background-color: #256f63;
    border-color: #3ab39c;
    color: #ffffff;
}
button.sim-cta {
    background-color: #256f63;
    border-color: #3ab39c;
    color: #f4fbf9;
    font-weight: bold;
}
button.sim-cta:hover {
    background-color: #2e8779;
}
entry, spinbutton entry {
    background-color: #1b1e24;
    color: #e6ebf2;
    border: 1px solid #414856;
}
.section-title {
    font-weight: bold;
    color: #79d2bd;
    font-size: 11px;
}
.fit-ok {
    color: #6ee7a0;
    font-weight: bold;
}
.fit-warn {
    color: #ff7b72;
    font-weight: bold;
}
menu {
    background-color: #252a32;
    border: 1px solid #414856;
    color: #e6ebf2;
    padding: 4px 0;
}
menuitem {
    color: #e6ebf2;
    padding: 5px 14px;
}
menuitem:hover {
    background-color: #275852;
    color: #ffffff;
}
menuitem:disabled {
    color: #7c8594;
}
separator {
    background-color: #3a414d;
    min-height: 1px;
    margin: 3px 6px;
}
"""


class LinStitchWindow(Gtk.Window):
    def __init__(self, initial_files: Optional[List[str]] = None):
        super().__init__(title=f"LinStitch {VERSION}")
        self.set_default_size(1340, 820)
        icon_path = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(__file__))), "icons", "linstitch.svg")
        if os.path.exists(icon_path):
            try:
                self.set_icon_from_file(icon_path)
            except Exception:
                pass
        self.set_icon_name("linstitch")
        self.connect("destroy", Gtk.main_quit)
        self._apply_css()

        self.hoop_id: str = DEFAULT_HOOP_ID
        self.layers: List[DesignLayer] = []
        self.selected_idx: int = -1
        self.project_path: Optional[str] = None
        self._undo_stack: List[Tuple[str, List[DesignLayer], int]] = []
        self._redo_stack: List[Tuple[str, List[DesignLayer], int]] = []
        self._sim_timer: Optional[int] = None
        self._sim_playing: bool = False
        self._sim_mult: float = 1.0  # 1.0 = exact real-time machine SPM
        self._sim_last_t: float = 0.0
        self._sim_accum: float = 0.0
        self._updating_ui: bool = False

        self._build_ui()
        self.connect("key-press-event", self._on_key_press)

        if initial_files:
            for path in initial_files:
                self._load_any(path, merge=bool(self.layers))
        if not self.layers:
            self._add_sample(1)  # Solarpunk Leaf welcome design

        GLib.idle_add(self.canvas.fit_hoop)

    def _apply_css(self) -> None:
        settings = Gtk.Settings.get_default()
        if settings:
            settings.set_property("gtk-application-prefer-dark-theme", True)
        prov = Gtk.CssProvider()
        prov.load_from_data(DARK_CSS)
        screen = Gdk.Screen.get_default()
        if screen:
            Gtk.StyleContext.add_provider_for_screen(
                screen, prov, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
            )

    def _snapshot(self) -> Tuple[str, List[DesignLayer], int]:
        return (self.hoop_id, [l.clone() for l in self.layers], self.selected_idx)

    def _push_undo(self) -> None:
        self._undo_stack.append(self._snapshot())
        if len(self._undo_stack) > 40:
            self._undo_stack.pop(0)
        self._redo_stack.clear()

    def _restore(self, snap: Tuple[str, List[DesignLayer], int]) -> None:
        self.hoop_id, self.layers, self.selected_idx = snap
        self.canvas.hoop = hoop_by_id(self.hoop_id)
        self.canvas.layers = self.layers
        self.canvas.selected_idx = self.selected_idx
        self._sync_hoop_combo()
        self._refresh_all()

    def _build_ui(self) -> None:
        root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        root.get_style_context().add_class("studio-bg")
        self.add(root)

        # Toolbar
        tb = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        tb.set_border_width(6)
        tb.get_style_context().add_class("panel-box")
        root.pack_start(tb, False, False, 0)

        def btn(label: str, tip: str, cb) -> Gtk.Button:
            b = Gtk.Button(label=label)
            b.set_tooltip_text(tip)
            b.connect("clicked", lambda *_: cb())
            tb.pack_start(b, False, False, 0)
            return b

        btn("New", "Clear hoop and start a new project", self._new_project)
        btn("Open", "Open project (.linstitch) or embroidery file", lambda: self._open_dialog(merge=False))
        btn("Merge", "Add another design into the hoop", lambda: self._open_dialog(merge=True))
        btn("Digitize", "Turn a PNG, JPG, or SVG into embroidery stitches", self._open_digitize)
        btn("Save", "Save native .linstitch project", self._save_project)
        btn("Export", "Export to DST, PES, JEF, EXP, or VP3", self._export_dialog)

        tb.pack_start(Gtk.Separator(orientation=Gtk.Orientation.VERTICAL), False, False, 4)
        btn("Undo", "Undo (Ctrl+Z)", self._undo)
        btn("Redo", "Redo (Ctrl+Y)", self._redo)

        tb.pack_start(Gtk.Separator(orientation=Gtk.Orientation.VERTICAL), False, False, 4)
        tb.pack_start(Gtk.Label(label="Hoop:"), False, False, 2)
        self.hoop_combo = Gtk.ComboBoxText()
        for h in HOOPS:
            self.hoop_combo.append(h.id, h.name)
        self.hoop_combo.set_active_id(self.hoop_id)
        self.hoop_combo.connect("changed", self._on_hoop_changed)
        tb.pack_start(self.hoop_combo, False, False, 0)
        btn("Fit", "Fit hoop in view (F)", lambda: self.canvas.fit_hoop())

        tb.pack_start(Gtk.Separator(orientation=Gtk.Orientation.VERTICAL), False, False, 4)
        self.tb_sim_btn = btn(
            "▶ Simulate",
            "Watch real-time stitching simulation at 1× machine speed",
            self._sim_start_realtime,
        )
        self.tb_sim_btn.get_style_context().add_class("sim-cta")

        self.toggle_3d = Gtk.ToggleButton(label="3D")
        self.toggle_3d.set_active(True)
        self.toggle_3d.set_tooltip_text("Realistic 3D shaded stitch preview")
        self.toggle_3d.connect("toggled", self._on_view_toggled)
        tb.pack_end(self.toggle_3d, False, False, 0)

        self.toggle_dots = Gtk.ToggleButton(label="Dots")
        self.toggle_dots.set_active(True)
        self.toggle_dots.set_tooltip_text("Show needle-puncture dots (black on light, white on dark threads)")
        self.toggle_dots.connect("toggled", self._on_view_toggled)
        tb.pack_end(self.toggle_dots, False, False, 0)

        self.toggle_jumps = Gtk.ToggleButton(label="Jumps")
        self.toggle_jumps.set_active(True)
        self.toggle_jumps.set_tooltip_text("Show jump stitches and trims")
        self.toggle_jumps.connect("toggled", self._on_view_toggled)
        tb.pack_end(self.toggle_jumps, False, False, 0)

        self.toggle_grid = Gtk.ToggleButton(label="Grid")
        self.toggle_grid.set_active(True)
        self.toggle_grid.connect("toggled", self._on_view_toggled)
        tb.pack_end(self.toggle_grid, False, False, 0)

        # Main 3-column workspace
        mid = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=0)
        root.pack_start(mid, True, True, 0)

        # Left sidebar: Objects & Thread Colors
        left = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        left.set_size_request(255, -1)
        left.set_border_width(8)
        left.get_style_context().add_class("panel-box")
        mid.pack_start(left, False, False, 0)

        lbl_obj = Gtk.Label(label="DESIGN OBJECTS", xalign=0)
        lbl_obj.get_style_context().add_class("section-title")
        left.pack_start(lbl_obj, False, False, 0)

        self.layer_box = Gtk.ListBox()
        self.layer_box.set_selection_mode(Gtk.SelectionMode.SINGLE)
        self.layer_box.connect("row-selected", self._on_layer_row_selected)
        self.layer_box.connect("button-press-event", self._on_layer_box_button_press)
        sc_layers = Gtk.ScrolledWindow()
        sc_layers.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        sc_layers.set_min_content_height(150)
        sc_layers.add(self.layer_box)
        left.pack_start(sc_layers, True, True, 0)

        lbtn_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        for txt, cb in (
            ("+Leaf", lambda: self._add_sample(1)),
            ("+Star", lambda: self._add_sample(0)),
            ("Dup", self._dup_layer),
            ("Del", self._del_layer),
        ):
            b = Gtk.Button(label=txt)
            b.connect("clicked", lambda *_, f=cb: f())
            lbtn_row.pack_start(b, True, True, 0)
        left.pack_start(lbtn_row, False, False, 0)

        lorder_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        b_up = Gtk.Button(label="▲ Sew Earlier")
        b_up.set_tooltip_text("Move selected object up in stitch order")
        b_up.connect("clicked", lambda *_: self._move_layer(-1))
        b_dn = Gtk.Button(label="▼ Sew Later")
        b_dn.set_tooltip_text("Move selected object down in stitch order")
        b_dn.connect("clicked", lambda *_: self._move_layer(1))
        lorder_row.pack_start(b_up, True, True, 0)
        lorder_row.pack_start(b_dn, True, True, 0)
        left.pack_start(lorder_row, False, False, 0)

        lbl_col = Gtk.Label(label="THREAD PALETTE", xalign=0)
        lbl_col.get_style_context().add_class("section-title")
        lbl_col.set_margin_top(6)
        left.pack_start(lbl_col, False, False, 0)

        self.thread_box = Gtk.ListBox()
        self.thread_box.set_selection_mode(Gtk.SelectionMode.NONE)
        sc_threads = Gtk.ScrolledWindow()
        sc_threads.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        sc_threads.set_min_content_height(180)
        sc_threads.add(self.thread_box)
        left.pack_start(sc_threads, True, True, 0)

        # Center: Hoop Canvas + Simulator Bar
        center = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        mid.pack_start(center, True, True, 0)

        self.canvas = HoopCanvas(
            self._on_canvas_transform,
            self._on_canvas_select,
            self._on_canvas_context_menu,
        )
        self.canvas.hoop = hoop_by_id(self.hoop_id)
        self.canvas.layers = self.layers
        center.pack_start(self.canvas, True, True, 0)

        # Simulator bar
        sim = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        sim.set_border_width(6)
        sim.get_style_context().add_class("panel-box")
        center.pack_start(sim, False, False, 0)

        sim_lbl = Gtk.Label(label="Simulator:")
        sim_lbl.get_style_context().add_class("section-title")
        sim.pack_start(sim_lbl, False, False, 2)

        b_rw = Gtk.Button(label="|◀")
        b_rw.set_tooltip_text("Rewind to stitch 0")
        b_rw.connect("clicked", lambda *_: self._sim_reset())
        sim.pack_start(b_rw, False, False, 0)

        self.sim_play_btn = Gtk.Button(label="▶ Play")
        self.sim_play_btn.connect("clicked", lambda *_: self._sim_toggle())
        sim.pack_start(self.sim_play_btn, False, False, 0)

        b_end = Gtk.Button(label="All")
        b_end.set_tooltip_text("Show full design")
        b_end.connect("clicked", lambda *_: self._sim_show_all())
        sim.pack_start(b_end, False, False, 0)

        self.sim_scale = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1)
        self.sim_scale.set_draw_value(False)
        self.sim_scale.connect("value-changed", self._on_sim_scrub)
        sim.pack_start(self.sim_scale, True, True, 4)

        self.sim_readout = Gtk.Label(label="All stitches")
        self.sim_readout.set_size_request(175, -1)
        sim.pack_start(self.sim_readout, False, False, 2)

        self.sim_mult_btns = {}
        for mult, label in ((1.0, "1×"), (5.0, "5×"), (25.0, "25×")):
            mb = Gtk.ToggleButton(label=label)
            mb.set_active(mult == 1.0)
            mb.set_tooltip_text(
                "Real-time machine pace" if mult == 1.0 else f"{int(mult)}× machine speed"
            )
            mb.connect("toggled", self._on_sim_mult_toggled, mult)
            sim.pack_start(mb, False, False, 0)
            self.sim_mult_btns[mult] = mb

        sim.pack_start(Gtk.Label(label="SPM:"), False, False, 2)
        self.sim_spm = Gtk.SpinButton.new_with_range(200, 1200, 50)
        self.sim_spm.set_value(650)
        self.sim_spm.set_tooltip_text("Machine stitches per minute (used for 1× real-time & sew estimate)")
        self.sim_spm.connect("value-changed", lambda *_: (self._refresh_inspector(), self._refresh_sim_bounds()))
        sim.pack_start(self.sim_spm, False, False, 0)

        # Right sidebar (scrollable): Transform, Object Stitch/Shape, Optimize, Stats
        sc_right = Gtk.ScrolledWindow()
        sc_right.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        sc_right.set_size_request(280, -1)
        mid.pack_start(sc_right, False, False, 0)

        right = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        right.set_border_width(8)
        right.get_style_context().add_class("panel-box")
        sc_right.add(right)

        # Transform Card
        t_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        t_card.get_style_context().add_class("card")
        right.pack_start(t_card, False, False, 0)
        t_hdr = Gtk.Label(label="SIZE & TRANSFORM", xalign=0)
        t_hdr.get_style_context().add_class("section-title")
        t_card.pack_start(t_hdr, False, False, 0)

        grid = Gtk.Grid(column_spacing=6, row_spacing=5)
        t_card.pack_start(grid, False, False, 0)

        self.spin_w = Gtk.SpinButton.new_with_range(1.0, 500.0, 0.5)
        self.spin_w.set_digits(1)
        self.spin_h = Gtk.SpinButton.new_with_range(1.0, 500.0, 0.5)
        self.spin_h.set_digits(1)
        self.spin_w.connect("value-changed", lambda *_: self._sync_aspect("w"))
        self.spin_h.connect("value-changed", lambda *_: self._sync_aspect("h"))
        grid.attach(Gtk.Label(label="Width (mm):", xalign=0), 0, 0, 1, 1)
        grid.attach(self.spin_w, 1, 0, 1, 1)
        grid.attach(Gtk.Label(label="Height (mm):", xalign=0), 0, 1, 1, 1)
        grid.attach(self.spin_h, 1, 1, 1, 1)

        self.chk_lock = Gtk.CheckButton(label="Lock aspect ratio")
        self.chk_lock.set_active(True)
        t_card.pack_start(self.chk_lock, False, False, 0)

        self.chk_recalc = Gtk.CheckButton(label="Recalculate stitches on resize")
        self.chk_recalc.set_active(True)
        t_card.pack_start(self.chk_recalc, False, False, 0)

        len_grid = Gtk.Grid(column_spacing=6, row_spacing=4)
        self.spin_min = Gtk.SpinButton.new_with_range(0.2, 3.0, 0.1)
        self.spin_min.set_digits(1)
        self.spin_min.set_value(0.5)
        self.spin_max = Gtk.SpinButton.new_with_range(2.0, 12.0, 0.5)
        self.spin_max.set_digits(1)
        self.spin_max.set_value(7.0)
        len_grid.attach(Gtk.Label(label="Min (mm):", xalign=0), 0, 0, 1, 1)
        len_grid.attach(self.spin_min, 1, 0, 1, 1)
        len_grid.attach(Gtk.Label(label="Max (mm):", xalign=0), 0, 1, 1, 1)
        len_grid.attach(self.spin_max, 1, 1, 1, 1)
        t_card.pack_start(len_grid, False, False, 0)

        b_scale = Gtk.Button(label="Apply Resize")
        b_scale.connect("clicked", lambda *_: self._apply_resize())
        t_card.pack_start(b_scale, False, False, 0)

        pct_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        pct_row.pack_start(Gtk.Label(label="Scale %:", xalign=0), False, False, 0)
        self.spin_pct = Gtk.SpinButton.new_with_range(10.0, 500.0, 1.0)
        self.spin_pct.set_digits(1)
        self.spin_pct.set_value(100.0)
        self.spin_pct.set_tooltip_text("Scale selected object by percentage (e.g. 98% trims slightly)")
        pct_row.pack_start(self.spin_pct, True, True, 0)
        b_pct = Gtk.Button(label="Apply")
        b_pct.connect("clicked", lambda *_: self._apply_scale_pct())
        pct_row.pack_start(b_pct, False, False, 0)
        t_card.pack_start(pct_row, False, False, 0)

        rot_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        for txt, cb in (
            ("↺90°", lambda: self._rotate(-90)),
            ("↻90°", lambda: self._rotate(90)),
            ("Flip H", self._flip_h),
            ("Flip V", self._flip_v),
        ):
            b = Gtk.Button(label=txt)
            b.connect("clicked", lambda *_, f=cb: f())
            rot_row.pack_start(b, True, True, 0)
        t_card.pack_start(rot_row, False, False, 0)

        b_ctr = Gtk.Button(label="Center in Hoop")
        b_ctr.connect("clicked", lambda *_: self._center_selected())
        t_card.pack_start(b_ctr, False, False, 0)

        # Object Stitch & Shape Card (editable vector layers)
        self.obj_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5)
        self.obj_card.get_style_context().add_class("card")
        right.pack_start(self.obj_card, False, False, 0)
        o2_hdr = Gtk.Label(label="OBJECT STITCH & SHAPE", xalign=0)
        o2_hdr.get_style_context().add_class("section-title")
        self.obj_card.pack_start(o2_hdr, False, False, 0)

        self.obj_hint_lbl = Gtk.Label(label="Select a digitized object to edit", xalign=0)
        self.obj_hint_lbl.set_line_wrap(True)
        self.obj_card.pack_start(self.obj_hint_lbl, False, False, 0)

        og = Gtk.Grid(column_spacing=6, row_spacing=4)
        self.obj_card.pack_start(og, False, False, 0)
        self.obj_type_combo = Gtk.ComboBoxText()
        for key, label in STITCH_TYPES:
            self.obj_type_combo.append(key, label)
        og.attach(Gtk.Label(label="Type:", xalign=0), 0, 0, 1, 1)
        og.attach(self.obj_type_combo, 1, 0, 1, 1)

        self.obj_spin_row = Gtk.SpinButton.new_with_range(0.25, 2.0, 0.02)
        self.obj_spin_row.set_digits(2)
        self.obj_spin_row.set_value(0.36)
        self.obj_spin_row.set_tooltip_text("Row spacing (tatami) or rung spacing (satin)")
        og.attach(Gtk.Label(label="Spacing (mm):", xalign=0), 0, 1, 1, 1)
        og.attach(self.obj_spin_row, 1, 1, 1, 1)

        self.obj_spin_len = Gtk.SpinButton.new_with_range(1.0, 6.0, 0.1)
        self.obj_spin_len.set_digits(1)
        self.obj_spin_len.set_value(3.5)
        og.attach(Gtk.Label(label="Stitch len (mm):", xalign=0), 0, 2, 1, 1)
        og.attach(self.obj_spin_len, 1, 2, 1, 1)

        self.obj_spin_ang = Gtk.SpinButton.new_with_range(0.0, 180.0, 5.0)
        self.obj_spin_ang.set_digits(0)
        self.obj_spin_ang.set_value(45.0)
        og.attach(Gtk.Label(label="Angle (°):", xalign=0), 0, 3, 1, 1)
        og.attach(self.obj_spin_ang, 1, 3, 1, 1)

        self.obj_spin_pull = Gtk.SpinButton.new_with_range(0.0, 1.0, 0.05)
        self.obj_spin_pull.set_digits(2)
        self.obj_spin_pull.set_value(0.20)
        og.attach(Gtk.Label(label="Pull comp (mm):", xalign=0), 0, 4, 1, 1)
        og.attach(self.obj_spin_pull, 1, 4, 1, 1)

        self.obj_spin_sw = Gtk.SpinButton.new_with_range(0.6, 8.0, 0.2)
        self.obj_spin_sw.set_digits(1)
        self.obj_spin_sw.set_value(2.0)
        og.attach(Gtk.Label(label="Satin width (mm):", xalign=0), 0, 5, 1, 1)
        og.attach(self.obj_spin_sw, 1, 5, 1, 1)

        self.obj_chk_underlay = Gtk.CheckButton(label="Underlay")
        self.obj_chk_locks = Gtk.CheckButton(label="Lock stitches")
        chk_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        chk_row.pack_start(self.obj_chk_underlay, True, True, 0)
        chk_row.pack_start(self.obj_chk_locks, True, True, 0)
        self.obj_card.pack_start(chk_row, False, False, 0)

        self.obj_chk_outline = Gtk.CheckButton(label="Satin outline around fill")
        self.obj_card.pack_start(self.obj_chk_outline, False, False, 0)

        self.obj_btn_apply = Gtk.Button(label="Apply Stitch Settings")
        self.obj_btn_apply.connect("clicked", lambda *_: self._apply_obj_settings())
        self.obj_card.pack_start(self.obj_btn_apply, False, False, 0)

        self.obj_card.pack_start(Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL), False, False, 2)
        off_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        off_row.pack_start(Gtk.Label(label="Offset (mm):", xalign=0), False, False, 0)
        self.obj_spin_offset = Gtk.SpinButton.new_with_range(-5.0, 5.0, 0.1)
        self.obj_spin_offset.set_digits(2)
        self.obj_spin_offset.set_value(0.0)
        self.obj_spin_offset.set_tooltip_text(
            "Negative shrinks all edges inward (e.g. -0.7 mm tucks a fill under a border); positive expands outward"
        )
        off_row.pack_start(self.obj_spin_offset, True, True, 0)
        self.obj_btn_offset = Gtk.Button(label="Apply")
        self.obj_btn_offset.connect("clicked", lambda *_: self._apply_obj_offset())
        off_row.pack_start(self.obj_btn_offset, False, False, 0)
        self.obj_card.pack_start(off_row, False, False, 0)

        # Optimize Card
        o_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5)
        o_card.get_style_context().add_class("card")
        right.pack_start(o_card, False, False, 0)
        o_hdr = Gtk.Label(label="OPTIMIZE", xalign=0)
        o_hdr.get_style_context().add_class("section-title")
        o_card.pack_start(o_hdr, False, False, 0)

        b_sort = Gtk.Button(label="Safe Color Sort (Selected)")
        b_sort.set_tooltip_text("Merge matching non-overlapping thread blocks")
        b_sort.connect("clicked", lambda *_: self._color_sort())
        o_card.pack_start(b_sort, False, False, 0)

        b_zero = Gtk.Button(label="Remove Zero-Length Stitches")
        b_zero.connect("clicked", lambda *_: self._remove_zero())
        o_card.pack_start(b_zero, False, False, 0)

        b_merge = Gtk.Button(label="Flatten All Layers")
        b_merge.set_tooltip_text("Combine all visible layers into one stitch file")
        b_merge.connect("clicked", lambda *_: self._flatten_layers())
        o_card.pack_start(b_merge, False, False, 0)

        b_baste = Gtk.Button(label="Add Basting Box")
        b_baste.set_tooltip_text("Generate a removable tack-down box around the design")
        b_baste.connect("clicked", lambda *_: self._add_basting_box())
        o_card.pack_start(b_baste, False, False, 0)

        # Stats Card
        s_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        s_card.get_style_context().add_class("card")
        right.pack_start(s_card, False, False, 0)
        s_hdr = Gtk.Label(label="STITCH SUMMARY", xalign=0)
        s_hdr.get_style_context().add_class("section-title")
        s_card.pack_start(s_hdr, False, False, 0)

        self.stats_lbl = Gtk.Label(label="—", xalign=0)
        self.stats_lbl.set_line_wrap(True)
        s_card.pack_start(self.stats_lbl, False, False, 0)

        self.fit_lbl = Gtk.Label(label="", xalign=0)
        s_card.pack_start(self.fit_lbl, False, False, 0)

        # Status bar
        self.status_lbl = Gtk.Label(label="Ready — LinStitch clean-room studio (v0.1)", xalign=0)
        self.status_lbl.set_margin_start(10)
        self.status_lbl.set_margin_end(10)
        self.status_lbl.set_margin_top(3)
        self.status_lbl.set_margin_bottom(4)
        root.pack_start(self.status_lbl, False, False, 0)

    def _status(self, msg: str) -> None:
        self.status_lbl.set_text(msg)

    def _current(self) -> Optional[DesignLayer]:
        if 0 <= self.selected_idx < len(self.layers):
            return self.layers[self.selected_idx]
        return None

    def _total_visible_stitches(self) -> int:
        return sum(l.pattern.stats().stitch_count for l in self.layers if l.visible)

    def _combined_pattern(self) -> PatternHandle:
        vis = [l for l in self.layers if l.visible]
        if not vis:
            return PatternHandle.new("Empty")
        out = vis[0].pattern.clone()
        for layer in vis[1:]:
            out.merge(layer.pattern)
        return out

    def _refresh_all(self) -> None:
        self._refresh_layers()
        self._refresh_threads()
        self._refresh_inspector()
        self._refresh_sim_bounds()
        self.canvas.layers = self.layers
        self.canvas.selected_idx = self.selected_idx
        self.canvas.queue_draw()

    def _refresh_layers(self) -> None:
        self._updating_ui = True
        for row in self.layer_box.get_children():
            self.layer_box.remove(row)
        for i, layer in enumerate(self.layers):
            hb = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
            hb.set_border_width(3)
            chk = Gtk.CheckButton()
            chk.set_active(layer.visible)
            chk.connect("toggled", self._on_layer_vis, i)
            hb.pack_start(chk, False, False, 0)
            st = layer.pattern.stats()
            tag = ""
            if layer.source:
                short = {
                    "tatami": "Tatami",
                    "satin_fill": "Satin Fill",
                    "centerline_bean": "Line Bean",
                    "centerline": "Line Run",
                    "satin": "Satin",
                    "bean": "Bean",
                    "running": "Run",
                    "applique": "Appliqué",
                }.get(str(layer.source.get("stitch_type", "")), "")
                if short:
                    tag = f" · {short}"
            lbl = Gtk.Label(label=f"{layer.name}{tag} ({st.stitch_count:,})", xalign=0)
            lbl.set_ellipsize(3)
            hb.pack_start(lbl, True, True, 0)
            self.layer_box.add(hb)
        self.layer_box.show_all()
        if 0 <= self.selected_idx < len(self.layers):
            row = self.layer_box.get_row_at_index(self.selected_idx)
            if row:
                self.layer_box.select_row(row)
        self._updating_ui = False

    def _refresh_threads(self) -> None:
        for row in self.thread_box.get_children():
            self.thread_box.remove(row)
        cur = self._current()
        if not cur:
            self.thread_box.show_all()
            return
        threads = cur.pattern.threads()
        counts = [0] * max(len(threads), 1)
        idx = 0
        for _x, _y, cmd in cur.pattern.stitches():
            if cmd == CMD_COLOR_CHANGE:
                idx += 1
                while len(counts) <= idx:
                    counts.append(0)
            elif cmd == CMD_STITCH:
                counts[idx] += 1

        for i, t in enumerate(threads):
            hb = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
            hb.set_border_width(2)
            sw = Gtk.ColorButton.new_with_rgba(Gdk.RGBA(t.r / 255.0, t.g / 255.0, t.b / 255.0, 1.0))
            sw.set_title(f"Thread Color #{i + 1}")
            sw.connect("color-set", self._on_thread_color_set, i)
            hb.pack_start(sw, False, False, 0)
            nm = t.name or t.hex
            cnt = counts[i] if i < len(counts) else 0
            lbl = Gtk.Label(label=f"#{i + 1} {nm}\n{cnt:,} st · {t.brand}", xalign=0)
            hb.pack_start(lbl, True, True, 0)
            self.thread_box.add(hb)
        self.thread_box.show_all()

    def _refresh_inspector(self) -> None:
        self._updating_ui = True
        cur = self._current()
        if cur:
            st = cur.pattern.stats()
            self.spin_w.set_value(max(1.0, st.width_mm))
            self.spin_h.set_value(max(1.0, st.height_mm))
            has_src = bool(cur.source)
            for w in (
                self.obj_type_combo, self.obj_spin_row, self.obj_spin_len,
                self.obj_spin_ang, self.obj_spin_pull, self.obj_spin_sw,
                self.obj_chk_underlay, self.obj_chk_locks, self.obj_chk_outline,
                self.obj_btn_apply, self.obj_spin_offset, self.obj_btn_offset,
            ):
                w.set_sensitive(has_src)
            if has_src:
                src = cur.source
                p = src.get("params") or {}
                self.obj_hint_lbl.set_text(f"Editing: {cur.name}")
                self.obj_type_combo.set_active_id(str(src.get("stitch_type", "tatami")))
                self.obj_spin_row.set_value(float(p.get("row_spacing", 3.6)) / 10.0)
                self.obj_spin_len.set_value(float(p.get("stitch_len", 35.0)) / 10.0)
                self.obj_spin_ang.set_value(float(p.get("angle_deg", 0.0)))
                self.obj_spin_pull.set_value(float(p.get("pull_comp", 2.0)) / 10.0)
                self.obj_spin_sw.set_value(float(p.get("satin_width", 20.0)) / 10.0)
                self.obj_chk_underlay.set_active(bool(p.get("underlay", True)))
                self.obj_chk_locks.set_active(bool(p.get("lock_stitches", True)))
                self.obj_chk_outline.set_active(bool(src.get("add_outline", False)))
            else:
                self.obj_hint_lbl.set_text("No vector source (imported stitch object)")
        else:
            for w in (
                self.obj_type_combo, self.obj_spin_row, self.obj_spin_len,
                self.obj_spin_ang, self.obj_spin_pull, self.obj_spin_sw,
                self.obj_chk_underlay, self.obj_chk_locks, self.obj_chk_outline,
                self.obj_btn_apply, self.obj_spin_offset, self.obj_btn_offset,
            ):
                w.set_sensitive(False)
            self.obj_hint_lbl.set_text("Select a digitized object to edit")
        self._updating_ui = False

        # Total visible stats
        spm = float(self.sim_spm.get_value()) if hasattr(self, "sim_spm") else 650.0
        tot_st = tot_j = tot_tr = tot_blk = 0
        tot_sec = 0.0
        last_rgb = None
        min_x = min_y = 10**9
        max_x = max_y = -(10**9)
        for l in self.layers:
            if not l.visible:
                continue
            s = l.pattern.stats(spm)
            tot_st += s.stitch_count
            tot_j += s.jump_count
            tot_tr += s.trim_count
            if s.stitch_count > 0:
                threads = l.pattern.threads()
                if s.color_blocks <= 1 and threads:
                    rgb = (threads[0].r, threads[0].g, threads[0].b)
                    if rgb != last_rgb:
                        tot_blk += 1
                        last_rgb = rgb
                else:
                    tot_blk += s.color_blocks
                    last_rgb = None
                min_x = min(min_x, s.min_x)
                min_y = min(min_y, s.min_y)
                max_x = max(max_x, s.max_x)
                max_y = max(max_y, s.max_y)
            tot_sec += s.est_seconds
        if tot_st == 0:
            self.stats_lbl.set_text("No visible stitches")
            self.fit_lbl.set_text("")
            return
        w_mm = (max_x - min_x) / 10.0
        h_mm = (max_y - min_y) / 10.0
        mins = int(tot_sec // 60)
        secs = int(tot_sec % 60)
        self.stats_lbl.set_text(
            f"Stitches: {tot_st:,}\n"
            f"Colors: {tot_blk}   Jumps: {tot_j}   Trims: {tot_tr}\n"
            f"Size: {w_mm:.1f} × {h_mm:.1f} mm  ({w_mm/25.4:.2f} × {h_mm/25.4:.2f}\")\n"
            f"Est. sew time (@{int(spm)} SPM): {mins}m {secs:02d}s"
        )
        hoop = hoop_by_id(self.hoop_id)
        hw, hh = hoop.width_mm * 0.5, hoop.height_mm * 0.5
        over = max(0.0, -min_x / 10.0 - hw, max_x / 10.0 - hw, -min_y / 10.0 - hh, max_y / 10.0 - hh)
        ctx = self.fit_lbl.get_style_context()
        ctx.remove_class("fit-ok")
        ctx.remove_class("fit-warn")
        if over > 0.05:
            self.fit_lbl.set_text(f"Outside hoop by {over:.1f} mm")
            ctx.add_class("fit-warn")
        else:
            self.fit_lbl.set_text(f"Fits {hoop.width_mm:.0f} × {hoop.height_mm:.0f} mm hoop")
            ctx.add_class("fit-ok")

    def _refresh_sim_bounds(self) -> None:
        total = max(1, self._total_visible_stitches())
        spm = float(self.sim_spm.get_value()) if hasattr(self, "sim_spm") else 650.0
        tot_sec = total / max(spm / 60.0, 1.0)
        self._updating_ui = True
        self.sim_scale.set_range(0, total)
        if self.canvas.sim_limit is None:
            self.sim_scale.set_value(total)
            self.sim_readout.set_text(f"All ({total:,}) · {int(tot_sec//60)}:{int(tot_sec%60):02d}")
        else:
            val = min(self.canvas.sim_limit, total)
            self.canvas.sim_limit = val
            self.sim_scale.set_value(val)
            el_sec = val / max(spm / 60.0, 1.0)
            self.sim_readout.set_text(
                f"{val:,}/{total:,} · {int(el_sec//60)}:{int(el_sec%60):02d}/{int(tot_sec//60)}:{int(tot_sec%60):02d}"
            )
        self._updating_ui = False

    def _sync_hoop_combo(self) -> None:
        self._updating_ui = True
        self.hoop_combo.set_active_id(self.hoop_id)
        self._updating_ui = False

    def _on_hoop_changed(self, combo: Gtk.ComboBoxText) -> None:
        if self._updating_ui:
            return
        hid = combo.get_active_id()
        if hid:
            self.hoop_id = hid
            self.canvas.hoop = hoop_by_id(hid)
            self.canvas.fit_hoop()
            self._refresh_inspector()
            self._status(f"Hoop set to {hoop_by_id(hid).name}")

    def _on_view_toggled(self, _btn) -> None:
        self.canvas.show_3d = self.toggle_3d.get_active()
        self.canvas.show_dots = self.toggle_dots.get_active()
        self.canvas.show_jumps = self.toggle_jumps.get_active()
        self.canvas.show_grid = self.toggle_grid.get_active()
        self.canvas.queue_draw()

    def _on_layer_row_selected(self, _lb, row) -> None:
        if self._updating_ui or row is None:
            return
        self.selected_idx = row.get_index()
        self.canvas.selected_idx = self.selected_idx
        self._refresh_threads()
        self._refresh_inspector()
        self.canvas.queue_draw()

    def _on_layer_vis(self, chk: Gtk.CheckButton, idx: int) -> None:
        if self._updating_ui or idx >= len(self.layers):
            return
        self.layers[idx].visible = chk.get_active()
        self._refresh_inspector()
        self._refresh_sim_bounds()
        self.canvas.queue_draw()

    def _on_thread_color_set(self, btn: Gtk.ColorButton, idx: int) -> None:
        cur = self._current()
        if not cur:
            return
        self._push_undo()
        rgba = btn.get_rgba()
        threads = cur.pattern.threads()
        old = threads[idx] if idx < len(threads) else Thread(0, 0, 0)
        cur.pattern.set_thread(
            idx,
            Thread(
                r=int(round(rgba.red * 255)),
                g=int(round(rgba.green * 255)),
                b=int(round(rgba.blue * 255)),
                name=old.name or "Custom",
                brand=old.brand,
                code=old.code,
            ),
        )
        self._refresh_threads()
        self.canvas.queue_draw()

    def _on_canvas_select(self, idx: int) -> None:
        self.selected_idx = idx
        self._refresh_layers()
        self._refresh_threads()
        self._refresh_inspector()

    def _on_canvas_transform(self, phase: str) -> None:
        if phase == "begin_drag":
            self._push_undo()
        elif phase == "end_drag":
            self._refresh_inspector()
            self._status("Moved design")

    def _sync_aspect(self, changed: str) -> None:
        if self._updating_ui or not self.chk_lock.get_active():
            return
        cur = self._current()
        if not cur:
            return
        st = cur.pattern.stats()
        if st.width_mm < 0.1 or st.height_mm < 0.1:
            return
        self._updating_ui = True
        if changed == "w":
            ratio = self.spin_w.get_value() / st.width_mm
            self.spin_h.set_value(max(1.0, st.height_mm * ratio))
        else:
            ratio = self.spin_h.get_value() / st.height_mm
            self.spin_w.set_value(max(1.0, st.width_mm * ratio))
        self._updating_ui = False

    def _apply_resize(self) -> None:
        cur = self._current()
        if not cur:
            return
        st = cur.pattern.stats()
        if st.width_mm < 0.1 or st.height_mm < 0.1:
            return
        sx = self.spin_w.get_value() / st.width_mm
        sy = self.spin_h.get_value() / st.height_mm
        self._do_scale_selected(sx, sy)

    def _apply_scale_pct(self) -> None:
        pct = self.spin_pct.get_value() / 100.0
        if pct <= 0.05 or abs(pct - 1.0) < 1e-4:
            return
        self._do_scale_selected(pct, pct)
        self.spin_pct.set_value(100.0)

    def _do_scale_selected(self, sx: float, sy: float) -> None:
        cur = self._current()
        if not cur:
            return
        st = cur.pattern.stats()
        cx = (st.min_x + st.max_x) / 2.0
        cy = (st.min_y + st.max_y) / 2.0
        self._push_undo()
        recalc = self.chk_recalc.get_active()
        cur.transform_source_scale(sx, sy, cx, cy)
        if recalc and cur.source:
            try:
                rebuild_layer_pattern(cur)
            except Exception:
                min_u = int(round(self.spin_min.get_value() * 10.0))
                max_u = int(round(self.spin_max.get_value() * 10.0))
                cur.pattern.scale(sx, sy, recalc=True, min_len=min_u, max_len=max_u)
        else:
            min_u = int(round(self.spin_min.get_value() * 10.0))
            max_u = int(round(self.spin_max.get_value() * 10.0))
            cur.pattern.scale(sx, sy, recalc=recalc, min_len=min_u, max_len=max_u)
        self._refresh_all()
        new_st = cur.pattern.stats()
        self._status(
            f"Resized {cur.name} to {new_st.width_mm:.1f}×{new_st.height_mm:.1f} mm "
            f"({st.stitch_count:,} → {new_st.stitch_count:,} stitches)"
        )

    def _apply_obj_settings(self) -> None:
        cur = self._current()
        if not cur or not cur.source:
            return
        old_st = cur.pattern.stats().stitch_count
        st_type = self.obj_type_combo.get_active_id() or str(cur.source.get("stitch_type", "tatami"))
        spacing_u = self.obj_spin_row.get_value() * 10.0
        overrides = {
            "row_spacing": spacing_u,
            "satin_density": max(4.0, spacing_u) if st_type == "tatami" else spacing_u,
            "stitch_len": self.obj_spin_len.get_value() * 10.0,
            "angle_deg": self.obj_spin_ang.get_value(),
            "pull_comp": self.obj_spin_pull.get_value() * 10.0,
            "satin_width": self.obj_spin_sw.get_value() * 10.0,
            "underlay": self.obj_chk_underlay.get_active(),
            "lock_stitches": self.obj_chk_locks.get_active(),
        }
        self._push_undo()
        try:
            rebuild_layer_pattern(
                cur,
                stitch_type=st_type,
                add_outline=self.obj_chk_outline.get_active(),
                params_override=overrides,
            )
            self._refresh_all()
            new_st = cur.pattern.stats().stitch_count
            self._status(f"Updated {cur.name} ({old_st:,} → {new_st:,} stitches)")
        except Exception as e:
            self._undo_stack.pop()
            self._error("Could not update object", str(e))

    def _apply_obj_offset(self) -> None:
        cur = self._current()
        if not cur or not cur.source:
            return
        delta = self.obj_spin_offset.get_value()
        if abs(delta) < 1e-4:
            return
        old_st = cur.pattern.stats()
        self._push_undo()
        try:
            cur.offset_source_rings(delta)
            rebuild_layer_pattern(cur)
            self.obj_spin_offset.set_value(0.0)
            self._refresh_all()
            new_st = cur.pattern.stats()
            self._status(
                f"Offset {cur.name} by {delta:+.2f} mm → {new_st.width_mm:.1f}×{new_st.height_mm:.1f} mm "
                f"({old_st.stitch_count:,} → {new_st.stitch_count:,} st)"
            )
        except Exception as e:
            self._undo_stack.pop()
            self._error("Could not offset shape", str(e))

    def _move_layer(self, delta: int) -> None:
        i = self.selected_idx
        j = i + delta
        if not (0 <= i < len(self.layers) and 0 <= j < len(self.layers)):
            return
        self._push_undo()
        self.layers[i], self.layers[j] = self.layers[j], self.layers[i]
        self.selected_idx = j
        self._refresh_all()
        self._status(f"Moved {self.layers[j].name} to position #{j + 1}")

    def _rotate(self, deg: float) -> None:
        cur = self._current()
        if not cur:
            return
        st = cur.pattern.stats()
        cx = (st.min_x + st.max_x) / 2.0
        cy = (st.min_y + st.max_y) / 2.0
        self._push_undo()
        cur.pattern.rotate(deg)
        cur.transform_source_rotate(deg, cx, cy)
        self._refresh_all()
        self._status(f"Rotated {deg:+.0f}°")

    def _flip_h(self) -> None:
        cur = self._current()
        if not cur:
            return
        st = cur.pattern.stats()
        cx = (st.min_x + st.max_x) / 2.0
        cy = (st.min_y + st.max_y) / 2.0
        self._push_undo()
        cur.pattern.flip_h()
        cur.transform_source_flip(True, False, cx, cy)
        self._refresh_all()
        self._status("Flipped horizontally")

    def _flip_v(self) -> None:
        cur = self._current()
        if not cur:
            return
        st = cur.pattern.stats()
        cx = (st.min_x + st.max_x) / 2.0
        cy = (st.min_y + st.max_y) / 2.0
        self._push_undo()
        cur.pattern.flip_v()
        cur.transform_source_flip(False, True, cx, cy)
        self._refresh_all()
        self._status("Flipped vertically")

    def _center_selected(self) -> None:
        cur = self._current()
        if not cur:
            return
        st = cur.pattern.stats()
        dx = -int(round((st.min_x + st.max_x) / 2.0))
        dy = -int(round((st.min_y + st.max_y) / 2.0))
        self._push_undo()
        cur.pattern.center()
        cur.transform_source_translate(dx, dy)
        self._refresh_all()
        self._status("Centered in hoop")

    def _color_sort(self) -> None:
        cur = self._current()
        if not cur:
            return
        self._push_undo()
        saved = cur.pattern.color_sort()
        self._refresh_all()
        if saved > 0:
            self._status(f"Safe color sort merged {saved} redundant color change(s)")
        else:
            self._status("No non-overlapping duplicate color blocks to merge")

    def _remove_zero(self) -> None:
        cur = self._current()
        if not cur:
            return
        self._push_undo()
        removed = cur.pattern.remove_zero_stitches()
        self._refresh_all()
        self._status(f"Removed {removed} zero-length stitch(es)")

    def _flatten_layers(self) -> None:
        vis = [l for l in self.layers if l.visible]
        if len(vis) <= 1:
            return
        self._push_undo()
        combined = self._combined_pattern()
        combined.name = "Combined Design"
        self.layers = [DesignLayer(name="Combined Design", pattern=combined, visible=True)]
        self.selected_idx = 0
        self._refresh_all()
        self._status(f"Flattened {len(vis)} layers")

    def _add_basting_box(self) -> None:
        vis = [l for l in self.layers if l.visible]
        if not vis:
            self._status("Add a design first before adding a basting box")
            return
        min_x = min_y = 10**9
        max_x = max_y = -(10**9)
        for l in vis:
            s = l.pattern.stats()
            if s.stitch_count > 0:
                min_x = min(min_x, s.min_x)
                min_y = min(min_y, s.min_y)
                max_x = max(max_x, s.max_x)
                max_y = max(max_y, s.max_y)
        if min_x > max_x:
            return
        cx = (min_x + max_x) // 2
        cy = (min_y + max_y) // 2
        w = max_x - min_x
        h = max_y - min_y
        margin = 50
        self._push_undo()
        b = PatternHandle.basting_box(
            width=w,
            height=h,
            cx=cx,
            cy=cy,
            margin=margin,
            stitch_len=45.0,
        )
        x0, y0 = float(cx - w // 2 - margin), float(cy - h // 2 - margin)
        x1, y1 = float(cx + w // 2 + margin), float(cy + h // 2 + margin)
        rect_src = {
            "rings": [[[x0, y0], [x1, y0], [x1, y1], [x0, y1]]],
            "closed": True,
            "stitch_type": "running",
            "params": params_to_dict(StitchParams(stitch_len=45.0, lock_stitches=True)),
            "add_outline": False,
            "outline_mode": 0,
        }
        self.layers.insert(0, DesignLayer(name="Basting Box", pattern=b, visible=True, source=rect_src))
        self.selected_idx = 0
        self._refresh_all()
        self._status("Added 5 mm basting box underneath design")

    def _on_layer_box_button_press(self, _widget, ev: Gdk.EventButton) -> bool:
        if ev.button != 3:
            return False
        row = self.layer_box.get_row_at_y(int(ev.y))
        if row is None:
            return False
        idx = row.get_index()
        if 0 <= idx < len(self.layers):
            self.selected_idx = idx
            self.layer_box.select_row(row)
            self._show_layer_menu(idx, ev)
            return True
        return False

    def _on_canvas_context_menu(self, idx: int, ev: Gdk.EventButton) -> None:
        self._show_layer_menu(idx, ev)

    def _show_layer_menu(self, idx: int, ev: Gdk.EventButton) -> None:
        if not (0 <= idx < len(self.layers)):
            return
        layer = self.layers[idx]
        menu = Gtk.Menu()

        hdr = Gtk.MenuItem(label=f"Stitch Type — {layer.name}")
        hdr.set_sensitive(False)
        menu.append(hdr)
        menu.append(Gtk.SeparatorMenuItem())

        if layer.source:
            cur_type = str(layer.source.get("stitch_type", "tatami"))
            is_closed = bool(layer.source.get("closed", True)) and any(
                len(r) >= 3 for r in layer.source.get("rings", [])
            )
            group_root = None
            for key, label in STITCH_TYPES:
                item = Gtk.RadioMenuItem.new_with_label_from_widget(group_root, label)
                if group_root is None:
                    group_root = item
                item.set_active(key == cur_type)
                if key in ("tatami", "satin_fill", "centerline", "centerline_bean", "applique") and not is_closed:
                    item.set_sensitive(False)
                else:
                    item.connect(
                        "toggled",
                        lambda w, i=idx, k=key, ct=cur_type: (
                            self._set_layer_stitch_type(i, k) if (w.get_active() and k != ct) else None
                        ),
                    )
                menu.append(item)

            if cur_type in ("tatami", "satin_fill"):
                menu.append(Gtk.SeparatorMenuItem())
                chk_out = Gtk.CheckMenuItem(label="Satin Outline Around Fill")
                chk_out.set_active(bool(layer.source.get("add_outline", False)))
                chk_out.connect(
                    "toggled",
                    lambda w, i=idx: self._toggle_layer_outline(i, w.get_active()),
                )
                menu.append(chk_out)
        else:
            note = Gtk.MenuItem(label="No vector source (imported / stitched object)")
            note.set_sensitive(False)
            menu.append(note)

        menu.append(Gtk.SeparatorMenuItem())
        up_item = Gtk.MenuItem(label="Move Up (Sew Earlier)")
        up_item.set_sensitive(idx > 0)
        up_item.connect("activate", lambda *_, i=idx: (setattr(self, "selected_idx", i), self._move_layer(-1)))
        menu.append(up_item)
        dn_item = Gtk.MenuItem(label="Move Down (Sew Later)")
        dn_item.set_sensitive(idx < len(self.layers) - 1)
        dn_item.connect("activate", lambda *_, i=idx: (setattr(self, "selected_idx", i), self._move_layer(1)))
        menu.append(dn_item)

        menu.append(Gtk.SeparatorMenuItem())
        dup_item = Gtk.MenuItem(label="Duplicate Object")
        dup_item.connect("activate", lambda *_, i=idx: (setattr(self, "selected_idx", i), self._dup_layer()))
        menu.append(dup_item)

        del_item = Gtk.MenuItem(label="Delete Object")
        del_item.connect("activate", lambda *_, i=idx: (setattr(self, "selected_idx", i), self._del_layer()))
        menu.append(del_item)

        menu.show_all()
        self._context_menu = menu
        menu.popup_at_pointer(ev)

    def _set_layer_stitch_type(self, idx: int, stitch_type: str) -> None:
        if not (0 <= idx < len(self.layers)):
            return
        layer = self.layers[idx]
        if not layer.source or layer.source.get("stitch_type") == stitch_type:
            return
        try:
            self._push_undo()
            rebuild_layer_pattern(layer, stitch_type)
            self.selected_idx = idx
            self.canvas.sim_limit = None
            self._refresh_all()
            label = STITCH_TYPE_LABELS.get(stitch_type, stitch_type)
            st = layer.pattern.stats()
            self._status(f"{layer.name} → {label} ({st.stitch_count:,} stitches)")
        except Exception as e:
            self._error("Stitch type change failed", str(e))

    def _toggle_layer_outline(self, idx: int, enabled: bool) -> None:
        if not (0 <= idx < len(self.layers)):
            return
        layer = self.layers[idx]
        if not layer.source:
            return
        try:
            self._push_undo()
            rebuild_layer_pattern(layer, str(layer.source.get("stitch_type", "tatami")), add_outline=enabled)
            self.selected_idx = idx
            self._refresh_all()
            self._status(f"{layer.name}: satin outline {'ON' if enabled else 'OFF'}")
        except Exception as e:
            self._error("Outline update failed", str(e))

    def _open_digitize(self) -> None:
        dlg = DigitizeDialog(self)
        if dlg.run() == Gtk.ResponseType.OK:
            try:
                new_layers = dlg.build_layers()
                self._push_undo()
                self.layers.extend(new_layers)
                self.selected_idx = len(self.layers) - 1
                self.canvas.sim_limit = None
                self._refresh_all()
                self.canvas.fit_hoop()
                tot = sum(l.pattern.stats().stitch_count for l in new_layers)
                self._status(
                    f"Digitized {len(new_layers)} region(s) ({tot:,} stitches)"
                )
            except Exception as e:
                self._error("Digitize failed", str(e))
        dlg.destroy()

    def _add_sample(self, kind: int) -> None:
        self._push_undo()
        pat = PatternHandle.sample(kind)
        if self.layers:
            offset = (len(self.layers) % 3) * 180
            pat.translate(offset - 120, 0)
        self.layers.append(DesignLayer(name=pat.name, pattern=pat, visible=True))
        self.selected_idx = len(self.layers) - 1
        self._refresh_all()
        self._status(f"Added demo design: {pat.name}")

    def _dup_layer(self) -> None:
        cur = self._current()
        if not cur:
            return
        self._push_undo()
        copy = cur.clone()
        copy.name = f"{cur.name} Copy"
        copy.pattern.translate(100, 100)
        self.layers.append(copy)
        self.selected_idx = len(self.layers) - 1
        self._refresh_all()

    def _del_layer(self) -> None:
        if not self._current():
            return
        self._push_undo()
        self.layers.pop(self.selected_idx)
        self.selected_idx = min(self.selected_idx, len(self.layers) - 1)
        self._refresh_all()

    def _new_project(self) -> None:
        self._push_undo()
        self.layers = []
        self.selected_idx = -1
        self.project_path = None
        self.canvas.sim_limit = None
        self._refresh_all()
        self._status("New empty hoop")

    def _undo(self) -> None:
        if not self._undo_stack:
            return
        self._redo_stack.append(self._snapshot())
        self._restore(self._undo_stack.pop())
        self._status("Undid last action")

    def _redo(self) -> None:
        if not self._redo_stack:
            return
        self._undo_stack.append(self._snapshot())
        self._restore(self._redo_stack.pop())
        self._status("Redid action")

    # ---- Simulator ----
    def _on_sim_mult_toggled(self, btn: Gtk.ToggleButton, mult: float) -> None:
        if self._updating_ui:
            return
        self._updating_ui = True
        for m, b in self.sim_mult_btns.items():
            b.set_active(m == mult)
        self._updating_ui = False
        self._sim_mult = mult
        if self._sim_playing:
            self._status(
                f"Simulating at {int(mult)}× ({self.sim_spm.get_value()*mult:.0f} SPM)"
            )

    def _sim_start_realtime(self) -> None:
        if self._sim_playing and self._sim_mult == 1.0:
            self._sim_stop()
            self._status("Simulation paused")
            return
        total = self._total_visible_stitches()
        if total == 0:
            return
        self._updating_ui = True
        for m, b in self.sim_mult_btns.items():
            b.set_active(m == 1.0)
        self._updating_ui = False
        self._sim_mult = 1.0
        if self.canvas.sim_limit is None or self.canvas.sim_limit >= total:
            self.canvas.sim_limit = 0
        self._sim_playing = True
        self._sim_last_t = time.monotonic()
        self._sim_accum = 0.0
        self.sim_play_btn.set_label("⏸ Pause")
        if hasattr(self, "tb_sim_btn"):
            self.tb_sim_btn.set_label("⏸ Pause")
        if self._sim_timer is None:
            self._sim_timer = GLib.timeout_add(33, self._sim_tick)
        self._refresh_sim_bounds()
        self.canvas.queue_draw()
        self._status(f"Simulating real-time at {int(self.sim_spm.get_value())} SPM (1×)")

    def _sim_stop(self) -> None:
        self._sim_playing = False
        self.sim_play_btn.set_label("▶ Play")
        if hasattr(self, "tb_sim_btn"):
            self.tb_sim_btn.set_label("▶ Simulate")
        if self._sim_timer is not None:
            GLib.source_remove(self._sim_timer)
            self._sim_timer = None

    def _sim_reset(self) -> None:
        self._sim_stop()
        self.canvas.sim_limit = 0
        self._sim_accum = 0.0
        self._refresh_sim_bounds()
        self.canvas.queue_draw()

    def _sim_show_all(self) -> None:
        self._sim_stop()
        self.canvas.sim_limit = None
        self._sim_accum = 0.0
        self._refresh_sim_bounds()
        self.canvas.queue_draw()

    def _sim_toggle(self) -> None:
        if self._sim_playing:
            self._sim_stop()
            return
        total = self._total_visible_stitches()
        if total == 0:
            return
        if self.canvas.sim_limit is None or self.canvas.sim_limit >= total:
            self.canvas.sim_limit = 0
        self._sim_playing = True
        self._sim_last_t = time.monotonic()
        self._sim_accum = 0.0
        self.sim_play_btn.set_label("⏸ Pause")
        if hasattr(self, "tb_sim_btn"):
            self.tb_sim_btn.set_label("⏸ Pause")
        self._sim_timer = GLib.timeout_add(33, self._sim_tick)

    def _sim_tick(self) -> bool:
        if not self._sim_playing:
            return False
        now = time.monotonic()
        dt = max(0.0, min(0.25, now - self._sim_last_t))
        self._sim_last_t = now
        rate_sps = (float(self.sim_spm.get_value()) / 60.0) * self._sim_mult
        self._sim_accum += rate_sps * dt
        advance = int(self._sim_accum)
        if advance < 1:
            return True
        self._sim_accum -= advance
        total = self._total_visible_stitches()
        nxt = (self.canvas.sim_limit or 0) + advance
        if nxt >= total:
            self.canvas.sim_limit = total
            self._refresh_sim_bounds()
            self.canvas.queue_draw()
            self._sim_stop()
            self._status("Simulation complete")
            return False
        self.canvas.sim_limit = nxt
        self._refresh_sim_bounds()
        self.canvas.queue_draw()
        return True

    def _on_sim_scrub(self, scale: Gtk.Scale) -> None:
        if self._updating_ui:
            return
        total = self._total_visible_stitches()
        val = int(scale.get_value())
        self.canvas.sim_limit = None if val >= total else val
        self._refresh_sim_bounds()
        self.canvas.queue_draw()

    # ---- File I/O ----
    def _load_any(self, path: str, merge: bool) -> None:
        try:
            if path.lower().endswith(".linstitch"):
                hoop_id, layers = load_project(path)
                self._push_undo()
                if merge:
                    self.layers.extend(layers)
                else:
                    self.hoop_id = hoop_id
                    self.canvas.hoop = hoop_by_id(hoop_id)
                    self.layers = layers
                    self.project_path = path
                    self._sync_hoop_combo()
                self.selected_idx = len(self.layers) - 1 if self.layers else -1
                self.canvas.sim_limit = None
                self._refresh_all()
                self.canvas.fit_hoop()
                self._status(f"Loaded project {os.path.basename(path)}")
                return

            pat = PatternHandle.load(path)
            self._push_undo()
            if not merge:
                self.layers = []
                self.project_path = None
            pat.center()
            self.layers.append(DesignLayer(name=pat.name or os.path.basename(path), pattern=pat, visible=True))
            self.selected_idx = len(self.layers) - 1
            self.canvas.sim_limit = None
            self._refresh_all()
            self.canvas.fit_hoop()
            self._status(f"Imported {os.path.basename(path)} ({pat.stats().stitch_count:,} stitches)")
        except Exception as e:
            self._error(f"Could not open {os.path.basename(path)}", str(e))

    def _open_dialog(self, merge: bool) -> None:
        dlg = Gtk.FileChooserDialog(
            title="Merge Design" if merge else "Open Design / Project",
            parent=self,
            action=Gtk.FileChooserAction.OPEN,
        )
        dlg.add_buttons(Gtk.STOCK_CANCEL, Gtk.ResponseType.CANCEL, Gtk.STOCK_OPEN, Gtk.ResponseType.OK)
        flt = Gtk.FileFilter()
        flt.set_name("Embroidery & LinStitch Files")
        for pat in ("*.linstitch",) + EMBROIDERY_EXTS:
            flt.add_pattern(pat)
        dlg.add_filter(flt)
        if dlg.run() == Gtk.ResponseType.OK:
            self._load_any(dlg.get_filename(), merge=merge)
        dlg.destroy()

    def _save_project(self) -> None:
        path = self.project_path
        if not path:
            dlg = Gtk.FileChooserDialog(
                title="Save LinStitch Project", parent=self, action=Gtk.FileChooserAction.SAVE
            )
            dlg.add_buttons(Gtk.STOCK_CANCEL, Gtk.ResponseType.CANCEL, Gtk.STOCK_SAVE, Gtk.ResponseType.OK)
            dlg.set_do_overwrite_confirmation(True)
            dlg.set_current_name("design.linstitch")
            if dlg.run() == Gtk.ResponseType.OK:
                path = dlg.get_filename()
                if not path.lower().endswith(".linstitch"):
                    path += ".linstitch"
            dlg.destroy()
        if path:
            try:
                save_project(path, self.hoop_id, self.layers)
                self.project_path = path
                self._status(f"Saved {os.path.basename(path)}")
            except Exception as e:
                self._error("Could not save project", str(e))

    def _export_dialog(self) -> None:
        if not any(l.visible for l in self.layers):
            self._error("Nothing to export", "Add or show at least one design layer first.")
            return
        dlg = Gtk.FileChooserDialog(
            title="Export Machine Embroidery File", parent=self, action=Gtk.FileChooserAction.SAVE
        )
        dlg.add_buttons(Gtk.STOCK_CANCEL, Gtk.ResponseType.CANCEL, "Export", Gtk.ResponseType.OK)
        dlg.set_do_overwrite_confirmation(True)
        dlg.set_current_name("design.dst")
        for label, ext in (
            ("Tajima DST (*.dst)", "*.dst"),
            ("Brother PES (*.pes)", "*.pes"),
            ("Janome JEF (*.jef)", "*.jef"),
            ("Melco/Bernina EXP (*.exp)", "*.exp"),
            ("Pfaff/Husqvarna VP3 (*.vp3)", "*.vp3"),
        ):
            f = Gtk.FileFilter()
            f.set_name(label)
            f.add_pattern(ext)
            dlg.add_filter(f)
        if dlg.run() == Gtk.ResponseType.OK:
            path = dlg.get_filename()
            ext = os.path.splitext(path)[1].lower()
            if ext not in (".dst", ".pes", ".jef", ".exp", ".vp3"):
                path += ".dst"
            try:
                combined = self._combined_pattern()
                combined.name = os.path.splitext(os.path.basename(path))[0] or "design"
                combined.save(path)
                self._status(f"Exported {os.path.basename(path)}")
            except Exception as e:
                self._error("Could not export design", str(e))
        dlg.destroy()

    def _error(self, title: str, msg: str) -> None:
        d = Gtk.MessageDialog(
            transient_for=self, flags=0, message_type=Gtk.MessageType.ERROR,
            buttons=Gtk.ButtonsType.OK, text=title,
        )
        d.format_secondary_text(msg)
        d.run()
        d.destroy()

    def _on_key_press(self, _w, ev: Gdk.EventKey) -> bool:
        ctrl = bool(ev.state & Gdk.ModifierType.CONTROL_MASK)
        if ctrl and ev.keyval == Gdk.KEY_z:
            self._undo()
            return True
        if ctrl and ev.keyval == Gdk.KEY_y:
            self._redo()
            return True
        if ctrl and ev.keyval == Gdk.KEY_s:
            self._save_project()
            return True
        if ctrl and ev.keyval == Gdk.KEY_o:
            self._open_dialog(merge=False)
            return True
        if ev.keyval == Gdk.KEY_f and not ctrl:
            self.canvas.fit_hoop()
            return True
        if ev.keyval == Gdk.KEY_space and not ctrl:
            self._sim_toggle()
            return True
        return False
