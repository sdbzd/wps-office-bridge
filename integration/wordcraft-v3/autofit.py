"""Windows CLI regression: python autofit.py wordcraft-cli.exe ujs-paper.wps"""
import hashlib
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
import zipfile

UJS_SHA = "f8c4eb8cfa01f3c1bd5accfbe575a4b6cf5ed1bcdc6fe6864f9c3f7593997a80"
# a3ba2e32, Windows artifact 17286635913. Compare the whole body, including
# row properties, after undoing the sole permitted tblW change.
BASE_XML = "47140911db99798db5ea48d51d826faad7b748a2afee374f96cd9bbf682cb53c"
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"


def cases(data):
    # On this pinned file alone the 12 direct PAPX records fit in their FKP
    # sectors. Match AutoFit, table DXA and the start of the 6-cell TDefTable.
    sig = bytes.fromhex("153601 14f603d412 08d6880006")
    rows = [m.start() for m in re.finditer(re.escape(sig), data)]
    assert len(rows) == 12
    for i in rows:
        assert 72 <= i % 512 <= 512 - 306
        assert data[i-72:i-69] == bytes.fromhex("bd0000")  # cw=189, istd=0
        assert data[i-57:i-48] == bytes.fromhex("3a560b00 18f6030000")
    yield "native", data, True
    i = rows[5]
    for name, offset, value in [
        ("one-off", 2, 0), ("percent", 5, 2), ("different", 6, 0xd5),
        ("nonzero-after", -50, 1),
    ]:
        buf = bytearray(data)
        buf[i+offset] = value
        yield name, buf, False
    buf = bytearray(data)
    buf[i-53:i-48] = data[i+3:i+8]
    yield "duplicate", buf, False
    buf = bytearray(data)
    buf[i-57:i+8] = data[i+3:i+8] + data[i-57:i+3]
    yield "pre-style", buf, False
    buf = bytearray(data)
    for pos in rows:
        buf[pos+2] = 0
    yield "all-off", buf, False
    for name, start, end in [("missing-width", i+3, i+8), ("missing-autofit", i, i+3)]:
        # Remove only that sprm, retain a single alignment byte and leave the
        # FKP directory, sector allocation and all later records in place.
        buf = bytearray(data)
        buf[start:i+306] = data[end:i+306] + bytes(end-start)
        buf[i-72] -= (end-start) // 2
        yield name, buf, False


def check(xml, positive):
    tables = ET.fromstring(xml).findall(W + "body/" + W + "tbl")
    assert len(tables) == 3
    table = tables[2]
    assert table.find(".//" + W + "tblLayout") is None
    grid = [int(c.get(W + "w")) for c in table.find(W + "tblGrid")]
    assert grid == [774, 653, 806, 813, 905, 869]
    rows = table.findall(W + "tr")
    assert len(rows) == 12
    for row in rows:
        widths = row.findall(W + "tc/" + W + "tcPr/" + W + "tcW")
        assert [(c.get(W + "type"), int(c.get(W + "w"))) for c in widths] == [
            ("dxa", n) for n in (802, 674, 837, 837, 934, 909)]
    width = table.find(W + "tblPr/" + W + "tblW")
    typ, size = ("dxa", "4820") if positive else ("auto", "0")
    assert width.attrib == {W + "type": typ, W + "w": size}, width.attrib
    if positive:
        tag = b'<w:tblW w:w="4820" w:type="dxa"/>'
        assert xml.count(tag) == 1
        xml = xml.replace(tag, b'<w:tblW w:w="0" w:type="auto"/>')
    assert hashlib.sha256(xml).hexdigest() == BASE_XML, "other document.xml change"


if __name__ == "__main__":
    if sys.platform != "win32" or not __debug__:
        raise SystemExit("Run on Windows without -O")
    cli, fixture = [Path(s).resolve(strict=True) for s in sys.argv[1:]]
    source = fixture.read_bytes()
    assert hashlib.sha256(source).hexdigest() == UJS_SHA
    with tempfile.TemporaryDirectory(prefix="ujs-width-") as tmp:
        for name, data, positive in cases(source):
            src, dst = [Path(tmp) / (name + ext) for ext in (".wps", ".docx")]
            src.write_bytes(data)
            subprocess.run([cli, "convert", src, dst], cwd=tmp, check=True, timeout=90)
            assert src.read_bytes() == data
            with zipfile.ZipFile(dst) as pkg:
                assert pkg.testzip() is None
                xml = pkg.read("word/document.xml")
            check(xml, positive)
            print(name, "ok", hashlib.sha256(xml).hexdigest())
    assert fixture.read_bytes() == source
