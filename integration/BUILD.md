# WordCraft + WPSIO experimental build

This branch is independent of dot's library work. It checks out upstream WordCraft at the exact SHA in wordcraft.rev, with this repository beside it. Patches are applied in lexical order.

Scope of initial patch: register .wps for opening, validate the real Writer payload through wpsio::WriterSource, then delegate to the existing WordCraft binary or OOXML reader. Encrypted inputs retain the upstream password path. This is not yet a mapping of wpsio's full native layout or preserving edit APIs into the WordCraft document model. Native .wps export is intentionally not advertised; use Save As DOCX. No claim of WPS desktop visual parity.

CI builds Windows x64 first, with pinned upstream translations. Download the experimental artifact from Actions only after a successful run. No stable release or upstream push. The build metadata records both source revisions and the resolved Cargo.lock. Future patches must retain explicit scope and integration regression tests.
