"""Reject every package difference except source-backed explicit fixed table layout."""
from hashlib import file_digest
import json
from shutil import copyfile
import xml.etree.ElementTree as ET
from zipfile import ZipFile

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
DOC = "word/document.xml"
# Independent exact-source audit of this test fixture; this is not a product selector.
EXPECTED = [{"table": 1, "rows": 22, "grid_twips": [677, 4373, 940, 920, 1110, 694],
             "before": "absent", "after": "fixed"}]


def verify_table_layout(baseline, candidate, output):
    with ZipFile(baseline) as a, ZipFile(candidate) as b:
        names = a.namelist()
        if len(names) != len(set(names)) or set(names) != set(b.namelist()) or len(names) != len(b.namelist()):
            raise ValueError("different or duplicate DOCX parts")
        for name in names:
            if name != DOC and a.read(name) != b.read(name):
                raise ValueError(f"unexpected package member delta: {name}")
        old, new = ET.fromstring(a.read(DOC)), ET.fromstring(b.read(DOC))
        old_tables, new_tables = list(old.iter(W + "tbl")), list(new.iter(W + "tbl"))
        if len(old_tables) != len(new_tables):
            raise ValueError("table count changed")
        delta = []
        for n, (before, after) in enumerate(zip(old_tables, new_tables), 1):
            a_props, b_props = before.find(W + "tblPr"), after.find(W + "tblPr")
            if a_props is None or b_props is None:
                continue
            x, y = a_props.findall(W + "tblLayout"), b_props.findall(W + "tblLayout")
            if not x and len(y) == 1 and y[0].attrib == {W + "type": "fixed"} and not len(y[0]) and not y[0].text and not y[0].tail:
                grid = [int(c.get(W + "w")) for c in before.findall(f"{W}tblGrid/{W}gridCol")]
                delta.append({"table": n, "rows": len(before.findall(W + "tr")), "grid_twips": grid,
                              "before": "absent", "after": "fixed"})
                b_props.remove(y[0])
        if delta != EXPECTED:
            raise ValueError(f"unexpected table layout changes: {delta}")
        if ET.tostring(old) != ET.tostring(new):
            raise ValueError("document changed outside the verified tblLayout addition")
    output.mkdir(exist_ok=False)
    (output / "TABLE_LAYOUT_CHANGES.json").write_text(json.dumps(delta, indent=2) + "\n", encoding="ascii", newline="\n")
    ledger = []
    for src, name in ((baseline, "ndrc-table-layout-baseline.docx"), (candidate, "ndrc-native-table-layout.docx")):
        dest = output / name
        copyfile(src, dest)
        with dest.open("rb") as f:
            ledger.append(f"{file_digest(f, 'sha256').hexdigest()}  {name}\n")
    (output / "SHA256SUMS.txt").write_text("".join(ledger), encoding="ascii", newline="\n")
    print(f"Only verified tblLayout additions: {delta}")
