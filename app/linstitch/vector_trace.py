"""Clean-room PNG/JPG contour tracer and SVG vector parser for LinStitch digitizing.

Outputs ordered `DigitizeRegion` objects in centered `0.1 mm` integer-scale coordinates
ready for `linstitch-core` tatami, running, triple-bean, satin, or applique generation.
"""

from collections import deque
from dataclasses import dataclass, field
import math
import re
from typing import Dict, List, Optional, Tuple
import xml.etree.ElementTree as ET

import numpy as np
from PIL import Image

Pt = Tuple[float, float]


@dataclass
class DigitizeRegion:
    name: str
    rgb: Tuple[int, int, int]
    filled: bool
    rings: List[List[Pt]] = field(default_factory=list)  # outer + optional holes (for fill)
    closed: bool = True


# ---- Geometry helpers ----

def _poly_area(pts: List[Pt]) -> float:
    n = len(pts)
    if n < 3:
        return 0.0
    s = 0.0
    for i in range(n):
        x0, y0 = pts[i]
        x1, y1 = pts[(i + 1) % n]
        s += x0 * y1 - x1 * y0
    return 0.5 * s


def _point_in_poly(p: Pt, poly: List[Pt]) -> bool:
    px, py = p
    inside = False
    n = len(poly)
    for i in range(n):
        x0, y0 = poly[i]
        x1, y1 = poly[(i + 1) % n]
        if (y0 > py) != (y1 > py):
            x_int = x0 + (py - y0) * (x1 - x0) / (y1 - y0)
            if px < x_int:
                inside = not inside
    return inside


def _perp_dist(p: Pt, a: Pt, b: Pt) -> float:
    dx, dy = b[0] - a[0], b[1] - a[1]
    if dx == 0.0 and dy == 0.0:
        return math.hypot(p[0] - a[0], p[1] - a[1])
    t = max(0.0, min(1.0, ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy)))
    return math.hypot(p[0] - (a[0] + t * dx), p[1] - (a[1] + t * dy))


def _rdp(pts: List[Pt], eps: float) -> List[Pt]:
    if len(pts) <= 2:
        return pts
    # Iterative stack-based Douglas-Peucker (avoids recursion limit on large images)
    keep = [False] * len(pts)
    keep[0] = keep[-1] = True
    stack = [(0, len(pts) - 1)]
    while stack:
        lo, hi = stack.pop()
        if hi - lo <= 1:
            continue
        best_d = -1.0
        best_i = lo
        a, b = pts[lo], pts[hi]
        for i in range(lo + 1, hi):
            d = _perp_dist(pts[i], a, b)
            if d > best_d:
                best_d = d
                best_i = i
        if best_d > eps:
            keep[best_i] = True
            stack.append((lo, best_i))
            stack.append((best_i, hi))
    return [pts[i] for i, k in enumerate(keep) if k]


def _simplify_closed(loop: List[Pt], eps: float) -> List[Pt]:
    if len(loop) < 4:
        return loop
    # Split at farthest point from index 0 to preserve seam stability
    p0 = loop[0]
    far = max(range(1, len(loop)), key=lambda i: (loop[i][0] - p0[0]) ** 2 + (loop[i][1] - p0[1]) ** 2)
    a = _rdp(loop[: far + 1], eps)
    b = _rdp(loop[far:] + [loop[0]], eps)
    out = a[:-1] + b[:-1]
    return out if len(out) >= 3 else loop


def _chaikin_closed(pts: List[Pt], passes: int = 1) -> List[Pt]:
    cur = pts
    for _ in range(passes):
        if len(cur) < 3:
            break
        nxt: List[Pt] = []
        n = len(cur)
        for i in range(n):
            p0 = cur[i]
            p1 = cur[(i + 1) % n]
            nxt.append((0.75 * p0[0] + 0.25 * p1[0], 0.75 * p0[1] + 0.25 * p1[1]))
            nxt.append((0.25 * p0[0] + 0.75 * p1[0], 0.25 * p0[1] + 0.75 * p1[1]))
        cur = nxt
    return cur


# ---- Raster (PNG/JPG) tracer ----

