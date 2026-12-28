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
    stroke_width_mm: float = 0.0  # Estimated average thickness (2 * Area / Perimeter)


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


def _chaikin_closed(pts: List[Pt], passes: int = 1, sharp_deg: float = 142.0) -> List[Pt]:
    """Corner-preserving Chaikin smoothing: keeps crisp vertices (letters, boxes) sharp
    while smoothing gradual curves (ovals, circles, swooshes)."""
    cur = pts
    cos_thresh = math.cos(math.radians(sharp_deg))
    for _ in range(passes):
        if len(cur) < 3:
            break
        n = len(cur)
        is_sharp = [False] * n
        for i in range(n):
            p_prev = cur[(i - 1) % n]
            p_cur = cur[i]
            p_next = cur[(i + 1) % n]
            v1x, v1y = p_prev[0] - p_cur[0], p_prev[1] - p_cur[1]
            v2x, v2y = p_next[0] - p_cur[0], p_next[1] - p_cur[1]
            l1 = math.hypot(v1x, v1y)
            l2 = math.hypot(v2x, v2y)
            if l1 > 1e-4 and l2 > 1e-4:
                # Interior angle < sharp_deg means cos(angle) > cos(sharp_deg).
                cos_a = max(-1.0, min(1.0, (v1x * v2x + v1y * v2y) / (l1 * l2)))
                if cos_a > cos_thresh:
                    is_sharp[i] = True
        nxt: List[Pt] = []
        for i in range(n):
            p0 = cur[i]
            p1 = cur[(i + 1) % n]
            if is_sharp[i]:
                nxt.append(p0)
            else:
                nxt.append((0.75 * p0[0] + 0.25 * p1[0], 0.75 * p0[1] + 0.25 * p1[1]))
            if not is_sharp[(i + 1) % n]:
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


def _quantize_fg_kmeans(
    rgba: np.ndarray, fg_mask: np.ndarray, max_colors: int
) -> Tuple[np.ndarray, List[Tuple[int, int, int]]]:
    """Contrast-preserving k-means++ quantizer for embroidery artwork.

    Unlike Pillow's `MEDIANCUT` (which wastes palette slots splitting a 90% solid
    background into near-identical shades while crushing a 5% high-contrast emblem),
    this seeds farthest distinct colors weighted by `distance^2 * sqrt(freq)` so
    small crisp logos, wreaths, stars, and lettering ALWAYS keep their exact color!
    """
    h, w = fg_mask.shape
    fg_rgb = rgba[fg_mask, :3].astype(np.float32)
    idx_map = np.full((h, w), -1, dtype=np.int32)
    if len(fg_rgb) == 0:
        return idx_map, []

    # Bin into 5-bit/channel histogram (32x32x32) to find real distinct color modes fast.
    q = (fg_rgb.astype(np.int32) >> 3)
    keys = (q[:, 0] << 10) | (q[:, 1] << 5) | q[:, 2]
    ukeys, ucounts = np.unique(keys, return_counts=True)
    order = np.argsort(ucounts)[::-1]
    max_bins = min(len(order), 128)
    top_keys = ukeys[order[:max_bins]]
    top_cnts = ucounts[order[:max_bins]].astype(np.float32)
    bin_rgb = np.stack(
        [
            ((top_keys >> 10) & 31) * 8 + 4,
            ((top_keys >> 5) & 31) * 8 + 4,
            (top_keys & 31) * 8 + 4,
        ],
        axis=1,
    ).astype(np.float32)

    k_max = max(2, min(16, int(max_colors)))
    # Seed 0 = dominant background/foreground color.
    seeds = [bin_rgb[0].copy()]
    min_d2 = np.sum((bin_rgb - seeds[0]) ** 2, axis=1)

    for _ in range(1, k_max):
        # Require the new color to be genuinely distinct (>= ~28 RGB distance away)
        # AND meaningful (at least 0.15% of foreground pixels or >= 15 px).
        min_freq = max(15.0, float(len(fg_rgb)) * 0.0015)
        valid = (min_d2 >= (28.0 ** 2)) & (top_cnts >= min_freq)
        if not np.any(valid):
            break
        scores = np.where(valid, min_d2 * np.sqrt(top_cnts), -1.0)
        best = int(np.argmax(scores))
        seeds.append(bin_rgb[best].copy())
        d2_new = np.sum((bin_rgb - seeds[-1]) ** 2, axis=1)
        min_d2 = np.minimum(min_d2, d2_new)

    centroids = np.stack(seeds, axis=0)  # (K, 3)

    # Fast sample-based k-means refinement (6 iterations).
    sample_count = min(len(fg_rgb), 16384)
    if sample_count < len(fg_rgb):
        sidx = np.linspace(0, len(fg_rgb) - 1, sample_count, dtype=int)
        samp = fg_rgb[sidx]
    else:
        samp = fg_rgb

    for _ in range(6):
        # Distance (S, K)
        d2 = np.sum((samp[:, None, :] - centroids[None, :, :]) ** 2, axis=2)
        labels = np.argmin(d2, axis=1)
        for ci in range(len(centroids)):
            m = labels == ci
            if np.any(m):
                centroids[ci] = np.mean(samp[m], axis=0)

    # Assign all foreground pixels in chunks (low memory, very fast in NumPy).
    fg_labels = np.empty(len(fg_rgb), dtype=np.int32)
    chunk = 32768
    for s in range(0, len(fg_rgb), chunk):
        e = min(len(fg_rgb), s + chunk)
        d2 = np.sum((fg_rgb[s:e, None, :] - centroids[None, :, :]) ** 2, axis=2)
        fg_labels[s:e] = np.argmin(d2, axis=1)
    idx_map[fg_mask] = fg_labels
    palette = [(int(round(c[0])), int(round(c[1])), int(round(c[2]))) for c in centroids]
    return idx_map, palette


