"""Standard embroidery machine hoop definitions (sizes in millimeters)."""

from dataclasses import dataclass


@dataclass(frozen=True)
class Hoop:
    id: str
    name: str
    width_mm: float
    height_mm: float


HOOPS = [
    Hoop("4x4", "100 × 100 mm (4×4\")", 100.0, 100.0),
    Hoop("5x7", "130 × 180 mm (5×7\")", 130.0, 180.0),
    Hoop("140x200", "140 × 200 mm (5.5×7.9\")", 140.0, 200.0),
    Hoop("6x10", "160 × 260 mm (6×10\")", 160.0, 260.0),
    Hoop("8x8", "200 × 200 mm (8×8\")", 200.0, 200.0),
    Hoop("8x12", "200 × 300 mm (8×12\")", 200.0, 300.0),
    Hoop("9.5x14", "240 × 360 mm (9.5×14\")", 240.0, 360.0),
]

DEFAULT_HOOP_ID = "5x7"


def hoop_by_id(hoop_id: str) -> Hoop:
    for h in HOOPS:
        if h.id == hoop_id:
            return h
    return HOOPS[1]