def _trace_mask_loops(mask: np.ndarray) -> List[List[Pt]]:
    """Extracts closed directed boundary loops from a boolean 2D mask (exact pixel edges)."""
    h, w = mask.shape
    padded = np.zeros((h + 2, w + 2), dtype=bool)
    padded[1 : h + 1, 1 : w + 1] = mask

    # Directed edges along pixel boundaries keeping filled pixel on the right (screen Y down).
    adj: Dict[Tuple[int, int], List[Tuple[int, int]]] = {}

    def add_edge(a: Tuple[int, int], b: Tuple[int, int]) -> None:
        adj.setdefault(a, []).append(b)

    ys, xs = np.nonzero(padded)
    for y, x in zip(ys.tolist(), xs.tolist()):
        px, py = x - 1, y - 1
        if not padded[y - 1, x]:  # top edge -> right
            add_edge((px, py), (px + 1, py))
        if not padded[y, x + 1]:  # right edge -> down
            add_edge((px + 1, py), (px + 1, py + 1))
        if not padded[y + 1, x]:  # bottom edge -> left
            add_edge((px + 1, py + 1), (px, py + 1))
        if not padded[y, x - 1]:  # left edge -> up
            add_edge((px, py + 1), (px, py))

    loops: List[List[Pt]] = []
    while adj:
        start = next(iter(adj))
        if not adj[start]:
            del adj[start]
            continue
        cur = start
        loop: List[Pt] = []
        prev_dir: Optional[Tuple[int, int]] = None
        while True:
            outs = adj.get(cur)
            if not outs:
                break
            nxt = outs.pop()
            if not outs:
                del adj[cur]
            d = (nxt[0] - cur[0], nxt[1] - cur[1])
            if d != prev_dir:
                loop.append((float(cur[0]), float(cur[1])))
                prev_dir = d
            cur = nxt
            if cur == start:
                break
        if len(loop) >= 3:
            loops.append(loop)
    return loops


def _remove_corner_bg(rgba: np.ndarray, tol: int = 24) -> np.ndarray:
    """Flood-fills solid background connected to image corners into alpha=0."""
    h, w, _ = rgba.shape
    out = rgba.copy()
    corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)]
    rgb_c = [tuple(int(v) for v in out[y, x, :3]) for x, y in corners if out[y, x, 3] > 200]
    if len(rgb_c) < 2:
        return out
    # Pick dominant corner color
    ref = rgb_c[0]
    agree = sum(1 for c in rgb_c if max(abs(c[i] - ref[i]) for i in range(3)) <= tol)
    if agree < 2:
        return out

    rgb = out[:, :, :3].astype(np.int16)
    diff = np.max(np.abs(rgb - np.array(ref, dtype=np.int16)), axis=2)
    cand = (diff <= tol) & (out[:, :, 3] > 0)
    visited = np.zeros((h, w), dtype=bool)
    q = deque()
    for x, y in corners:
        if cand[y, x] and not visited[y, x]:
            visited[y, x] = True
            q.append((x, y))
    while q:
        x, y = q.popleft()
        out[y, x, 3] = 0
        for nx, ny in ((x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)):
            if 0 <= nx < w and 0 <= ny < h and not visited[ny, nx] and cand[ny, nx]:
                visited[ny, nx] = True
                q.append((nx, ny))
    return out


def _group_outer_and_holes(loops: List[List[Pt]]) -> List[List[List[Pt]]]:
    """Groups nested closed loops by even-odd containment depth into (outer + holes) sets."""
    if not loops:
        return []
    # Sort descending by absolute area so parents come before children
    items = sorted(((abs(_poly_area(l)), l) for l in loops), key=lambda t: t[0], reverse=True)
    polys = [l for _, l in items]
    n = len(polys)
    depths = [0] * n
    parents = [-1] * n
    for i in range(n):
        sample = polys[i][0]
        for j in range(i - 1, -1, -1):
            if _point_in_poly(sample, polys[j]):
                depths[i] = depths[j] + 1
                parents[i] = j
                break
    groups: Dict[int, List[List[Pt]]] = {}
    for i in range(n):
        if depths[i] % 2 == 0:
            groups[i] = [polys[i]]
    for i in range(n):
        if depths[i] % 2 == 1 and parents[i] in groups:
            groups[parents[i]].append(polys[i])
    return list(groups.values())


