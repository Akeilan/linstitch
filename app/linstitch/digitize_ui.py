"""Interactive PNG/JPG/SVG -> Embroidery Stitch Digitizer dialog."""

import os
from typing import List, Optional

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk

from .core import PatternHandle, StitchParams, Thread
from .project import DesignLayer
from .vector_trace import DigitizeRegion, parse_svg, trace_image


class DigitizeDialog(Gtk.Dialog):
    def __init__(self, parent: Gtk.Window, initial_path: Optional[str] = None):
        super().__init__(
            title="Digitize Image / SVG → Stitches",
            transient_for=parent,
            modal=True,
        )
        self.add_buttons(
            Gtk.STOCK_CANCEL, Gtk.ResponseType.CANCEL,
            "Generate Stitches", Gtk.ResponseType.OK,
        )
        self.set_default_size(460, 420)
        self.path: Optional[str] = initial_path

        box = self.get_content_area()
        box.set_border_width(12)
        box.set_spacing(10)

        # File row
        frow = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        self.path_entry = Gtk.Entry()
        self.path_entry.set_editable(False)
        self.path_entry.set_placeholder_text("Choose a PNG, JPG, or SVG file…")
        if initial_path:
            self.path_entry.set_text(initial_path)
        b_pick = Gtk.Button(label="Browse…")
        b_pick.connect("clicked", self._on_browse)
        frow.pack_start(self.path_entry, True, True, 0)
        frow.pack_start(b_pick, False, False, 0)
        box.pack_start(frow, False, False, 0)

        grid = Gtk.Grid(column_spacing=10, row_spacing=7)
        box.pack_start(grid, False, False, 0)

        def row(r: int, label: str, widget: Gtk.Widget) -> None:
            grid.attach(Gtk.Label(label=label, xalign=0), 0, r, 1, 1)
            grid.attach(widget, 1, r, 1, 1)

        self.spin_width = Gtk.SpinButton.new_with_range(10.0, 320.0, 5.0)
        self.spin_width.set_value(80.0)
        row(0, "Target width (mm):", self.spin_width)

        self.spin_colors = Gtk.SpinButton.new_with_range(2, 12, 1)
        self.spin_colors.set_value(6)
        row(1, "Max colors (PNG/JPG):", self.spin_colors)

        self.spin_angle = Gtk.SpinButton.new_with_range(-90.0, 90.0, 5.0)
        self.spin_angle.set_value(35.0)
        row(2, "Tatami fill angle (°):", self.spin_angle)

        self.spin_row = Gtk.SpinButton.new_with_range(0.25, 2.0, 0.02)
        self.spin_row.set_digits(2)
        self.spin_row.set_value(0.36)
        self.spin_row.set_tooltip_text("40wt thread: 0.35–0.38 mm for opaque fill; 0.42–0.45 mm for lighter/looser fill")
        row(3, "Fill row spacing (mm):", self.spin_row)

        self.spin_len = Gtk.SpinButton.new_with_range(1.0, 6.0, 0.1)
        self.spin_len.set_digits(1)
        self.spin_len.set_value(3.5)
        self.spin_len.set_tooltip_text("40wt tatami: 3.2–4.0 mm lays flatter and covers more fabric than short stitches")
        row(4, "Stitch length (mm):", self.spin_len)

        self.spin_pull = Gtk.SpinButton.new_with_range(0.0, 1.0, 0.05)
        self.spin_pull.set_digits(2)
        self.spin_pull.set_value(0.20)
        row(5, "Pull compensation (mm):", self.spin_pull)

        self.stroke_combo = Gtk.ComboBoxText()
        self.stroke_combo.append("2", "Satin Border")
        self.stroke_combo.append("1", "Triple Bean")
        self.stroke_combo.append("0", "Running Stitch")
        self.stroke_combo.set_active_id("2")
        row(6, "Outline / stroke stitch:", self.stroke_combo)

        self.spin_satin_w = Gtk.SpinButton.new_with_range(0.8, 8.0, 0.2)
        self.spin_satin_w.set_digits(1)
        self.spin_satin_w.set_value(2.0)
        row(7, "Satin outline width (mm):", self.spin_satin_w)

        self.chk_bg = Gtk.CheckButton(label="Auto-skip solid corner background (PNG/JPG)")
        self.chk_bg.set_active(True)
        box.pack_start(self.chk_bg, False, False, 0)

        self.chk_bg_holes = Gtk.CheckButton(label="Also skip enclosed background (counters in a/e/o, line-art gaps)")
        self.chk_bg_holes.set_active(True)
        box.pack_start(self.chk_bg_holes, False, False, 0)

        self.chk_lineart = Gtk.CheckButton(label="Line art / B&W ink & text (single ink color, drops gray halos)")
        self.chk_lineart.set_active(False)
        box.pack_start(self.chk_lineart, False, False, 0)

        self.chk_smart = Gtk.CheckButton(label="Auto-match stitch type (fine lines → Bean, text/leaves → Satin, large → Tatami)")
        self.chk_smart.set_active(True)
        box.pack_start(self.chk_smart, False, False, 0)

        self.chk_solid_base = Gtk.CheckButton(label="Sew solid background base (no holes punched under small emblems/stars)")
        self.chk_solid_base.set_active(True)
        box.pack_start(self.chk_solid_base, False, False, 0)

        self.chk_outline = Gtk.CheckButton(label="Add satin outline around filled regions")
        self.chk_outline.set_active(False)
        box.pack_start(self.chk_outline, False, False, 0)

        self.chk_underlay = Gtk.CheckButton(label="Add stabilizing underlay")
        self.chk_underlay.set_active(True)
        box.pack_start(self.chk_underlay, False, False, 0)

        self.chk_locks = Gtk.CheckButton(label="Add tie-in / tie-off lock stitches")
        self.chk_locks.set_active(True)
        box.pack_start(self.chk_locks, False, False, 0)

        self.show_all()

    def _on_browse(self, _btn) -> None:
        dlg = Gtk.FileChooserDialog(
            title="Select Artwork to Digitize",
            parent=self,
            action=Gtk.FileChooserAction.OPEN,
        )
        dlg.add_buttons(Gtk.STOCK_CANCEL, Gtk.ResponseType.CANCEL, Gtk.STOCK_OPEN, Gtk.ResponseType.OK)
        flt = Gtk.FileFilter()
        flt.set_name("Images & SVG")
        for pat in ("*.png", "*.jpg", "*.jpeg", "*.webp", "*.bmp", "*.svg", "*.PNG", "*.JPG", "*.SVG"):
            flt.add_pattern(pat)
        dlg.add_filter(flt)
        if dlg.run() == Gtk.ResponseType.OK:
            self.path = dlg.get_filename()
            self.path_entry.set_text(self.path)
        dlg.destroy()

    def build_layers(self) -> List[DesignLayer]:
        if not self.path:
            raise ValueError("Choose an image or SVG file first.")
        ext = os.path.splitext(self.path)[1].lower()
        target_w = self.spin_width.get_value()
        if ext == ".svg":
            regions = parse_svg(self.path, target_width_mm=target_w)
        else:
            regions = trace_image(
                self.path,
                target_width_mm=target_w,
                max_colors=int(self.spin_colors.get_value()),
                skip_corner_bg=self.chk_bg.get_active(),
                drop_enclosed_bg=self.chk_bg_holes.get_active(),
                line_art=self.chk_lineart.get_active(),
            )
        if not regions:
            raise ValueError("No stitchable shapes found in that file.")

        params = StitchParams(
            stitch_len=self.spin_len.get_value() * 10.0,
            row_spacing=self.spin_row.get_value() * 10.0,
            angle_deg=self.spin_angle.get_value(),
            stagger=0.33,
            satin_width=self.spin_satin_w.get_value() * 10.0,
            satin_density=max(4.0, self.spin_row.get_value() * 10.0),
            pull_comp=self.spin_pull.get_value() * 10.0,
            underlay=self.chk_underlay.get_active(),
            lock_stitches=self.chk_locks.get_active(),
        )
        stroke_mode = int(self.stroke_combo.get_active_id() or "2")
        add_outline = self.chk_outline.get_active()
        layers = regions_to_layers(
            regions,
            params,
            stroke_mode,
            add_outline,
            smart_auto=self.chk_smart.get_active(),
            solid_base=self.chk_solid_base.get_active(),
        )
        if not layers:
            raise ValueError("Shapes were too small to generate stitches at that target width.")
        return layers


