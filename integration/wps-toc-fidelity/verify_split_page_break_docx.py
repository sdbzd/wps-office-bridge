"""Before/after may differ only by one direct w:compat XML switch."""
from hashlib import file_digest
from shutil import copyfile
import xml.etree.ElementTree as ET
from zipfile import ZipFile

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
PART = "word/settings.xml"
FLAG_NAME = "splitPgBreakAndParaMark"
FLAG = b"<w:splitPgBreakAndParaMark/>"


def verify_split_page_break(baseline, candidate, output):
    with ZipFile(baseline) as a, ZipFile(candidate) as b:
        names = a.namelist()
        if len(names) != len(set(names)) or set(names) != set(b.namelist()) or len(names) != len(b.namelist()):
            raise ValueError("different or duplicate DOCX parts")
        for name in names:
            if name != PART and a.read(name) != b.read(name):
                raise ValueError(f"unexpected member delta: {name}")
        old, new = a.read(PART), b.read(PART)
        if FLAG_NAME.encode("ascii") in old or new.count(FLAG) != 1 or new.replace(FLAG, b"", 1) != old:
            raise ValueError("settings delta must be exactly one splitPgBreakAndParaMark On switch")
        root = ET.fromstring(new)
        nodes = root.findall(f"{W}compat/{W}{FLAG_NAME}")
        if len(nodes) != 1 or nodes[0].attrib or len(nodes[0]) or nodes[0].text:
            raise ValueError("the flag must be direct in w:compat")
    output.mkdir(exist_ok=False)
    ledger = []
    for src, name in ((baseline, "ndrc-split-page-break-baseline.docx"), (candidate, "ndrc-native-split-page-break.docx")):
        dest = output / name
        copyfile(src, dest)
        with dest.open("rb") as f:
            ledger.append(f"{file_digest(f, 'sha256').hexdigest()}  {name}\n")
    (output / "SHA256SUMS.txt").write_text("".join(ledger), encoding="ascii", newline="\n")
    print("Only one source-backed splitPgBreakAndParaMark changed in settings.xml")