def trace_image(
    path: str,
    target_width_mm: float = 80.0,
    max_colors: int = 6,
    min_area_px: int = 18,
    skip_corner_bg: bool = True,
) -> List[DigitizeRegion]:
    img = Image.open(path).convert("RGBA")
    ow, oh = img.size
    if ow < 2 or oh < 2:
        raise ValueError("Image is too small to digitize")
    # Trace at a clean balanced resolution (fast + smooth contours)
    max_dim = 260
    scale = min(1.0, max_dim / max(ow, oh))
    tw = max(8, int(round(ow * scale)))
    th = max(8, int(round(oh * scale)))
    img = img.resize((tw, th), Image.Resampling.LANCZOS)
    rgba = np.array(img, dtype=np.uint8)
    if skip_corner_bg:
        rgba = _remove_corner_bg(rgba, tol=26)

    fg_mask = rgba[:, :, 3] >= 128
    if not np.any(fg_mask):
        return []

    # Quantize only foreground colors via median cut
    rgb_img = Image.fromarray(rgba[:, :, :3], mode="RGB")
    q_img = rgb_img.quantize(colors=max(2, min(16, int(max_colors))), method=Image.Quantize.MEDIANCUT)
    pal_flat = q_img.getpalette() or []
    idx_map = np.array(q_img, dtype=np.int32)
    idx_map[~fg_mask] = -1

    # Map pixel coords -> centered 0.1 mm coordinates
    mm_per_px = float(target_width_mm) / float(tw)
    u_per_px = mm_per_px * 10.0  # 0.1 mm units
    cx, cy = tw * 0.5, th * 0.5

    def to_units(pts: List[Pt]) -> List[Pt]:
        return [((x - cx) * u_per_px, (y - cy) * u_per_px) for x, y in pts]

    # Sort color clusters largest-first so background fills stitch first
    unique_ids, counts = np.unique(idx_map[idx_map >= 0], return_counts=True)
    order = sorted(zip(unique_ids.tolist(), counts.tolist()), key=lambda t: t[1], reverse=True)

    regions: List[DigitizeRegion] = []
    for cid, px_count in order:
        if px_count < min_area_px:
            continue
        r = pal_flat[cid * 3] if cid * 3 + 2 < len(pal_flat) else 128
        g = pal_flat[cid * 3 + 1] if cid * 3 + 2 < len(pal_flat) else 128
        b = pal_flat[cid * 3 + 2] if cid * 3 + 2 < len(pal_flat) else 128
        mask = idx_map == cid
        raw_loops = _trace_mask_loops(mask)
        simp_loops: List[List[Pt]] = []
        for lp in raw_loops:
            if abs(_poly_area(lp)) < max(4.0, float(min_area_px) * 0.5):
                continue
            s = _simplify_closed(lp, eps=0.85)
            s = _chaikin_closed(s, passes=1)
            s = _simplify_closed(s, eps=0.45)
            if len(s) >= 3:
                simp_loops.append(s)
        for grp in _group_outer_and_holes(simp_loops):
            rings_u = [to_units(r_pts) for r_pts in grp]
            regions.append(
                DigitizeRegion(
                    name=f"Color #{len(regions)+1}",
                    rgb=(int(r), int(g), int(b)),
                    filled=True,
                    rings=rings_u,
                    closed=True,
                )
            )
    return regions


# ---- Pure-Python SVG parser ----

_NAMED_COLORS: Dict[str, Tuple[int, int, int]] = {
    "black": (0, 0, 0), "white": (255, 255, 255), "red": (220, 40, 40),
    "green": (40, 140, 60), "blue": (36, 100, 200), "yellow": (240, 200, 30),
    "orange": (240, 130, 30), "purple": (130, 70, 175), "teal": (30, 150, 145),
    "cyan": (40, 190, 210), "magenta": (200, 50, 150), "pink": (240, 140, 175),
    "gray": (128, 128, 128), "grey": (128, 128, 128), "gold": (232, 182, 48),
    "brown": (130, 78, 42), "navy": (22, 44, 100), "lime": (90, 195, 50),
}