def _region_stroke_width_mm(rings_u: List[List[Pt]]) -> float:
    """Estimates mean stroke thickness (mm) via `2 * net_area / total_perimeter`."""
    if not rings_u:
        return 0.0
    outer_a = abs(_poly_area(rings_u[0]))
    hole_a = sum(abs(_poly_area(h)) for h in rings_u[1:])
    net_a = max(0.0, outer_a - hole_a)
    perim = 0.0
    for r in rings_u:
        n = len(r)
        for i in range(n):
            perim += math.hypot(r[(i + 1) % n][0] - r[i][0], r[(i + 1) % n][1] - r[i][1])
    if perim < 1e-3:
        return 0.0
    return (2.0 * net_a / perim) / 10.0


def _detect_corner_bg_rgb(rgba: np.ndarray, tol: int = 26) -> Optional[Tuple[int, int, int]]:
    h, w, _ = rgba.shape
    corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)]
    rgb_c = [tuple(int(v) for v in rgba[y, x, :3]) for x, y in corners if rgba[y, x, 3] > 200]
    if len(rgb_c) < 2:
        return None
    ref = rgb_c[0]
    agree = sum(1 for c in rgb_c if max(abs(c[i] - ref[i]) for i in range(3)) <= tol)
    return ref if agree >= 2 else None


