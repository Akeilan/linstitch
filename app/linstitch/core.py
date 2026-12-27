"""ctypes bindings to the clean-room Rust `linstitch-core` shared library."""

import ctypes
from dataclasses import dataclass
from pathlib import Path
from typing import List, Optional, Tuple

CMD_STITCH = 0
CMD_JUMP = 1
CMD_TRIM = 2
CMD_COLOR_CHANGE = 3
CMD_STOP = 4
CMD_END = 5


class _CStitch(ctypes.Structure):
    _fields_ = [
        ("x", ctypes.c_int32),
        ("y", ctypes.c_int32),
        ("cmd", ctypes.c_uint8),
    ]


class _CStats(ctypes.Structure):
    _fields_ = [
        ("stitch_count", ctypes.c_size_t),
        ("jump_count", ctypes.c_size_t),
        ("trim_count", ctypes.c_size_t),
        ("color_changes", ctypes.c_size_t),
        ("color_blocks", ctypes.c_size_t),
        ("min_x", ctypes.c_int32),
        ("min_y", ctypes.c_int32),
        ("max_x", ctypes.c_int32),
        ("max_y", ctypes.c_int32),
        ("est_seconds", ctypes.c_double),
    ]


@dataclass
class Thread:
    r: int
    g: int
    b: int
    name: str = ""
    brand: str = "LinStitch"
    code: str = ""

    @property
    def rgb_float(self) -> Tuple[float, float, float]:
        return (self.r / 255.0, self.g / 255.0, self.b / 255.0)

    @property
    def hex(self) -> str:
        return f"#{self.r:02X}{self.g:02X}{self.b:02X}"


@dataclass
class Stats:
    stitch_count: int
    jump_count: int
    trim_count: int
    color_changes: int
    color_blocks: int
    min_x: int
    min_y: int
    max_x: int
    max_y: int
    est_seconds: float

    @property
    def width_mm(self) -> float:
        return max(0, self.max_x - self.min_x) / 10.0

    @property
    def height_mm(self) -> float:
        return max(0, self.max_y - self.min_y) / 10.0

    @property
    def center_mm(self) -> Tuple[float, float]:
        return ((self.min_x + self.max_x) / 20.0, (self.min_y + self.max_y) / 20.0)


def _find_library() -> Path:
    here = Path(__file__).resolve()
    repo = here.parents[2]
    candidates = [
        repo / "crates" / "linstitch-core" / "target" / "release" / "liblinstitch_core.so",
        repo / "crates" / "linstitch-core" / "target" / "debug" / "liblinstitch_core.so",
        here.parent / "liblinstitch_core.so",
    ]
    for p in candidates:
        if p.exists():
            return p
    raise FileNotFoundError(
        "Could not locate liblinstitch_core.so. Run `make core` in the LinStitch repo."
    )


