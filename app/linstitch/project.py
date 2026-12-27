"""Native `.linstitch` JSON project serialization (lossless layers, threads, hoop)."""

import json
from dataclasses import dataclass
from typing import List, Tuple

from .core import PatternHandle, Thread
from .hoops import DEFAULT_HOOP_ID


@dataclass
class DesignLayer:
    name: str
    pattern: PatternHandle
    visible: bool = True

    def clone(self) -> "DesignLayer":
        return DesignLayer(name=self.name, pattern=self.pattern.clone(), visible=self.visible)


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
        layers.append(DesignLayer(name=name, pattern=pat, visible=bool(entry.get("visible", True))))
    return hoop_id, layers