def trace_image(
    path: str,
    target_width_mm: float = 80.0,
    max_colors: int = 6,
    min_area_px: int = 12,
    skip_corner_bg: bool = True,
    drop_enclosed_bg: bool = False,
    line_art: bool = False,
) -> List[DigitizeRegion]:
    img = Image.open(path).convert("RGBA")
    ow, oh = img.size
    if ow < 2 or oh < 2:
        raise ValueError("Image is too small to digitize")
    # High-detail tracing resolution keeps 1–2 px ink lines and small serif text intact!
    max_dim = 640
    scale = min(1.0, max_dim / max(ow, oh))
    tw = max(8, int(round(ow * scale)))
    th = max(8, int(round(oh * scale)))
    img = img.resize((tw, th), Image.Resampling.LANCZOS)
    rgba = np.array(img, dtype=np.uint8)

    # Map pixel coords -> centered 0.1 mm coordinates
    mm_per_px = float(target_width_mm) / float(tw)
    u_per_px = mm_per_px * 10.0  # 0.1 mm units
    cx, cy = tw * 0.5, th * 0.5

    def to_units(pts: List[Pt]) -> List[Pt]:
        return [((x - cx) * u_per_px, (y - cy) * u_per_px) for x, y in pts]

    # Dedicated clean-room B&W Line Art & Text path:
    # Eliminates gray anti-alias halos and pale shading washes completely, leaving
    # razor-sharp single-color ink lines, solid shirts, and crisp serif/sans letters!
    if line_art:
        lum = (
            0.299 * rgba[:, :, 0].astype(np.float32)
            + 0.587 * rgba[:, :, 1].astype(np.float32)
            + 0.114 * rgba[:, :, 2].astype(np.float32)
        )
        fg_mask = (rgba[:, :, 3] >= 128) & (lum < 148.0)
        if not np.any(fg_mask):
            return []
        raw_loops = _trace_mask_loops(fg_mask)
        simp_loops: List[List[Pt]] = []
        eff_min = max(4.0, float(min_area_px) * 0.4)
        for lp in raw_loops:
            if abs(_poly_area(lp)) < eff_min:
                continue
            s = _simplify_closed(lp, eps=0.55)
            s = _chaikin_closed(s, passes=1, sharp_deg=142.0)
            s = _simplify_closed(s, eps=0.35)
            if len(s) >= 3:
                simp_loops.append(s)
        regions: List[DigitizeRegion] = []
        for grp in _group_outer_and_holes(simp_loops):
            rings_u = [to_units(r_pts) for r_pts in grp]
            sw_mm = _region_stroke_width_mm(rings_u)
            regions.append(
                DigitizeRegion(
                    name=f"Ink #{len(regions)+1}",
                    rgb=(24, 24, 28),
                    filled=True,
                    rings=rings_u,
                    closed=True,
                    stroke_width_mm=sw_mm,
                )
            )
        return regions

    bg_ref: Optional[Tuple[int, int, int]] = None
    if skip_corner_bg:
        bg_ref = _detect_corner_bg_rgb(rgba, tol=26)
        rgba = _remove_corner_bg(rgba, tol=26)
        if drop_enclosed_bg and bg_ref is not None:
            rgb_i = rgba[:, :, :3].astype(np.int16)
            diff_bg = np.max(np.abs(rgb_i - np.array(bg_ref, dtype=np.int16)), axis=2)
            rgba[diff_bg <= 26, 3] = 0

    fg_mask = rgba[:, :, 3] >= 128
    if not np.any(fg_mask):
        return []

    # Contrast-preserving k-means++ keeps rare high-contrast emblems (e.g., silver-white
    # UFP stars/wreaths on a huge navy blue flag) crisp without wasting slots on blue noise!
    idx_map, pal_list = _quantize_fg_kmeans(rgba, fg_mask, max_colors)
    pal_flat = [c for rgb in pal_list for c in rgb]

    # Sort color clusters largest-first so background fills stitch first
    unique_ids, counts = np.unique(idx_map[idx_map >= 0], return_counts=True)
    order = sorted(zip(unique_ids.tolist(), counts.tolist()), key=lambda t: t[1], reverse=True)

    # 1) Merge near-duplicate palette colors unconditionally (e.g. 3 slightly different
    #    blacks `(34,29,35)`, `(37,33,38)`, `(40,37,42)` from JPEG/WebP compression).
    if len(order) > 1:
        def _pal_rgb(cid: int) -> Tuple[int, int, int]:
            return (
                int(pal_flat[cid * 3]) if cid * 3 + 2 < len(pal_flat) else 128,
                int(pal_flat[cid * 3 + 1]) if cid * 3 + 2 < len(pal_flat) else 128,
                int(pal_flat[cid * 3 + 2]) if cid * 3 + 2 < len(pal_flat) else 128,
            )

        dedup: List[Tuple[int, Tuple[int, int, int]]] = []
        for cid, _cnt in order:
            rgb_c = _pal_rgb(cid)
            snap_to: Optional[int] = None
            for d_cid, d_rgb in dedup:
                if max(abs(rgb_c[k] - d_rgb[k]) for k in range(3)) <= 24:
                    snap_to = d_cid
                    break
            if snap_to is not None:
                idx_map[idx_map == cid] = snap_to
            else:
                dedup.append((cid, rgb_c))
        unique_ids, counts = np.unique(idx_map[idx_map >= 0], return_counts=True)
        order = sorted(zip(unique_ids.tolist(), counts.tolist()), key=lambda t: t[1], reverse=True)

    # 2) Collapse thin anti-aliased fringe clusters lying on the RGB line segment between
    #    two dominant colors (including the removed corner background color!), e.g. pink along
    #    red->white edges or mid-gray anti-alias halos along black ink->white paper edges.
    if len(order) > 1:
        def _pal_rgb2(cid: int) -> Tuple[int, int, int]:
            return (
                int(pal_flat[cid * 3]) if cid * 3 + 2 < len(pal_flat) else 128,
                int(pal_flat[cid * 3 + 1]) if cid * 3 + 2 < len(pal_flat) else 128,
                int(pal_flat[cid * 3 + 2]) if cid * 3 + 2 < len(pal_flat) else 128,
            )

        def _seg_dist(c: Tuple[int, int, int], a: Tuple[int, int, int], b: Tuple[int, int, int]) -> Tuple[float, float]:
            abx, aby, abz = b[0] - a[0], b[1] - a[1], b[2] - a[2]
            ab2 = abx * abx + aby * aby + abz * abz
            if ab2 < 1.0:
                return (math.sqrt((c[0] - a[0]) ** 2 + (c[1] - a[1]) ** 2 + (c[2] - a[2]) ** 2), 0.0)
            t = ((c[0] - a[0]) * abx + (c[1] - a[1]) * aby + (c[2] - a[2]) * abz) / ab2
            t_c = max(0.0, min(1.0, t))
            px, py, pz = a[0] + t_c * abx, a[1] + t_c * aby, a[2] + t_c * abz
            return (math.sqrt((c[0] - px) ** 2 + (c[1] - py) ** 2 + (c[2] - pz) ** 2), t_c)

        dominant: List[Tuple[int, int, Tuple[int, int, int]]] = []
        for cid, cnt in order:
            rgb_c = _pal_rgb2(cid)
            merged_to: Optional[int] = None
            for d_cid, d_cnt, d_rgb in dominant:
                max_diff = max(abs(rgb_c[k] - d_rgb[k]) for k in range(3))
                if max_diff <= 38 and cnt < d_cnt * 0.45:
                    merged_to = d_cid
                    break
            # 2) Anti-aliased blend lying on the line segment between two dominant colors.
            #    Use a tight threshold (18% of ink) when blending against `bg_ref` so real
            #    light-gray shading fills (like hair/beard) are NEVER swallowed into black ink!
            if merged_to is None and len(dominant) >= 1:
                best_d = 32.0
                endpoints = list(dominant) + ([(-1, 10**9, bg_ref)] if bg_ref is not None else [])
                for ia in range(len(endpoints)):
                    cid_a, cnt_a, rgb_a = endpoints[ia]
                    for ib in range(ia + 1, len(endpoints)):
                        cid_b, cnt_b, rgb_b = endpoints[ib]
                        if cid_a < 0 and cid_b < 0:
                            continue
                        is_bg_pair = cid_a < 0 or cid_b < 0
                        # For ink<->bg blends, require the cluster to be much smaller than the
                        # ink AND strictly inside the mid-gray anti-alias zone (`0.15 <= t <= 0.85`).
                        if is_bg_pair:
                            ink_cnt = cnt_b if cid_a < 0 else cnt_a
                            if cnt >= ink_cnt * 0.25:
                                continue
                            # Real light-gray fills sit very close to white (`t > 0.65` or `t < 0.35`);
                            # skip merging when the luminance differs greatly from the ink endpoint!
                            ink_rgb = rgb_b if cid_a < 0 else rgb_a
                            if max(abs(rgb_c[k] - ink_rgb[k]) for k in range(3)) > 95:
                                continue
                        elif cnt >= min(cnt_a, cnt_b) * 0.35:
                            continue
                        d_line, t = _seg_dist(rgb_c, rgb_a, rgb_b)
                        if d_line < best_d and 0.05 <= t <= 0.95:
                            best_d = d_line
                            if cid_a < 0:
                                merged_to = cid_b
                            elif cid_b < 0:
                                merged_to = cid_a
                            else:
                                merged_to = cid_a if t < 0.5 else cid_b
            if merged_to is not None:
                idx_map[idx_map == cid] = merged_to
            else:
                dominant.append((cid, cnt, rgb_c))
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
            s = _simplify_closed(lp, eps=0.72)
            s = _chaikin_closed(s, passes=1, sharp_deg=142.0)
            s = _simplify_closed(s, eps=0.40)
            if len(s) >= 3:
                simp_loops.append(s)
        for grp in _group_outer_and_holes(simp_loops):
            rings_u = [to_units(r_pts) for r_pts in grp]
            sw_mm = _region_stroke_width_mm(rings_u)
            regions.append(
                DigitizeRegion(
                    name=f"Color #{len(regions)+1}",
                    rgb=(int(r), int(g), int(b)),
                    filled=True,
                    rings=rings_u,
                    closed=True,
                    stroke_width_mm=sw_mm,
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
    for k in ("fill", "stroke", "stroke-width", "display", "visibility"):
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


def _arc_points(
    p0: Pt, rx: float, ry: float, x_rot_deg: float, large_arc: int, sweep: int, p1: Pt, max_steps: int = 24
) -> List[Pt]:
    """Converts an SVG elliptical arc (endpoint parameterization) into polyline points."""
    x1, y1 = p0
    x2, y2 = p1
    if (x1 == x2 and y1 == y2) or rx == 0.0 or ry == 0.0:
        return [p1]
    rx, ry = abs(rx), abs(ry)
    phi = math.radians(x_rot_deg % 360.0)
    cos_p, sin_p = math.cos(phi), math.sin(phi)
    dx2, dy2 = (x1 - x2) * 0.5, (y1 - y2) * 0.5
    x1p = cos_p * dx2 + sin_p * dy2
    y1p = -sin_p * dx2 + cos_p * dy2

    lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry)
    if lam > 1.0:
        s = math.sqrt(lam)
        rx *= s
        ry *= s

    rx2, ry2 = rx * rx, ry * ry
    x1p2, y1p2 = x1p * x1p, y1p * y1p
    num = max(0.0, rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2)
    den = max(1e-12, rx2 * y1p2 + ry2 * x1p2)
    coef = math.sqrt(num / den)
    if bool(large_arc) == bool(sweep):
        coef = -coef
    cxp = coef * (rx * y1p / ry)
    cyp = coef * (-ry * x1p / rx)
    cx = cos_p * cxp - sin_p * cyp + (x1 + x2) * 0.5
    cy = sin_p * cxp + cos_p * cyp + (y1 + y2) * 0.5

    def vec_angle(ux: float, uy: float, vx: float, vy: float) -> float:
        dot = ux * vx + uy * vy
        mag = max(1e-12, math.hypot(ux, uy) * math.hypot(vx, vy))
        ang = math.acos(max(-1.0, min(1.0, dot / mag)))
        return -ang if (ux * vy - uy * vx) < 0.0 else ang

    theta1 = vec_angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry)
    dtheta = vec_angle(
        (x1p - cxp) / rx, (y1p - cyp) / ry,
        (-x1p - cxp) / rx, (-y1p - cyp) / ry,
    )
    if not sweep and dtheta > 0:
        dtheta -= 2.0 * math.pi
    elif sweep and dtheta < 0:
        dtheta += 2.0 * math.pi

    steps = max(4, min(max_steps, int(math.ceil(abs(dtheta) / (math.pi / 12.0)))))
    out: List[Pt] = []
    for k in range(1, steps + 1):
        t = theta1 + dtheta * (k / steps)
        ct, st = math.cos(t), math.sin(t)
        px = cos_p * (rx * ct) - sin_p * (ry * st) + cx
        py = sin_p * (rx * ct) + cos_p * (ry * st) + cy
        out.append((px, py))
    return out