def _parse_color(s: Optional[str]) -> Optional[Tuple[int, int, int]]:
    if not s:
        return None
    s = s.strip().lower()
    if s in ("none", "transparent"):
        return None
    if s in _NAMED_COLORS:
        return _NAMED_COLORS[s]
    if s.startswith("#"):
        h = s[1:]
        if len(h) == 3:
            return (int(h[0] * 2, 16), int(h[1] * 2, 16), int(h[2] * 2, 16))
        if len(h) >= 6:
            return (int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16))
    m = re.match(r"rgb\s*\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)", s)
    if m:
        return (int(m.group(1)), int(m.group(2)), int(m.group(3)))
    return None


def _parse_style(el: ET.Element) -> Dict[str, str]:
    d: Dict[str, str] = {}
    st = el.attrib.get("style", "")
    for part in st.split(";"):
        if ":" in part:
            k, v = part.split(":", 1)
            d[k.strip().lower()] = v.strip()
    for k in ("fill", "stroke", "stroke-width"):
        if k in el.attrib:
            d[k] = el.attrib[k]
    return d


def _parse_transform(s: str) -> Tuple[float, float, float, float, float, float]:
    # 2x3 affine (a, b, c, d, e, f)
    mat = (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)

    def mul(m1, m2):
        a1, b1, c1, d1, e1, f1 = m1
        a2, b2, c2, d2, e2, f2 = m2
        return (
            a1 * a2 + c1 * b2,
            b1 * a2 + d1 * b2,
            a1 * c2 + c1 * d2,
            b1 * c2 + d1 * d2,
            a1 * e2 + c1 * f2 + e1,
            b1 * e2 + d1 * f2 + f1,
        )

    for fn, args in re.findall(r"(translate|scale|rotate|matrix)\s*\(([^)]*)\)", s or ""):
        nums = [float(v) for v in re.findall(r"[-+]?\d*\.?\d+(?:[eE][-+]?\d+)?", args)]
        if fn == "translate" and nums:
            mat = mul(mat, (1, 0, 0, 1, nums[0], nums[1] if len(nums) > 1 else 0))
        elif fn == "scale" and nums:
            sx = nums[0]
            sy = nums[1] if len(nums) > 1 else sx
            mat = mul(mat, (sx, 0, 0, sy, 0, 0))
        elif fn == "rotate" and nums:
            rad = math.radians(nums[0])
            co, si = math.cos(rad), math.sin(rad)
            if len(nums) >= 3:
                cx, cy = nums[1], nums[2]
                mat = mul(mat, (1, 0, 0, 1, cx, cy))
                mat = mul(mat, (co, si, -si, co, 0, 0))
                mat = mul(mat, (1, 0, 0, 1, -cx, -cy))
            else:
                mat = mul(mat, (co, si, -si, co, 0, 0))
        elif fn == "matrix" and len(nums) == 6:
            mat = mul(mat, tuple(nums))
    return mat


def _apply_mat(m, pts: List[Pt]) -> List[Pt]:
    a, b, c, d, e, f = m
    return [(a * x + c * y + e, b * x + d * y + f) for x, y in pts]


def _cubic(p0: Pt, p1: Pt, p2: Pt, p3: Pt, steps: int = 12) -> List[Pt]:
    out = []
    for i in range(1, steps + 1):
        t = i / steps
        mt = 1.0 - t
        x = mt**3 * p0[0] + 3 * mt**2 * t * p1[0] + 3 * mt * t**2 * p2[0] + t**3 * p3[0]
        y = mt**3 * p0[1] + 3 * mt**2 * t * p1[1] + 3 * mt * t**2 * p2[1] + t**3 * p3[1]
        out.append((x, y))
    return out


def _quad(p0: Pt, p1: Pt, p2: Pt, steps: int = 10) -> List[Pt]:
    out = []
    for i in range(1, steps + 1):
        t = i / steps
        mt = 1.0 - t
        x = mt**2 * p0[0] + 2 * mt * t * p1[0] + t**2 * p2[0]
        y = mt**2 * p0[1] + 2 * mt * t * p1[1] + t**2 * p2[1]
        out.append((x, y))
    return out