def _load_lib() -> ctypes.CDLL:
    lib = ctypes.CDLL(str(_find_library()))
    vp = ctypes.c_void_p
    cp = ctypes.c_char_p
    sz = ctypes.c_size_t
    u8p = ctypes.POINTER(ctypes.c_uint8)

    lib.ls_last_error.restype = cp
    lib.ls_pattern_new.argtypes = [cp]
    lib.ls_pattern_new.restype = vp
    lib.ls_pattern_sample.argtypes = [ctypes.c_int]
    lib.ls_pattern_sample.restype = vp
    lib.ls_pattern_clone.argtypes = [vp]
    lib.ls_pattern_clone.restype = vp
    lib.ls_pattern_free.argtypes = [vp]
    lib.ls_pattern_load.argtypes = [cp]
    lib.ls_pattern_load.restype = vp
    lib.ls_pattern_save.argtypes = [vp, cp]
    lib.ls_pattern_save.restype = ctypes.c_int
    lib.ls_pattern_get_name.argtypes = [vp, cp, sz]
    lib.ls_pattern_set_name.argtypes = [vp, cp]
    lib.ls_pattern_stats.argtypes = [vp, ctypes.c_double]
    lib.ls_pattern_stats.restype = _CStats
    lib.ls_pattern_stitch_count.argtypes = [vp]
    lib.ls_pattern_stitch_count.restype = sz
    lib.ls_pattern_copy_stitches.argtypes = [vp, ctypes.POINTER(_CStitch), sz]
    lib.ls_pattern_copy_stitches.restype = sz
    lib.ls_pattern_set_stitches.argtypes = [vp, ctypes.POINTER(_CStitch), sz]
    lib.ls_pattern_push_stitch.argtypes = [vp, ctypes.c_int32, ctypes.c_int32, ctypes.c_uint8]
    lib.ls_pattern_thread_count.argtypes = [vp]
    lib.ls_pattern_thread_count.restype = sz
    lib.ls_pattern_get_thread.argtypes = [vp, sz, u8p, u8p, u8p, cp, sz, cp, sz, cp, sz]
    lib.ls_pattern_set_thread.argtypes = [vp, sz, ctypes.c_uint8, ctypes.c_uint8, ctypes.c_uint8, cp, cp, cp]
    lib.ls_pattern_clear_threads.argtypes = [vp]
    lib.ls_pattern_translate.argtypes = [vp, ctypes.c_int32, ctypes.c_int32]
    lib.ls_pattern_center.argtypes = [vp]
    lib.ls_pattern_rotate.argtypes = [vp, ctypes.c_double]
    lib.ls_pattern_flip_h.argtypes = [vp]
    lib.ls_pattern_flip_v.argtypes = [vp]
    lib.ls_pattern_scale.argtypes = [vp, ctypes.c_double, ctypes.c_double, ctypes.c_int, ctypes.c_int32, ctypes.c_int32]
    lib.ls_pattern_merge.argtypes = [vp, vp]
    lib.ls_pattern_color_sort.argtypes = [vp]
    lib.ls_pattern_color_sort.restype = sz
    lib.ls_pattern_remove_zero_stitches.argtypes = [vp]
    lib.ls_pattern_remove_zero_stitches.restype = sz
    return lib


_LIB: Optional[ctypes.CDLL] = None


def lib() -> ctypes.CDLL:
    global _LIB
    if _LIB is None:
        _LIB = _load_lib()
    return _LIB


def last_error() -> str:
    msg = lib().ls_last_error()
    return msg.decode("utf-8", "replace") if msg else "Unknown error"


