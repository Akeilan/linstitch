# Clean-Room Embroidery Format Notes

All coordinates inside `linstitch-core` use **integer tenths of a millimeter (`0.1 mm`)**:
`10 units = 1 mm`, `+X` right, `+Y` down (screen convention; flipped on export where a format expects `+Y` up).

## Supported Formats (v0.1)

| Format | Extension | Brands / Notes | Units | Max Delta / Record | Color Data |
|---|---|---|---|---|---|
| **Tajima DST** | `.dst` | Universal commercial & home | `0.1 mm` | `±121` (`±12.1 mm`) | None (color stops only) |
| **Melco / Bernina EXP** | `.exp` | Bernina, Melco | `0.1 mm` | `±127` (`±12.7 mm`) | None (color stops only) |
| **Janome JEF** | `.jef` | Janome, Elna | `0.1 mm` | `±127` (`±12.7 mm`) | Index table (Janome palette) |
| **Brother PES (v1 + PEC)** | `.pes` | Brother, Baby Lock | `0.1 mm` | `±2047` (12-bit jump), `±63` (short stitch) | Index table (Brother 64-color palette) |
| **Pfaff / Husqvarna VP3** | `.vp3` | Husqvarna Viking, Pfaff | `0.1 mm` | `±127` (1-byte), `±32767` (long jump) | Embedded 24-bit RGB + strings |

## Clean-Room Implementation Rules

- No proprietary software (including Embrilliance), binaries, assets, or reverse-engineered code are used.
- Codecs are implemented from scratch from publicly documented binary format specifications.
- Long moves exceeding a format's maximum single-record delta are automatically split into intermediate `Jump` records.
- Exported stitch coordinates are centered around the design/hoop origin as expected by each format.
- Always run test-sews on scrap fabric with matching stabilizer before embroidering final garments.