_MODE_TO_TYPE = {0: "running", 1: "bean", 2: "satin"}
_TYPE_TO_MODE = {"running": 0, "bean": 1, "satin": 2}


def params_to_dict(params: StitchParams) -> dict:
    return {
        "stitch_len": float(params.stitch_len),
        "row_spacing": float(params.row_spacing),
        "angle_deg": float(params.angle_deg),
        "stagger": float(params.stagger),
        "satin_width": float(params.satin_width),
        "satin_density": float(params.satin_density),
        "pull_comp": float(params.pull_comp),
        "underlay": bool(params.underlay),
        "lock_stitches": bool(params.lock_stitches),
    }


def params_from_dict(d: dict) -> StitchParams:
    base = StitchParams()
    return StitchParams(
        stitch_len=float(d.get("stitch_len", base.stitch_len)),
        row_spacing=float(d.get("row_spacing", base.row_spacing)),
        angle_deg=float(d.get("angle_deg", base.angle_deg)),
        stagger=float(d.get("stagger", base.stagger)),
        satin_width=float(d.get("satin_width", base.satin_width)),
        satin_density=float(d.get("satin_density", base.satin_density)),
        pull_comp=float(d.get("pull_comp", base.pull_comp)),
        underlay=bool(d.get("underlay", base.underlay)),
        lock_stitches=bool(d.get("lock_stitches", base.lock_stitches)),
    )