class PatternHandle:
    """Managed wrapper around an opaque Rust `Pattern` pointer."""

    def __init__(self, ptr: int):
        if not ptr:
            raise RuntimeError(last_error())
        self._ptr = ptr

    def __del__(self):
        ptr = getattr(self, "_ptr", None)
        if ptr:
            lib().ls_pattern_free(ptr)
            self._ptr = None

    @classmethod
    def new(cls, name: str = "Untitled") -> "PatternHandle":
        return cls(lib().ls_pattern_new(name.encode("utf-8")))

    @classmethod
    def sample(cls, kind: int = 0) -> "PatternHandle":
        return cls(lib().ls_pattern_sample(int(kind)))

    @classmethod
    def load(cls, path: str) -> "PatternHandle":
        ptr = lib().ls_pattern_load(path.encode("utf-8"))
        if not ptr:
            raise RuntimeError(last_error())
        return cls(ptr)

    def clone(self) -> "PatternHandle":
        return PatternHandle(lib().ls_pattern_clone(self._ptr))

    def save(self, path: str) -> None:
        rc = lib().ls_pattern_save(self._ptr, path.encode("utf-8"))
        if rc != 0:
            raise RuntimeError(last_error())

    @property
    def name(self) -> str:
        buf = ctypes.create_string_buffer(256)
        lib().ls_pattern_get_name(self._ptr, buf, 256)
        return buf.value.decode("utf-8", "replace")

    @name.setter
    def name(self, value: str) -> None:
        lib().ls_pattern_set_name(self._ptr, value.encode("utf-8"))

    def stats(self, spm: float = 650.0) -> Stats:
        cs = lib().ls_pattern_stats(self._ptr, float(spm))
        return Stats(
            stitch_count=cs.stitch_count,
            jump_count=cs.jump_count,
            trim_count=cs.trim_count,
            color_changes=cs.color_changes,
            color_blocks=cs.color_blocks,
            min_x=cs.min_x,
            min_y=cs.min_y,
            max_x=cs.max_x,
            max_y=cs.max_y,
            est_seconds=cs.est_seconds,
        )

    def stitches(self) -> List[Tuple[int, int, int]]:
        n = lib().ls_pattern_stitch_count(self._ptr)
        if n == 0:
            return []
        arr = (_CStitch * n)()
        copied = lib().ls_pattern_copy_stitches(self._ptr, arr, n)
        return [(arr[i].x, arr[i].y, arr[i].cmd) for i in range(copied)]

    def set_stitches(self, pts: List[Tuple[int, int, int]]) -> None:
        n = len(pts)
        if n == 0:
            lib().ls_pattern_set_stitches(self._ptr, None, 0)
            return
        arr = (_CStitch * n)()
        for i, (x, y, cmd) in enumerate(pts):
            arr[i].x = int(x)
            arr[i].y = int(y)
            arr[i].cmd = int(cmd)
        lib().ls_pattern_set_stitches(self._ptr, arr, n)

    def threads(self) -> List[Thread]:
        n = lib().ls_pattern_thread_count(self._ptr)
        out = []
        for i in range(n):
            r = ctypes.c_uint8()
            g = ctypes.c_uint8()
            b = ctypes.c_uint8()
            nm = ctypes.create_string_buffer(128)
            br = ctypes.create_string_buffer(128)
            cd = ctypes.create_string_buffer(64)
            lib().ls_pattern_get_thread(
                self._ptr, i, ctypes.byref(r), ctypes.byref(g), ctypes.byref(b),
                nm, 128, br, 128, cd, 64,
            )
            out.append(
                Thread(
                    r=r.value, g=g.value, b=b.value,
                    name=nm.value.decode("utf-8", "replace"),
                    brand=br.value.decode("utf-8", "replace"),
                    code=cd.value.decode("utf-8", "replace"),
                )
            )
        return out

    def set_thread(self, idx: int, t: Thread) -> None:
        lib().ls_pattern_set_thread(
            self._ptr, idx, int(t.r), int(t.g), int(t.b),
            t.name.encode("utf-8"), t.brand.encode("utf-8"), t.code.encode("utf-8"),
        )

    def set_threads(self, threads: List[Thread]) -> None:
        lib().ls_pattern_clear_threads(self._ptr)
        for i, t in enumerate(threads):
            self.set_thread(i, t)

    def translate(self, dx: int, dy: int) -> None:
        lib().ls_pattern_translate(self._ptr, int(dx), int(dy))

    def center(self) -> None:
        lib().ls_pattern_center(self._ptr)

    def rotate(self, deg: float) -> None:
        lib().ls_pattern_rotate(self._ptr, float(deg))

    def flip_h(self) -> None:
        lib().ls_pattern_flip_h(self._ptr)

    def flip_v(self) -> None:
        lib().ls_pattern_flip_v(self._ptr)

    def scale(self, sx: float, sy: float, recalc: bool = True, min_len: int = 5, max_len: int = 70) -> None:
        lib().ls_pattern_scale(self._ptr, float(sx), float(sy), 1 if recalc else 0, int(min_len), int(max_len))

    def merge(self, other: "PatternHandle") -> None:
        lib().ls_pattern_merge(self._ptr, other._ptr)

    def color_sort(self) -> int:
        return int(lib().ls_pattern_color_sort(self._ptr))

    def remove_zero_stitches(self) -> int:
        return int(lib().ls_pattern_remove_zero_stitches(self._ptr))
