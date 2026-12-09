# Native WPS dynamic contents (component tests only)

Independent candidate for Bridge issue #58. It does not change the existing WordCraft importer, table candidate, or application/release workflows. The scratch harness applies V3-only patches to unchanged `storytold/craft-libs` commit `4d175476c6d1f5edc677553509cf88e5178de228`. The terminal bookmark fallback omits both markers when an indexed main-story bookmark ends at the unrepresentable final CP, and avoids linking to that omitted target. It does not claim native terminal bookmark preservation.

Use Git, curl, Python 3.12+, and Rust/Cargo **1.95.0**:

```sh
python integration/wps-toc-fidelity/run.py
```

For a fully local test when the exact archive, samples, and Cargo dependencies are already cached:

```sh
python integration/wps-toc-fidelity/run.py --offline --archive /path/craft.tar.gz --fixtures /path/fixtures
```

The originals are only downloaded to a temporary directory. Fixtures are the [.wps attachment from the official NDRC page](https://www.ndrc.gov.cn/xxgk/zcfb/ghwb/202103/t20210323_1270124_ext.html), cached as `ndrc.wps`, and the existing repository’s official SHA-pinned `hbut-01.wps`. The exact pinned source archive, patched Rust sources and both fixtures are checked; changing any lock set or known hashes fails. This reuses the table integration’s isolated dependency-closure helper and the repository’s HTTPS-only sample downloader without modifying either.

The provenance for `oracle.json` is the independently read native piece-table UTF-8 text with field markers, plus canonical raw `SttbfBkmk`, `PlcfBkf` and `PlcfBkl` stream records from the same SHA-pinned WPS. The committed oracle stores only hashed cached entry text, ordered target digests, bookmark native CP spans and hashes, and reference normalized/serialized output digests. Its expected original NDRC body-outside-TOC text and hbut ordinary XML were checked against unmodified exact upstream, at both the initial export and the actual DOCX reread/export. Do not regenerate it from the candidate DOCX.

The harness runs the Binary/DOCX unit suites and checks both real outputs at both stages: 84 exact cached title/tab/page rows, 84 nested page references, 86 matching paired bookmark spans in native CP order, no visible field instruction leakage, no unbalanced complex fields, unchanged outside-TOC text, and identical hbut main XML. No Windows desktop, PDF rendering, public file retention, application packaging, release, or artifact upload is involved.


`--joint` runs the same gates after the seven size- and source-pinned table patches, then verifies the five table originals. It requires the initial native outside-text digest on both NDRC outputs and compares the ordinary document XML against the exact table-only control from the same run. The standalone mode remains independent. Synthetic boundary controls cover external PAPX ownership, preserving the real import budget during Prm inspection, and malformed TOC instruction bookmarks. Neither mode is a WPS Desktop visual or application acceptance test.