_PATH_TOK = re.compile(r"[MmLlHhVvCcSsQqZz]|[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?")


def _parse_path_d(d: str) -> List[Tuple[List[Pt], bool]]:
    toks = _PATH_TOK.findall(d or "")
    subpaths: List[Tuple[List[Pt], bool]] = []
    cur: List[Pt] = []
    x = y = sx = sy = 0.0
    prev_ctrl: Optional[Pt] = None
    cmd = ""
    i = 0

    def is_cmd(tok: str) -> bool:
        return len(tok) == 1 and tok.isalpha()

    while i < len(toks):
        if is_cmd(toks[i]):
            cmd = toks[i]
            i += 1
        elif not cmd:
            i += 1
            continue

        if cmd in ("M", "m"):
            if cur:
                subpaths.append((cur, False))
                cur = []
            nx, ny = float(toks[i]), float(toks[i + 1])
            i += 2
            if cmd == "m":
                nx += x; ny += y
            x, y = sx, sy = nx, ny
            cur.append((x, y))
            cmd = "l" if cmd == "m" else "L"
            prev_ctrl = None
        elif cmd in ("L", "l"):
            nx, ny = float(toks[i]), float(toks[i + 1])
            i += 2
            if cmd == "l":
                nx += x; ny += y
            x, y = nx, ny
            cur.append((x, y))
            prev_ctrl = None
        elif cmd in ("H", "h"):
            nx = float(toks[i]); i += 1
            x = x + nx if cmd == "h" else nx
            cur.append((x, y))
            prev_ctrl = None
        elif cmd in ("V", "v"):
            ny = float(toks[i]); i += 1
            y = y + ny if cmd == "v" else ny
            cur.append((x, y))
            prev_ctrl = None
        elif cmd in ("C", "c"):
            vals = [float(toks[i + k]) for k in range(6)]; i += 6
            if cmd == "c":
                p1 = (x + vals[0], y + vals[1])
                p2 = (x + vals[2], y + vals[3])
                p3 = (x + vals[4], y + vals[5])
            else:
                p1, p2, p3 = (vals[0], vals[1]), (vals[2], vals[3]), (vals[4], vals[5])
            cur.extend(_cubic((x, y), p1, p2, p3))
            x, y = p3
            prev_ctrl = p2
        elif cmd in ("S", "s"):
            vals = [float(toks[i + k]) for k in range(4)]; i += 4
            p1 = (2 * x - prev_ctrl[0], 2 * y - prev_ctrl[1]) if prev_ctrl else (x, y)
            if cmd == "s":
                p2 = (x + vals[0], y + vals[1])
                p3 = (x + vals[2], y + vals[3])
            else:
                p2, p3 = (vals[0], vals[1]), (vals[2], vals[3])
            cur.extend(_cubic((x, y), p1, p2, p3))
            x, y = p3
            prev_ctrl = p2
        elif cmd in ("Q", "q"):
            vals = [float(toks[i + k]) for k in range(4)]; i += 4
            if cmd == "q":
                p1 = (x + vals[0], y + vals[1])
                p2 = (x + vals[2], y + vals[3])
            else:
                p1, p2 = (vals[0], vals[1]), (vals[2], vals[3])
            cur.extend(_quad((x, y), p1, p2))
            x, y = p2
            prev_ctrl = p1
        elif cmd in ("Z", "z"):
            if cur:
                subpaths.append((cur, True))
                cur = []
            x, y = sx, sy
            prev_ctrl = None
            cmd = ""
        else:
            i += 1
    if cur:
        subpaths.append((cur, False))
    return subpaths


