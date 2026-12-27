"""Interactive GTK3 + Cairo embroidery hoop canvas with 3D-shaded stitch preview."""

import math
from typing import Callable, List, Optional, Tuple

import cairo
import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gtk

from .core import CMD_COLOR_CHANGE, CMD_JUMP, CMD_STITCH, CMD_TRIM
from .hoops import Hoop
from .project import DesignLayer


class HoopCanvas(Gtk.DrawingArea):
    def __init__(
        self,
        on_transform: Callable[[str], None],
        on_select: Callable[[int], None],
        on_context_menu: Optional[Callable[[int, Gdk.EventButton], None]] = None,
    ):
        super().__init__()
        self.set_can_focus(True)
        self.add_events(
            Gdk.EventMask.BUTTON_PRESS_MASK
            | Gdk.EventMask.BUTTON_RELEASE_MASK
            | Gdk.EventMask.POINTER_MOTION_MASK
            | Gdk.EventMask.SCROLL_MASK
        )
        self.on_transform = on_transform
        self.on_select = on_select
        self.on_context_menu = on_context_menu

        self.hoop: Optional[Hoop] = None
        self.layers: List[DesignLayer] = []
        self.selected_idx: int = -1
        self.show_3d: bool = True
        self.show_jumps: bool = True
        self.show_grid: bool = True
        self.show_dots: bool = True
        self.sim_limit: Optional[int] = None  # None = draw all stitches

        # View transform: pixels per mm, pan offset in mm
        self.px_per_mm: float = 3.2
        self.pan_x: float = 0.0
        self.pan_y: float = 0.0

        # Pointer interaction state
        self._drag_mode: Optional[str] = None
        self._drag_start_px = (0.0, 0.0)
        self._drag_last_mm = (0.0, 0.0)
        self._drag_moved = False

        self.connect("draw", self._on_draw)
        self.connect("scroll-event", self._on_scroll)
        self.connect("button-press-event", self._on_button_press)
        self.connect("button-release-event", self._on_button_release)
        self.connect("motion-notify-event", self._on_motion)

    def fit_hoop(self) -> None:
        if not self.hoop:
            return
        alloc = self.get_allocation()
        w = max(alloc.width, 400)
        h = max(alloc.height, 300)
        pad = 72.0
        sx = (w - pad) / max(self.hoop.width_mm, 10.0)
        sy = (h - pad) / max(self.hoop.height_mm, 10.0)
        self.px_per_mm = max(0.5, min(sx, sy) * 0.94)
        self.pan_x = 0.0
        self.pan_y = 0.0
        self.queue_draw()

    def _to_screen(self, x_mm: float, y_mm: float, w: float, h: float) -> Tuple[float, float]:
        return (
            w * 0.5 + (x_mm - self.pan_x) * self.px_per_mm,
            h * 0.5 + (y_mm - self.pan_y) * self.px_per_mm,
        )

    def _to_world_mm(self, sx: float, sy: float) -> Tuple[float, float]:
        alloc = self.get_allocation()
        return (
            (sx - alloc.width * 0.5) / self.px_per_mm + self.pan_x,
            (sy - alloc.height * 0.5) / self.px_per_mm + self.pan_y,
        )

    def _on_scroll(self, _widget, ev: Gdk.EventScroll) -> bool:
        if ev.direction == Gdk.ScrollDirection.UP:
            factor = 1.15
        elif ev.direction == Gdk.ScrollDirection.DOWN:
            factor = 1.0 / 1.15
        elif ev.direction == Gdk.ScrollDirection.SMOOTH:
            factor = 1.15 if ev.delta_y < 0 else (1.0 / 1.15)
        else:
            return False

        wx, wy = self._to_world_mm(ev.x, ev.y)
        self.px_per_mm = max(0.4, min(40.0, self.px_per_mm * factor))
        alloc = self.get_allocation()
        self.pan_x = wx - (ev.x - alloc.width * 0.5) / self.px_per_mm
        self.pan_y = wy - (ev.y - alloc.height * 0.5) / self.px_per_mm
        self.queue_draw()
        return True

    def _hit_layer(self, wx_mm: float, wy_mm: float) -> int:
        # Topmost visible layer whose bounding box contains pointer
        for i in range(len(self.layers) - 1, -1, -1):
            layer = self.layers[i]
            if not layer.visible:
                continue
            st = layer.pattern.stats()
            if st.stitch_count == 0:
                continue
            if (st.min_x / 10.0 - 2.0) <= wx_mm <= (st.max_x / 10.0 + 2.0) and (
                st.min_y / 10.0 - 2.0
            ) <= wy_mm <= (st.max_y / 10.0 + 2.0):
                return i
        return -1

    def _on_button_press(self, _widget, ev: Gdk.EventButton) -> bool:
        self.grab_focus()
        self._drag_start_px = (ev.x, ev.y)
        self._drag_moved = False
        if ev.button == 3:
            wx, wy = self._to_world_mm(ev.x, ev.y)
            hit = self._hit_layer(wx, wy)
            if hit >= 0 and self.on_context_menu is not None:
                if hit != self.selected_idx:
                    self.selected_idx = hit
                    self.on_select(hit)
                self.queue_draw()
                self.on_context_menu(hit, ev)
                return True
            self._drag_mode = "pan"
            self._drag_last_mm = (ev.x, ev.y)
            return True
        if ev.button == 2:
            self._drag_mode = "pan"
            self._drag_last_mm = (ev.x, ev.y)
            return True
        if ev.button == 1:
            wx, wy = self._to_world_mm(ev.x, ev.y)
            hit = self._hit_layer(wx, wy)
            if hit >= 0:
                if hit != self.selected_idx:
                    self.selected_idx = hit
                    self.on_select(hit)
                self._drag_mode = "move"
                self._drag_last_mm = (wx, wy)
            else:
                self._drag_mode = "pan"
                self._drag_last_mm = (ev.x, ev.y)
            self.queue_draw()
            return True
        return False

    def _on_motion(self, _widget, ev: Gdk.EventMotion) -> bool:
        if not self._drag_mode:
            return False
        if self._drag_mode == "pan":
            dx = ev.x - self._drag_last_mm[0]
            dy = ev.y - self._drag_last_mm[1]
            self.pan_x -= dx / self.px_per_mm
            self.pan_y -= dy / self.px_per_mm
            self._drag_last_mm = (ev.x, ev.y)
            self.queue_draw()
            return True
        if self._drag_mode == "move" and 0 <= self.selected_idx < len(self.layers):
            wx, wy = self._to_world_mm(ev.x, ev.y)
            dx_u = int(round((wx - self._drag_last_mm[0]) * 10.0))
            dy_u = int(round((wy - self._drag_last_mm[1]) * 10.0))
            if dx_u != 0 or dy_u != 0:
                if not self._drag_moved:
                    self.on_transform("begin_drag")
                    self._drag_moved = True
                self.layers[self.selected_idx].pattern.translate(dx_u, dy_u)
                self.layers[self.selected_idx].transform_source_translate(dx_u, dy_u)
                self._drag_last_mm = (
                    self._drag_last_mm[0] + dx_u / 10.0,
                    self._drag_last_mm[1] + dy_u / 10.0,
                )
                self.queue_draw()
            return True
        return False

    def _on_button_release(self, _widget, _ev: Gdk.EventButton) -> bool:
        moved = self._drag_moved
        mode = self._drag_mode
        self._drag_mode = None
        self._drag_moved = False
        if mode == "move" and moved:
            self.on_transform("end_drag")
        return True

    def _rounded_rect(self, cr: cairo.Context, x: float, y: float, w: float, h: float, r: float) -> None:
        r = min(r, w * 0.5, h * 0.5)
        cr.new_sub_path()
        cr.arc(x + w - r, y + r, r, -math.pi / 2, 0)
        cr.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
        cr.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
        cr.arc(x + r, y + r, r, math.pi, 3 * math.pi / 2)
        cr.close_path()

    def _on_draw(self, _widget, cr: cairo.Context) -> bool:
        alloc = self.get_allocation()
        w, h = float(alloc.width), float(alloc.height)

        # Studio backdrop
        cr.set_source_rgb(0.11, 0.12, 0.15)
        cr.rectangle(0, 0, w, h)
        cr.fill()

        out_of_hoop = False
        if self.hoop:
            hw = self.hoop.width_mm * 0.5
            hh = self.hoop.height_mm * 0.5
            for layer in self.layers:
                if not layer.visible:
                    continue
                st = layer.pattern.stats()
                if st.stitch_count > 0:
                    if (
                        st.min_x / 10.0 < -hw
                        or st.max_x / 10.0 > hw
                        or st.min_y / 10.0 < -hh
                        or st.max_y / 10.0 > hh
                    ):
                        out_of_hoop = True

            # Outer hoop plastic rim
            x0, y0 = self._to_screen(-hw - 8, -hh - 8, w, h)
            x1, y1 = self._to_screen(hw + 8, hh + 8, w, h)
            self._rounded_rect(cr, x0, y0, x1 - x0, y1 - y0, 14 * min(1.5, self.px_per_mm / 3.0))
            cr.set_source_rgb(0.20, 0.22, 0.26)
            cr.fill_preserve()
            cr.set_source_rgb(0.32, 0.35, 0.41)
            cr.set_line_width(1.5)
            cr.stroke()

            # Fabric sewing field
            fx0, fy0 = self._to_screen(-hw, -hh, w, h)
            fx1, fy1 = self._to_screen(hw, hh, w, h)
            self._rounded_rect(cr, fx0, fy0, fx1 - fx0, fy1 - fy0, 6 * min(1.5, self.px_per_mm / 3.0))
            cr.set_source_rgb(0.95, 0.94, 0.91)  # natural woven cream fabric
            cr.fill_preserve()
            if out_of_hoop:
                cr.set_source_rgb(0.90, 0.28, 0.26)
                cr.set_line_width(2.5)
            else:
                cr.set_source_rgb(0.55, 0.62, 0.58)
                cr.set_line_width(1.5)
            cr.stroke()

            # Subtle grid inside fabric
            if self.show_grid:
                cr.save()
                self._rounded_rect(cr, fx0, fy0, fx1 - fx0, fy1 - fy0, 6 * min(1.5, self.px_per_mm / 3.0))
                cr.clip()
                step_mm = 10.0 if self.px_per_mm >= 1.6 else 20.0
                start_x = -math.ceil(hw / step_mm) * step_mm
                gx = start_x
                while gx <= hw:
                    sx, _ = self._to_screen(gx, 0, w, h)
                    cr.set_source_rgba(0.18, 0.24, 0.22, 0.14 if abs(gx) > 0.01 else 0.35)
                    cr.set_line_width(0.8 if abs(gx) > 0.01 else 1.2)
                    cr.move_to(sx, fy0)
                    cr.line_to(sx, fy1)
                    cr.stroke()
                    gx += step_mm
                start_y = -math.ceil(hh / step_mm) * step_mm
                gy = start_y
                while gy <= hh:
                    _, sy = self._to_screen(0, gy, w, h)
                    cr.set_source_rgba(0.18, 0.24, 0.22, 0.14 if abs(gy) > 0.01 else 0.35)
                    cr.set_line_width(0.8 if abs(gy) > 0.01 else 1.2)
                    cr.move_to(fx0, sy)
                    cr.line_to(fx1, sy)
                    cr.stroke()
                    gy += step_mm
                cr.restore()

            # Center crosshair ticks
            cx, cy = self._to_screen(0, 0, w, h)
            cr.set_source_rgba(0.12, 0.50, 0.44, 0.65)
            cr.set_line_width(1.2)
            cr.move_to(cx - 8, cy)
            cr.line_to(cx + 8, cy)
            cr.move_to(cx, cy - 8)
            cr.line_to(cx, cy + 8)
            cr.stroke()

        # Draw stitches across visible layers (respecting simulator limit)
        remaining = self.sim_limit
        needle_pos: Optional[Tuple[float, float]] = None
        cr.set_line_cap(cairo.LINE_CAP_ROUND)
        cr.set_line_join(cairo.LINE_JOIN_ROUND)
        thread_w = max(0.75, min(3.4, self.px_per_mm * 0.40))

        for layer in self.layers:
            if not layer.visible:
                continue
            if remaining is not None and remaining <= 0:
                break
            threads = layer.pattern.threads()
            pts = layer.pattern.stitches()
            if not pts:
                continue

            color_idx = 0
            cur_rgb = threads[0].rgb_float if threads else (0.14, 0.45, 0.70)
            prev_xy: Optional[Tuple[float, float]] = None
            stitch_segs: List[Tuple[float, float, float, float]] = []
            stitch_pts: List[Tuple[float, float]] = []

            def flush_segs(
                segs: List[Tuple[float, float, float, float]],
                dots: List[Tuple[float, float]],
                rgb: Tuple[float, float, float],
            ) -> None:
                if not segs and not dots:
                    return
                r, g, b = rgb
                if segs:
                    if self.show_3d and self.px_per_mm >= 1.2:
                        # Drop shadow
                        cr.set_source_rgba(0.05, 0.05, 0.07, 0.28)
                        cr.set_line_width(thread_w + 0.9)
                        for x0, y0, x1, y1 in segs:
                            cr.move_to(x0 + 0.5, y0 + 0.8)
                            cr.line_to(x1 + 0.5, y1 + 0.8)
                        cr.stroke()
                        # Base twisted thread body
                        cr.set_source_rgb(r * 0.88, g * 0.88, b * 0.88)
                        cr.set_line_width(thread_w)
                        for x0, y0, x1, y1 in segs:
                            cr.move_to(x0, y0)
                            cr.line_to(x1, y1)
                        cr.stroke()
                        # Specular highlight sheen
                        cr.set_source_rgba(
                            min(1.0, r * 0.65 + 0.42),
                            min(1.0, g * 0.65 + 0.42),
                            min(1.0, b * 0.65 + 0.42),
                            0.48,
                        )
                        cr.set_line_width(max(0.45, thread_w * 0.34))
                        for x0, y0, x1, y1 in segs:
                            cr.move_to(x0, y0)
                            cr.line_to(x1, y1)
                        cr.stroke()
                    else:
                        cr.set_source_rgb(r, g, b)
                        cr.set_line_width(max(0.8, thread_w * 0.72))
                        for x0, y0, x1, y1 in segs:
                            cr.move_to(x0, y0)
                            cr.line_to(x1, y1)
                        cr.stroke()
                if self.show_dots and dots and self.px_per_mm >= 1.3:
                    luma = 0.299 * r + 0.587 * g + 0.114 * b
                    if luma < 0.42:
                        cr.set_source_rgba(1.0, 1.0, 1.0, 0.88)
                    else:
                        cr.set_source_rgba(0.0, 0.0, 0.0, 0.74)
                    dr = max(0.85, min(2.0, thread_w * 0.44))
                    for dx, dy in dots:
                        cr.new_sub_path()
                        cr.arc(dx, dy, dr, 0, 2 * math.pi)
                    cr.fill()
                segs.clear()
                dots.clear()

            for x, y, cmd in pts:
                sx, sy = self._to_screen(x / 10.0, y / 10.0, w, h)
                if cmd == CMD_STITCH:
                    if remaining is not None:
                        if remaining <= 0:
                            break
                        remaining -= 1
                    if prev_xy is not None:
                        stitch_segs.append((prev_xy[0], prev_xy[1], sx, sy))
                    stitch_pts.append((sx, sy))
                    prev_xy = (sx, sy)
                    needle_pos = (sx, sy)
                elif cmd == CMD_JUMP:
                    if self.show_jumps and prev_xy is not None:
                        flush_segs(stitch_segs, stitch_pts, cur_rgb)
                        cr.save()
                        cr.set_source_rgba(0.35, 0.35, 0.38, 0.42)
                        cr.set_line_width(0.8)
                        cr.set_dash([3.0, 3.0])
                        cr.move_to(prev_xy[0], prev_xy[1])
                        cr.line_to(sx, sy)
                        cr.stroke()
                        cr.restore()
                    prev_xy = (sx, sy)
                elif cmd == CMD_TRIM:
                    if self.show_jumps and prev_xy is not None:
                        flush_segs(stitch_segs, stitch_pts, cur_rgb)
                        cr.set_source_rgba(0.85, 0.35, 0.25, 0.65)
                        cr.set_line_width(1.1)
                        cr.arc(sx, sy, 2.5, 0, 2 * math.pi)
                        cr.stroke()
                    prev_xy = None
                elif cmd == CMD_COLOR_CHANGE:
                    flush_segs(stitch_segs, stitch_pts, cur_rgb)
                    color_idx += 1
                    if color_idx < len(threads):
                        cur_rgb = threads[color_idx].rgb_float
                    prev_xy = None
            flush_segs(stitch_segs, stitch_pts, cur_rgb)

        # Selected layer bounding box
        if 0 <= self.selected_idx < len(self.layers) and self.layers[self.selected_idx].visible:
            st = self.layers[self.selected_idx].pattern.stats()
            if st.stitch_count > 0:
                bx0, by0 = self._to_screen(st.min_x / 10.0, st.min_y / 10.0, w, h)
                bx1, by1 = self._to_screen(st.max_x / 10.0, st.max_y / 10.0, w, h)
                cr.save()
                cr.set_source_rgba(0.20, 0.72, 0.96, 0.92)
                cr.set_line_width(1.4)
                cr.set_dash([5.0, 4.0])
                cr.rectangle(bx0 - 3, by0 - 3, (bx1 - bx0) + 6, (by1 - by0) + 6)
                cr.stroke()
                cr.restore()
                # Corner handles
                cr.set_source_rgb(0.20, 0.72, 0.96)
                for hx, hy in ((bx0 - 3, by0 - 3), (bx1 + 3, by0 - 3), (bx0 - 3, by1 + 3), (bx1 + 3, by1 + 3)):
                    cr.rectangle(hx - 3, hy - 3, 6, 6)
                    cr.fill()

        # Live needle marker when simulator is active
        if self.sim_limit is not None and needle_pos is not None:
            nx, ny = needle_pos
            cr.set_source_rgba(1.0, 0.22, 0.32, 0.92)
            cr.set_line_width(1.8)
            cr.arc(nx, ny, 7.0, 0, 2 * math.pi)
            cr.stroke()
            cr.move_to(nx - 12, ny)
            cr.line_to(nx + 12, ny)
            cr.move_to(nx, ny - 12)
            cr.line_to(nx, ny + 12)
            cr.stroke()

        # Top ruler & bottom scale bar indicator
        self._draw_ruler(cr, w, h)
        return False

    def _draw_ruler(self, cr: cairo.Context, w: float, h: float) -> None:
        cr.set_source_rgba(0.08, 0.09, 0.11, 0.86)
        cr.rectangle(0, 0, w, 20)
        cr.rectangle(0, 20, 26, h - 20)
        cr.fill()
        cr.set_source_rgba(0.75, 0.78, 0.83, 0.75)
        cr.select_font_face("Sans", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size(9.5)

        step = 10.0 if self.px_per_mm >= 2.2 else 20.0 if self.px_per_mm >= 1.1 else 50.0
        min_x_mm, min_y_mm = self._to_world_mm(26, 20)
        max_x_mm, max_y_mm = self._to_world_mm(w, h)
        gx = math.floor(min_x_mm / step) * step
        while gx <= max_x_mm:
            sx, _ = self._to_screen(gx, 0, w, h)
            if sx >= 26:
                cr.move_to(sx, 14)
                cr.line_to(sx, 20)
                cr.stroke()
                cr.move_to(sx + 2, 11)
                cr.show_text(f"{int(gx)}")
            gx += step
        gy = math.floor(min_y_mm / step) * step
        while gy <= max_y_mm:
            _, sy = self._to_screen(0, gy, w, h)
            if sy >= 24:
                cr.move_to(20, sy)
                cr.line_to(26, sy)
                cr.stroke()
                cr.move_to(3, sy + 3)
                cr.show_text(f"{int(gy)}")
            gy += step
