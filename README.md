# LinStitch

Clean-room, Linux-native machine embroidery studio with a **Rust core** (`linstitch-core`) and **GTK3 / Cairo** UI.

Built strictly from public stitch-format specifications and original code—no proprietary software, assets, or reverse-engineered binaries.

## Features (v0.2 / v0.3 — Core Stitch Engine & Digitizer)

- **Multi-format import & export** (pure Rust, zero external crates):
  - Tajima `.dst`
  - Brother / Baby Lock `.pes` (v1 writer; reads `#PESxxxx` + raw `.pec`)
  - Janome / Elna `.jef`
  - Melco / Bernina `.exp`
  - Pfaff / Husqvarna Viking `.vp3`
- **Native `.linstitch` project format** (lossless JSON layers, thread metadata, hoop choice)
- **Clean-room stitch generators & lock stitches:**
  - Running stitch & heavy triple-bean stitch
  - Satin column/border with smoothed normals, pull compensation, and center-run underlay
  - Rotated scanline tatami fill with hole exclusion, brick stagger, perpendicular lattice underlay, pull compensation, and serpentine span chaining
  - 3-step appliqué sequencing (placement → `Stop` → tack-down → `Stop` → satin cover)
  - Removable basting box (`Add Basting Box` in Optimize panel)
  - 3-point tie-in / tie-off lock stitches (`0.4 mm` micro-anchors)
- **Image (PNG/JPG) & SVG → Stitch digitizer:**
  - Solid corner-background auto-removal, median-cut color quantization, exact pixel-edge contour tracing, Douglas-Peucker + Chaikin smoothing, even-odd outer/hole grouping
  - Pure-Python SVG parser (`<g>`, `<path>` M/L/H/V/C/S/Q/Z, `<rect>`, `<circle>`, `<ellipse>`, `<polygon>`, `<polyline>`, transforms, fill & stroke colors, compound holes)
  - Configurable target width, colors, fill angle, row spacing, stitch length, pull compensation, outline mode, underlay, and lock stitches
- **Interactive hoop canvas:** rulers, drafting grid, standard machine hoops (`4×4"` to `9.5×14"`), out-of-hoop warning, realistic 3D-shaded stitch preview, contrast-aware black/white needle-puncture dots toggle, jump/trim overlay, zoom & pan, drag-to-move
- **Transforms with stitch recalculation:** resize with automatic long-stitch subdivision and micro-stitch pruning (preserving sharp corners), rotate, flip H/V, center in hoop
- **Thread palette & optimization:** per-block color picker, safe non-overlapping color sort, zero-length stitch cleanup, multi-layer merge & flatten
- **Real-time stitch simulator:** Play/Pause (`Space`), rewind, scrub slider, `1×/5×/25×` speed + editable `SPM`, glowing needle crosshair
- **Undo / Redo** (`Ctrl+Z` / `Ctrl+Y`)
- **Built-in procedural demo designs:** *Solarpunk Leaf* and *Compass Rose*

## Build & Run

```bash
make core test
./run.sh
```

## Roadmap

- **v0.4:** Lettering / monogramming (parametric satin stroke fonts + built-in arc/circle baselines)
- **v0.5:** Interactive vector node editing & manual stitch angle guides
- **v0.6:** Real-machine test-sew tuning across vendor `.pes`/`.jef`/`.vp3`/`.dst` samples once hardware arrives
- **Packaging:** `.deb` + desktop entry for Solar

## License

MIT — Copyright (c) 2026 Akeilan