def parse_svg(path: str, target_width_mm: float = 80.0) -> List[DigitizeRegion]:
    tree = ET.parse(path)
    root = tree.getroot()
    raw_regions: List[DigitizeRegion] = []

    def walk(el: ET.Element, mat, style_in: Dict[str, str]) -> None:
        tag = el.tag.split("}")[-1].lower()
        st = dict(style_in)
        st.update(_parse_style(el))
        tf = _parse_transform(el.attrib.get("transform", ""))

        def mul(m1, m2):
            a1, b1, c1, d1, e1, f1 = m1
            a2, b2, c2, d2, e2, f2 = m2
            return (
                a1 * a2 + c1 * b2, b1 * a2 + d1 * b2,
                a1 * c2 + c1 * d2, b1 * c2 + d1 * d2,
                a1 * e2 + c1 * f2 + e1, b1 * e2 + d1 * f2 + f1,
            )

        cur_mat = mul(mat, tf)
        subpaths: List[Tuple[List[Pt], bool]] = []
        if tag == "g" or tag == "svg":
            for ch in el:
                walk(ch, cur_mat, st)
            return
        elif tag == "path":
            subpaths = _parse_path_d(el.attrib.get("d", ""))
        elif tag == "rect":
            rx = float(el.attrib.get("x", 0))
            ry = float(el.attrib.get("y", 0))
            rw = float(el.attrib.get("width", 0))
            rh = float(el.attrib.get("height", 0))
            if rw > 0 and rh > 0:
                subpaths = [([(rx, ry), (rx + rw, ry), (rx + rw, ry + rh), (rx, ry + rh)], True)]
        elif tag in ("circle", "ellipse"):
            cx = float(el.attrib.get("cx", 0))
            cy = float(el.attrib.get("cy", 0))
            if tag == "circle":
                rx = ry = float(el.attrib.get("r", 0))
            else:
                rx = float(el.attrib.get("rx", 0))
                ry = float(el.attrib.get("ry", 0))
            if rx > 0 and ry > 0:
                pts = [(cx + rx * math.cos(2 * math.pi * k / 48), cy + ry * math.sin(2 * math.pi * k / 48)) for k in range(48)]
                subpaths = [(pts, True)]
        elif tag in ("polygon", "polyline"):
            nums = [float(v) for v in re.findall(r"[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?", el.attrib.get("points", ""))]
            pts = [(nums[k], nums[k + 1]) for k in range(0, len(nums) - 1, 2)]
            if len(pts) >= 2:
                subpaths = [(pts, tag == "polygon")]

        if not subpaths:
            return

        fill_rgb = _parse_color(st.get("fill")) if "fill" in st else (0, 0, 0)
        stroke_rgb = _parse_color(st.get("stroke"))
        # Transform all subpaths
        xformed = [(_apply_mat(cur_mat, pts), cl) for pts, cl in subpaths if len(pts) >= 2]
        if fill_rgb is not None:
            closed_rings = [pts for pts, cl in xformed if (cl or len(pts) >= 3) and len(pts) >= 3]
            for grp in _group_outer_and_holes(closed_rings):
                raw_regions.append(
                    DigitizeRegion(
                        name=el.attrib.get("id") or f"Fill #{len(raw_regions)+1}",
                        rgb=fill_rgb,
                        filled=True,
                        rings=grp,
                        closed=True,
                    )
                )
        if stroke_rgb is not None:
            for pts, cl in xformed:
                raw_regions.append(
                    DigitizeRegion(
                        name=el.attrib.get("id") or f"Stroke #{len(raw_regions)+1}",
                        rgb=stroke_rgb,
                        filled=False,
                        rings=[pts],
                        closed=cl,
                    )
                )

    walk(root, (1, 0, 0, 1, 0, 0), {})
    if not raw_regions:
        return []

    # Scale & center to target_width_mm (in 0.1 mm units)
    all_x = [p[0] for r in raw_regions for ring in r.rings for p in ring]
    all_y = [p[1] for r in raw_regions for ring in r.rings for p in ring]
    min_x, max_x = min(all_x), max(all_x)
    min_y, max_y = min(all_y), max(all_y)
    w = max(max_x - min_x, 1e-4)
    cx = (min_x + max_x) * 0.5
    cy = (min_y + max_y) * 0.5
    scale = (target_width_mm * 10.0) / w

    out: List[DigitizeRegion] = []
    for r in raw_regions:
        rings = [[((p[0] - cx) * scale, (p[1] - cy) * scale) for p in ring] for ring in r.rings]
        out.append(DigitizeRegion(name=r.name, rgb=r.rgb, filled=r.filled, rings=rings, closed=r.closed))
    return out
