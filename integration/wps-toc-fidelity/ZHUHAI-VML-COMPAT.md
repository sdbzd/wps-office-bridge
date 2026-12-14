# Zhuhai rounded flowchart, opt-in WPS compatibility probe

This is an editable DOCX experiment for a single verified original. It is neither a global switch to VML nor a parser change. The primary conversion still emits its original DOCX. The integration test additionally outputs zhuhai-03-wps-vml-compat.docx for the exact public original only (SHA-256 `9b2c0c78e25ba45f092fe36b44cd57f8d49f134ba5eadcb145dd0c87e20ee099`). Other inputs are rejected; unsupported drawing structures and relationship-bearing groups are rejected. The adapter preserves all text-box XML, relationships and other ZIP members, checks the source geometry profile, and never overwrites an existing output. It synthesizes VML directly from the converter's raw DrawingML, not from WPS Save As. The seven compound roundrect outlines are corroborated by native OfficeArt FOPT 0x01CD=2 and adjustment 0x0147=3600 for every native roundrect. Do not extrapolate the scope to unvalidated documents.

Run:
```text
python integration/wps-toc-fidelity/zhuhai_vml_compat.py original.wps converted.docx compat.docx
```

## Same-version WPS 12.1.0.29690, 144 DPI evidence

| Candidate | Whole page changed pixels vs native | Approval box + context crop | Text interior |
| --- | ---: | ---: | ---: |
| Raw converter, DrawingML | 78,191 | 11,064 | 8,264 |
| WPS Save As control, existing VML only | 59,943 | 2,382 | 0 |
| Diagnostic VML + one source-backed compound outline | 57,314 | 219 | 0 |
| Generated opt-in adapter, no Save As dependency | 41,847 | 219 | 0 |

Full VML-only candidate is not whole-page pixel identity. Crop coordinates x=420..960 and y=1250..1380 inclusive; text interior x=450..930 and y=1280..1348. The candidate kept the text fully editable; XML equality for all seven/sibling text stories is enforced by the adapter. One negative HBUT control refused conversion with no output on the Windows test host. Promotion requires keeping the general converter default untouched and validating the exact artifact produced by the integrated draft in WPS.