def build_pattern_from_source(
    name: str,
    thread: Thread,
    source: dict,
) -> PatternHandle:
    """Generates stitches for a layer's stored vector `source` dict."""
    rings = [[(float(p[0]), float(p[1])) for p in ring] for ring in source.get("rings", [])]
    closed = bool(source.get("closed", True))
    st_type = str(source.get("stitch_type", "tatami"))
    params = params_from_dict(source.get("params", {}))
    add_outline = bool(source.get("add_outline", False))
    outline_mode = int(source.get("outline_mode", 2))

    pat = PatternHandle.new(name)
    if st_type == "applique":
        valid_outer = [r for r in rings if len(r) >= 3]
        if valid_outer:
            pat.gen_applique(valid_outer[0], (thread.r, thread.g, thread.b), params)
        # Preserve thread name/brand across the 3 applique stops
        cur_threads = pat.threads()
        for i in range(len(cur_threads)):
            pat.set_thread(
                i,
                Thread(
                    thread.r, thread.g, thread.b,
                    name=thread.name or name,
                    brand=thread.brand or "Digitized",
                    code=thread.code or f"AP{i+1}",
                ),
            )
    elif st_type in ("tatami", "satin_fill"):
        pat.set_thread(0, thread)
        if st_type == "satin_fill":
            pat.gen_satin_fill(rings, params)
        else:
            pat.gen_tatami(rings, params)
        if add_outline:
            for ring in rings:
                if len(ring) >= 3:
                    pat.gen_stroke(ring, closed=True, mode=outline_mode, params=params)
    elif st_type in ("centerline", "centerline_bean"):
        pat.set_thread(0, thread)
        pat.gen_centerline(rings, triple_bean=(st_type == "centerline_bean"), params=params)
    else:
        mode = _TYPE_TO_MODE.get(st_type, 2)
        pat.set_thread(0, thread)
        for ring in rings:
            if len(ring) >= 2:
                pat.gen_stroke(ring, closed=closed, mode=mode, params=params)
    return pat


def rebuild_layer_pattern(
    layer: DesignLayer,
    stitch_type: Optional[str] = None,
    add_outline: Optional[bool] = None,
    params_override: Optional[dict] = None,
) -> None:
    """Rebuilds a digitized layer losslessly while preserving thread color & transform."""
    if not layer.source:
        raise ValueError("This layer has no editable vector source.")
    if stitch_type is None:
        stitch_type = str(layer.source.get("stitch_type", "tatami"))
    rings = layer.source.get("rings", [])
    if stitch_type in ("tatami", "satin_fill", "centerline", "centerline_bean", "applique") and not (
        bool(layer.source.get("closed", True)) and any(len(r) >= 3 for r in rings)
    ):
        raise ValueError("Fills, centerlines, and appliqué require a closed shape.")

    threads = layer.pattern.threads()
    primary = threads[0] if threads else Thread(26, 148, 128, name=layer.name, brand="Digitized", code="DG01")
    layer.source["stitch_type"] = stitch_type
    if add_outline is not None:
        layer.source["add_outline"] = bool(add_outline)
    if params_override:
        p = dict(layer.source.get("params") or {})
        p.update(params_override)
        layer.source["params"] = p
    new_pat = build_pattern_from_source(layer.name, primary, layer.source)
    if new_pat.stats().stitch_count == 0:
        raise ValueError(f"Could not generate {stitch_type} stitches for this shape.")
    layer.pattern = new_pat


