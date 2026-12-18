# Windows integration candidate

Use `test/windows-integration-20261218` for the next combined Windows x64 acceptance build. The starting point is #77 (`5bbef01d`), which already contains #62–#67 and #69–#72/#74–#76 through the original #68 base. Only the later #68 independent corpus assertions (`8f644574`) are applied on top. The WordCraft, Craft Libraries and overlay pins are unchanged.

#73 remains a separate native-textbox test experiment; it is not enabled in the integrated GUI. The overlapping release helper is already present and is not copied again. Keep existing Draft branches as references, not additional integration builds.

Release gate: build the pinned Windows GUI and CLI, open a native WPS in the GUI, save to DOCX and reopen. Check known Futian/Yantai or Zhuhai layout against native WPS exports plus ordinary DOC and AutoFit controls. CI and a smoke test do not establish pixel parity. No changes to main, existing binaries, tags or release assets.
