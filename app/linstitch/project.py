"""Native `.linstitch` JSON project serialization (lossless layers, threads, hoop)."""

import copy
import json
import math
from dataclasses import dataclass
from typing import Any, Dict, List, Optional, Tuple

from .core import PatternHandle, Thread
from .hoops import DEFAULT_HOOP_ID

STITCH_TYPES: List[Tuple[str, str]] = [
    ("tatami", "Tatami Fill"),
    ("satin_fill", "Satin Fill"),
    ("centerline_bean", "Centerline Bean (Fine Lines)"),
    ("centerline", "Centerline Run (Fine Lines)"),
    ("satin", "Satin Border"),
    ("bean", "Triple Bean"),
    ("running", "Running Stitch"),
    ("applique", "Appliqué (3-step)"),
]
STITCH_TYPE_LABELS: Dict[str, str] = dict(STITCH_TYPES)


@dataclass
class DesignLayer:
    name: str
    pattern: PatternHandle
    visible: bool = True
    source: Optional[Dict[str, Any]] = None  # Editable vector geometry + stitch params

    def clone(self) -> "DesignLayer":
        return DesignLayer(
            name=self.name,
            pattern=self.pattern.clone(),
            visible=self.visible,
            source=copy.deepcopy(self.source) if self.source is not None else None,
        )

    def transform_source_translate(self, dx_u: float, dy_u: float) -> None:
        if not self.source or (dx_u == 0 and dy_u == 0):
            return
        self.source["rings"] = [
            [[p[0] + dx_u, p[1] + dy_u] for p in ring]
            for ring in self.source.get("rings", [])
        ]

    def transform_source_scale(self, sx: float, sy: float, cx: float, cy: float) -> None:
        if not self.source:
            return
        self.source["rings"] = [
            [[cx + (p[0] - cx) * sx, cy + (p[1] - cy) * sy] for p in ring]
            for ring in self.source.get("rings", [])
        ]

    def transform_source_rotate(self, deg: float, cx: float, cy: float) -> None:
        if not self.source or abs(deg) < 1e-6:
            return
        rad = math.radians(deg)
        co, si = math.cos(rad), math.sin(rad)
        self.source["rings"] = [
            [
                [cx + (p[0] - cx) * co - (p[1] - cy) * si, cy + (p[0] - cx) * si + (p[1] - cy) * co]
                for p in ring
            ]
            for ring in self.source.get("rings", [])
        ]
        params = self.source.get("params")
        if isinstance(params, dict):
            params["angle_deg"] = (float(params.get("angle_deg", 0.0)) + deg) % 180.0

    def transform_source_flip(self, horiz: bool, vert: bool, cx: float, cy: float) -> None:
        if not self.source:
            return
        self.source["rings"] = [
            [
                [
                    (2.0 * cx - p[0]) if horiz else p[0],
                    (2.0 * cy - p[1]) if vert else p[1],
                ]
                for p in ring
            ]
            for ring in self.source.get("rings", [])
        ]
        params = self.source.get("params")
        if isinstance(params, dict) and (horiz ^ vert):
            params["angle_deg"] = (-float(params.get("angle_deg", 0.0))) % 180.0

    def offset_source_rings(self, delta_mm: float) -> None:
        """Offsets vector rings by `delta_mm` (negative = inset/shrink, positive = outset/expand)."""
        if not self.source or abs(delta_mm) < 1e-4:
            return
        delta_u = float(delta_mm) * 10.0  # 0.1 mm internal units
        rings = self.source.get("rings", [])
        if not rings or not any(len(r) >= 3 for r in rings):
            raise ValueError("Offset requires a closed polygon shape.")

        # Prefer Shapely miter buffer for exact concave/hole handling when installed.
        try:
            from shapely.geometry import Polygon

            outer = [(float(p[0]), float(p[1])) for p in rings[0]]
            holes = [[(float(p[0]), float(p[1])) for p in h] for h in rings[1:] if len(h) >= 3]
            poly = Polygon(outer, holes)
            if not poly.is_valid:
                poly = poly.buffer(0)
            res = poly.buffer(delta_u, join_style=2, mitre_limit=3.0)
            if res.is_empty:
                raise ValueError(f"Offset {delta_mm:+.2f} mm collapsed this shape completely.")
            if res.geom_type == "MultiPolygon":
                res = max(res.geoms, key=lambda g: g.area)
            if res.geom_type != "Polygon" or res.area < 1.0:
                raise ValueError(f"Offset {delta_mm:+.2f} mm collapsed this shape completely.")
            new_rings = [[[float(x), float(y)] for x, y in list(res.exterior.coords)[:-1]]]
            for interior in res.interiors:
                if len(interior.coords) >= 4:
                    new_rings.append([[float(x), float(y)] for x, y in list(interior.coords)[:-1]])
            self.source["rings"] = new_rings
            return
        except ImportError:
            pass

        # Pure-Python fallback: signed-area normal miter offset (handles outer + holes).
        def _signed_area(pts: List[List[float]]) -> float:
            s = 0.0
            n = len(pts)
            for i in range(n):
                x0, y0 = pts[i]
                x1, y1 = pts[(i + 1) % n]
                s += x0 * y1 - x1 * y0
            return 0.5 * s

        def _offset_one(pts: List[List[float]], d: float) -> List[List[float]]:
            n = len(pts)
            if n < 3:
                return pts
            # Ensure outward normal points away from polygon interior
            ccw = _signed_area(pts) > 0
            out: List[List[float]] = []
            for i in range(n):
                p_prev = pts[(i - 1) % n]
                p_cur = pts[i]
                p_next = pts[(i + 1) % n]
                e1x, e1y = p_cur[0] - p_prev[0], p_cur[1] - p_prev[1]
                e2x, e2y = p_next[0] - p_cur[0], p_next[1] - p_cur[1]
                l1 = math.hypot(e1x, e1y) or 1.0
                l2 = math.hypot(e2x, e2y) or 1.0
                # Outward unit normals for each edge
                if ccw:
                    n1x, n1y = e1y / l1, -e1x / l1
                    n2x, n2y = e2y / l2, -e2x / l2
                else:
                    n1x, n1y = -e1y / l1, e1x / l1
                    n2x, n2y = -e2y / l2, e2x / l2
                bx, by = n1x + n2x, n1y + n2y
                bl = math.hypot(bx, by)
                if bl < 1e-6:
                    nx, ny, miter = n1x, n1y, 1.0
                else:
                    nx, ny = bx / bl, by / bl
                    dot = max(0.33, nx * n1x + ny * n1y)
                    miter = min(3.0, 1.0 / dot)
                out.append([p_cur[0] + nx * d * miter, p_cur[1] + ny * d * miter])
            return out

        new_rings = [_offset_one(rings[0], delta_u)]
        for h in rings[1:]:
            new_rings.append(_offset_one(h, -delta_u))
        self.source["rings"] = new_rings


