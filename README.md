# LinStitch

Clean-room, Linux-native machine embroidery studio with a **Rust core** (`linstitch-core`) and **GTK3 / Cairo** UI.

Built strictly from public stitch-format specifications and original code—no proprietary software, assets, or reverse-engineered binaries.

## Features (v0.1 — Essentials Core)

- **Multi-format import & export** (pure Rust, zero external crates):
  - Tajima `.dst`
  - Brother / Baby Lock `.pes` (v1 writer; reads `#PESxxxx` + raw `.pec`)
  - Janome / Elna `.jef`
  - Melco / Bernina `.exp`
  - Pfaff / Husqvarna Viking `.vp3`
- **Native `.linstitch` project format** (lossless JSON layers, thread metadata, hoop choice)
- **Interactive hoop canvas:** rulers, drafting grid, standard machine hoops (`4×4"` to `9.5×14"`), out-of-hoop warning, realistic 3D-shaded stitch preview, jump/trim overlay, zoom & pan, drag-to-move
- **Transforms with stitch recalculation:** resize with automatic long-stitch subdivision and micro-stitch pruning (preserving sharp corners), rotate, flip H/V, center in hoop
- **Thread palette & optimization:** per-block color picker, safe non-overlapping color sort, zero-length stitch cleanup, multi-layer merge & flatten
- **Live stitch simulator:** Play/Pause (`Space`), rewind, scrub slider, speed control, glowing needle crosshair
- **Undo / Redo** (`Ctrl+Z` / `Ctrl+Y`)
- **Built-in procedural demo designs:** *Solarpunk Leaf* and *Compass Rose*

## Build & Run

```bash
make core test
./run.sh
```

## Roadmap

- **v0.2:** Lettering / monogramming (parametric satin stroke fonts + built-in arc/circle baselines)
- **v0.3:** Digitizing (*StitchArtist* tier): SVG / vector import into running, satin, and tatami fills with underlay, pull compensation, and tie-in/tie-off lock stitches
- **v0.4:** Real-machine test-sew tuning across vendor `.pes`/`.jef`/`.vp3`/`.dst` samples once hardware arrives
- **Packaging:** `.deb` + desktop entry for Solar

## License

MIT — Copyright (c) 2026 Akeilan
