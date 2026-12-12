"""Keep only pairs differing at the source-proven character compression setting."""
from hashlib import file_digest
from shutil import copyfile
from zipfile import ZipFile

SETTINGS = "word/settings.xml"
OFF = b'<w:characterSpacingControl w:val="doNotCompress"/>'
ON = b'<w:characterSpacingControl w:val="compressPunctuation"/>'


def verify_spacing_candidate(baseline, candidate, output):
    with ZipFile(baseline) as a, ZipFile(candidate) as b:
        names = a.namelist()
        if len(names) != len(set(names)) or set(names) != set(b.namelist()) or len(names) != len(b.namelist()):
            raise ValueError("different or duplicate DOCX parts")
        if SETTINGS not in names:
            raise ValueError("missing DOCX settings part")
        for name in names:
            old, new = a.read(name), b.read(name)
            if name == SETTINGS:
                if old.count(OFF) != 1 or old.count(b"<w:characterSpacingControl") != 1 or old.replace(OFF, ON) != new:
                    raise ValueError("settings delta is not the one exact source-backed change")
            elif old != new:
                raise ValueError(f"unintended change in {name}")
    output.mkdir(exist_ok=False)
    ledger = []
    for src, name in ((baseline, "ndrc-linked-baseline.docx"), (candidate, "ndrc-dop-spacing.docx")):
        result = output / name
        copyfile(src, result)
        with result.open("rb") as f:
            ledger.append(f"{file_digest(f, 'sha256').hexdigest()}  {name}\n")
    (output / "SHA256SUMS.txt").write_text("".join(ledger), encoding="ascii", newline="\n")
    print("NDRC linked DOCX pair: only characterSpacingControl differs; ready for separate real-WPS validation")
