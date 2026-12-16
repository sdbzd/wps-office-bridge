# Windows converter RC1 candidate

This directory captures the exact supplemental source inputs used for the standalone, Windows x64 **portable** candidate. It is not a WordCraft build or a stable tag.

- Bridge upstream overlay stack: parent 2e30c8a73f130ab3d8abe4be5eb460f376367574.
- craft-libs revision: 823197fcff9ec689f6e09abca9d6976f64f06f84; Git tree 9b1a3e203f7e0acc67338901f9186f1b33c38258.
- Apply the Bridge craft-libs patch stack in repository order; then the supplemental patches in this order: checked.patch, empty.patch, copts.patch, layout-v2.patch, native-checked-preferred-width-v2.patch. Use git apply --check before each patch.
- checked_native_wps_export.rs is the isolated CLI driver; Cargo.lock captures the isolated driver dependency resolution, not the WordCraft workspace lock.
- Windows candidate executable SHA-256: 6640c79f98908783a09af762abcb30ffe358db60eddef71708609de9a7e58477.
- Windows candidate LIBUNWIND SHA-256: 507dba40b5c12e8d9c0b39b8ce745d53e37fcbda2d0cc5f5e769105610da4c12.
- Windows candidate ZIP SHA-256: fff6b09bd88600482a10b0d7a1512b6e35b8713a0ad21a86255a0fae2458b4ea (4,162,441 bytes).
- The optional Zhuhai wrapper is restricted to the validated input by SHA-256; it is not required for ordinary conversions. It never overwrites the input or an existing output.
- Real-machine WPS COM verification: 13 targeted table widths, width types, fixed-layout flags and row counts matched the native originals. Yantai 01 PDF raster matched at 100 dpi. Known residuals: Guang'an layout and blank trailing page; UJS table AutoFit/preferred width. No claim of general visual identity.
- Integration into WordCraft needs a separate Windows build and GUI import/export acceptance.
