# Native WPS table integration candidate

The six feature diffs and final review-guard diff apply to the exact craft-libs revision used by the WordCraft revision in `pins.tsv`. They cover external paragraph property records at table row ends, a common column grid, vertical merging, cell padding, vertical alignment, and a bounded subset of solid cell borders. The final guard reuses the document formatting-work budget and limits TC80 reinterpretation to complete, matching rows.

This candidate does not change the Bridge reader, WordCraft's shipped dependencies, native WPS writing, or the separate WordCraft application integration. The CI job tests only upstream binary/DOCX crates plus SHA-256-verified public native files through binary import → editable DOCX → reread. WPS Desktop visuals and end-to-end pagination remain separate.

Run with Python 3.12+, Git, curl, and the pinned crates' Rust toolchain:

    python integration/wps-table-fidelity/run.py

Pass a local directory of the same public samples as the sole argument to skip fetching them. The hashes are checked in either case. Nothing is packaged or published.