_PATH_TOK = re.compile(r"[MmLlHhVvCcSsQqAaZz]|[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?")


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

    def need(count: int) -> bool:
        return i + count <= len(toks) and all(not is_cmd(toks[i + k]) for k in range(count))

    while i < len(toks):
        if is_cmd(toks[i]):
            cmd = toks[i]
            i += 1
        elif not cmd:
            i += 1
            continue

        if cmd in ("M", "m"):
            if not need(2):
                break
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
            if not need(2):
                break
            nx, ny = float(toks[i]), float(toks[i + 1])
            i += 2
            if cmd == "l":
                nx += x; ny += y
            x, y = nx, ny
            cur.append((x, y))
            prev_ctrl = None
        elif cmd in ("H", "h"):
            if not need(1):
                break
            nx = float(toks[i]); i += 1
            x = x + nx if cmd == "h" else nx
            cur.append((x, y))
            prev_ctrl = None
        elif cmd in ("V", "v"):
            if not need(1):
                break
            ny = float(toks[i]); i += 1
            y = y + ny if cmd == "v" else ny
            cur.append((x, y))
            prev_ctrl = None
        elif cmd in ("C", "c"):
            if not need(6):
                break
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
            if not need(4):
                break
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
            if not need(4):
                break
            vals = [float(toks[i + k]) for k in range(4)]; i += 4
            if cmd == "q":
                p1 = (x + vals[0], y + vals[1])
                p2 = (x + vals[2], y + vals[3])
            else:
                p1, p2 = (vals[0], vals[1]), (vals[2], vals[3])
            cur.extend(_quad((x, y), p1, p2))
            x, y = p2
            prev_ctrl = p1
        elif cmd in ("A", "a"):
            if not need(7):
                break
            rx, ry, rot = float(toks[i]), float(toks[i + 1]), float(toks[i + 2])
            large_arc = int(float(toks[i + 3]))
            sweep = int(float(toks[i + 4]))
            nx, ny = float(toks[i + 5]), float(toks[i + 6])
            i += 7
            if cmd == "a":
                nx += x; ny += y
            cur.extend(_arc_points((x, y), rx, ry, rot, large_arc, sweep, (nx, ny)))
            x, y = nx, ny
            prev_ctrl = None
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
        if tag in ("defs", "clippath", "mask", "symbol", "lineargradient", "radialgradient", "pattern", "title", "desc", "metadata", "style"):
            return
        st = dict(style_in)
        st.update(_parse_style(el))
        if st.get("display", "").lower() == "none" or st.get("visibility", "").lower() == "hidden":
            return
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
        elif tag == "line":
            x1 = float(el.attrib.get("x1", 0))
            y1 = float(el.attrib.get("y1", 0))
            x2 = float(el.attrib.get("x2", 0))
            y2 = float(el.attrib.get("y2", 0))
            subpaths = [([(x1, y1), (x2, y2)], False)]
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
        out.append(
            DigitizeRegion(
                name=r.name,
                rgb=r.rgb,
                filled=r.filled,
                rings=rings,
                closed=r.closed,
                stroke_width_mm=_region_stroke_width_mm(rings) if r.filled else 0.0,
            )
        )
    return out
