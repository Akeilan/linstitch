# LinStitch

Clean-room, Linux-native machine embroidery studio with a **Rust core** (`linstitch-core`) and **GTK3 / Cairo** UI.

Built strictly from public stitch-format specifications and original code—no proprietary software, assets, or reverse-engineered binaries.

## Features (v0.3 — Core Stitch Engine, Satin Fill & Digitizer)

- **Multi-format import & export** (pure Rust, zero external crates):
  - Tajima `.dst` (merges consecutive same-color layers to prevent phantom color changes; emits standard `3× (00 00 83)` trim sequences; header label matches export filename)
  - Brother / Baby Lock `.pes` (v1 writer; reads `#PESxxxx` + raw `.pec`)
  - Janome / Elna `.jef`
  - Melco / Bernina `.exp`
  - Pfaff / Husqvarna Viking `.vp3`
- **Native `.linstitch` project format** (lossless JSON layers, persistent source geometry, thread metadata, hoop choice)
- **Clean-room stitch generators & lock stitches:**
  - Running stitch, heavy triple-bean stitch, and centerline fine-line/text strokes (with crisp mini `+` dot fallback for tiny star/punctuation dots)
  - Satin column/border with smoothed normals, pull compensation, and center-run underlay
  - **Satin Fill** (`poly_satin.rs` + `satin_col.rs`): bisector-miter segmentation for clean lettering (`E`, `L`, `Y`, rings, leaves), exact continuous arc-length zigzag, adaptive short-stitch corner fanning, and automatic `9.0 mm` split for wide blocks
  - Rotated scanline tatami fill with hole exclusion, brick stagger, balanced row-end stitch lengths (avoids tiny end stubs), perpendicular lattice underlay, pull compensation, and serpentine span chaining
  - **40wt thread defaults:** `0.36 mm` tatami row spacing, `3.5 mm` stitch length, `1.30 mm` perpendicular lattice underlay, decoupled `0.42 mm` satin density (initial real-machine testing on Brother Skitch PP1)
  - 3-step appliqué sequencing (placement → `Stop` → tack-down → `Stop` → satin cover)
  - Removable basting box (`Add Basting Box` in Optimize panel)
  - 3-point tie-in / tie-off lock stitches (`0.4 mm` micro-anchors)
- **Image (PNG/JPG) & SVG → Stitch digitizer:**
  - Contrast-preserving k-means++ foreground quantization, solid corner/enclosed background removal, `Line Art / B&W ink` mode, `Auto-match stitch type` (fine lines → run/bean, leaves/text → satin fill, large → tatami), `Sew solid background base` (skips hollow frames), exact pixel-edge contour tracing, Douglas-Peucker + Chaikin smoothing, even-odd outer/hole grouping
  - Pure-Python SVG parser (`<g>`, `<path>` M/L/H/V/C/S/Q/A/Z, `<line>`, `<rect>`, `<circle>`, `<ellipse>`, `<polygon>`, `<polyline>`, transforms, fill & stroke colors, compound holes, automatic `stroke_width_mm` estimation)
  - Right-click **Stitch Type** context menu with persistent source geometry synced through transforms
- **Interactive hoop canvas:** rulers, drafting grid, standard machine hoops (`4×4"` to `9.5×14"`), out-of-hoop warning, realistic 3D-shaded stitch preview, contrast-aware black/white needle-puncture dots toggle, jump/trim overlay, zoom & pan, drag-to-move
- **Transforms with stitch recalculation:** resize with automatic long-stitch subdivision and micro-stitch pruning (preserving sharp corners), rotate, flip H/V, center in hoop
- **Thread palette & optimization:** per-block color picker, safe non-overlapping color sort, zero-length stitch cleanup, multi-layer merge (same-color aware) & flatten
- **Real-time stitch simulator:** Play/Pause (`Space`), rewind, scrub slider, `1×/5×/25×` speed + editable `SPM`, glowing needle crosshair
- **Undo / Redo** (`Ctrl+Z` / `Ctrl+Y`)
- **Built-in procedural demo designs:** *Solarpunk Leaf* and *Compass Rose*

## Build & Run

```bash
make core test
./run.sh
```

## Roadmap

- **Thread catalog matching:** Brother, Madeira, Isacord, Sulky, Robison-Anton, and Janome color suggestions with CIE Lab ΔE2000 matching + "My Spools" CSV import
- **Lettering / monogramming:** parametric satin stroke fonts + built-in arc/circle baselines
- **Interactive vector editing:** node editing & manual stitch angle guides
- **Further real-machine tuning:** test-sew refinement across `.pes`/`.jef`/`.vp3`/`.dst` formats (e.g., sub-pixel row distribution for diagonal tatami angles and border-corner bleed handling)
- **Packaging:** `.deb` + desktop entry for Solar

## License

MIT — Copyright (c) 2026 Akeilan