def _auto_stitch_type(reg: DigitizeRegion) -> str:
    """Chooses the right embroidery stitch from mean stroke thickness (`2 * Area / Perim`)."""
    w = reg.stroke_width_mm
    if w <= 0.0:
        return "tatami"
    # Multi-hole connected line-art (e.g., inked face + shirt) uses Tatami only if genuinely
    # thick/solid; otherwise crisp Centerline Triple-Bean avoids blowing spikes across holes.
    if len(reg.rings) > 3 and w < 2.2:
        return "centerline_bean"
    if len(reg.rings) > 3:
        return "tatami"
    if w < 0.65:
        return "centerline"       # hairline detail / tiny serif text -> crisp single run
    if w < 0.80:
        return "centerline_bean"  # ink line art / thin rings -> bold triple-bean
    if w < 5.2:
        return "satin_fill"       # medium strokes / lettering / laurel leaves -> glossy satin
    return "tatami"               # large solid fills -> staggered tatami


def _poly_area_abs(pts: list) -> float:
    n = len(pts)
    if n < 3:
        return 0.0
    s = 0.0
    for i in range(n):
        x0, y0 = pts[i]
        x1, y1 = pts[(i + 1) % n]
        s += x0 * y1 - x1 * y0
    return 0.5 * abs(s)


def regions_to_layers(
    regions: List[DigitizeRegion],
    params: StitchParams,
    stroke_mode: int = 2,
    add_outline: bool = False,
    smart_auto: bool = False,
    solid_base: bool = False,
) -> List[DesignLayer]:
    """Converts traced/parsed regions into LinStitch `DesignLayer` objects using Rust core."""
    # Optional patch optimization: keep the largest filled background layer completely solid
    # (no Swiss-cheese holes under stars/wreaths/text!) and stitch it FIRST underneath.
    base_idx: Optional[int] = None
    if solid_base and len(regions) >= 2:
        filled_cands = []
        for i, r in enumerate(regions):
            if r.filled and r.rings and len(r.rings) > 1:
                outer_a = _poly_area_abs(r.rings[0])
                holes_a = sum(_poly_area_abs(h) for h in r.rings[1:])
                net_a = outer_a - holes_a
                # Ignore thin hollow frames/borders (e.g., white patch borders) where net < 50% of outer!
                if outer_a >= 12000.0 and net_a >= 0.50 * outer_a:
                    filled_cands.append((i, outer_a))
        if filled_cands:
            base_idx = max(filled_cands, key=lambda t: t[1])[0]

    ordered = list(enumerate(regions))
    if base_idx is not None:
        ordered.sort(key=lambda t: 0 if t[0] == base_idx else 1)

    layers: List[DesignLayer] = []
    for idx, reg in ordered:
        r, g, b = reg.rgb
        thread = Thread(r, g, b, name=reg.name, brand="Digitized", code=f"DG{idx+1:02d}")
        rings = [reg.rings[0]] if (idx == base_idx and reg.rings) else reg.rings
        if not reg.filled:
            st_type = _MODE_TO_TYPE.get(int(stroke_mode), "satin")
        elif idx == base_idx:
            st_type = "tatami"
        elif smart_auto:
            st_type = _auto_stitch_type(reg)
        else:
            st_type = "tatami"
        source = {
            "rings": [[[float(p[0]), float(p[1])] for p in ring] for ring in rings],
            "closed": bool(reg.closed),
            "stitch_type": st_type,
            "params": params_to_dict(params),
            "add_outline": bool(add_outline) if (reg.filled and st_type in ("tatami", "satin_fill") and idx != base_idx) else False,
            "outline_mode": int(stroke_mode),
        }
        pat = build_pattern_from_source(reg.name, thread, source)
        if pat.stats().stitch_count > 0:
            layers.append(DesignLayer(name=reg.name, pattern=pat, visible=True, source=source))
    return layers