def save_project(path: str, hoop_id: str, layers: List[DesignLayer]) -> None:
    payload = {
        "format": "linstitch-project",
        "version": 1,
        "hoop_id": hoop_id,
        "layers": [
            {
                "name": layer.name,
                "visible": layer.visible,
                "threads": [
                    {
                        "r": t.r, "g": t.g, "b": t.b,
                        "name": t.name, "brand": t.brand, "code": t.code,
                    }
                    for t in layer.pattern.threads()
                ],
                "stitches": [[x, y, c] for (x, y, c) in layer.pattern.stitches()],
                **({"source": layer.source} if layer.source is not None else {}),
            }
            for layer in layers
        ],
    }
    with open(path, "w", encoding="utf-8") as f:
        json.dump(payload, f, separators=(",", ":"))


def load_project(path: str) -> Tuple[str, List[DesignLayer]]:
    with open(path, "r", encoding="utf-8") as f:
        data = json.load(f)
    if data.get("format") != "linstitch-project":
        raise ValueError("Not a valid .linstitch project file")
    hoop_id = str(data.get("hoop_id") or DEFAULT_HOOP_ID)
    layers: List[DesignLayer] = []
    for entry in data.get("layers", []):
        name = str(entry.get("name") or "Layer")
        pat = PatternHandle.new(name)
        threads = [
            Thread(
                r=int(t.get("r", 0)) & 0xFF,
                g=int(t.get("g", 0)) & 0xFF,
                b=int(t.get("b", 0)) & 0xFF,
                name=str(t.get("name", "")),
                brand=str(t.get("brand", "LinStitch")),
                code=str(t.get("code", "")),
            )
            for t in entry.get("threads", [])
        ]
        pat.set_threads(threads)
        pts = [(int(s[0]), int(s[1]), int(s[2])) for s in entry.get("stitches", []) if len(s) == 3]
        pat.set_stitches(pts)
        src = entry.get("source")
        layers.append(
            DesignLayer(
                name=name,
                pattern=pat,
                visible=bool(entry.get("visible", True)),
                source=src if isinstance(src, dict) else None,
            )
        )
    return hoop_id, layers
