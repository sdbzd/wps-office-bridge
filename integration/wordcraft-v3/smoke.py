import hashlib, pathlib, subprocess, sys, tempfile, xml.etree.ElementTree as ET, zipfile

exe, public_fixture = [pathlib.Path(p).resolve(strict=True) for p in sys.argv[1:]]
data = public_fixture.read_bytes()
assert hashlib.sha256(data).hexdigest() == "8fdbc38af9f309f1d3d5a585e3861a5a27af05efc0d3a56d65ef3af5f0fbcbad"

def assert_native_settings(path, w):
    with zipfile.ZipFile(path) as z:
        assert z.testzip() is None
        settings = ET.fromstring(z.read("word/settings.xml"))
        assert settings.find(w + "defaultTabStop").get(w + "val") == "420", "native default tab interval was lost"
        # The exact Futian FIB has zero-length PlfLst and PlfLfo. Do not invent definitions.
        if "word/numbering.xml" in z.namelist():
            numbering = ET.fromstring(z.read("word/numbering.xml"))
            assert not list(numbering.iter(w + "abstractNum")) and not list(numbering.iter(w + "num")), "fabricated list definitions"


def convert(src, dst):
    return subprocess.run([str(exe), "convert", str(src), str(dst)], capture_output=True, timeout=75)

with tempfile.TemporaryDirectory(prefix="wordcraft-wps-v3-") as tmp:
    d = pathlib.Path(tmp)
    source = d / "real.WPS"
    source.write_bytes(data)
    out = d / "converted.docx"
    r = convert(source, out)
    assert r.returncode == 0, (r.returncode, r.stderr)
    assert source.read_bytes() == data
    w = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
    with zipfile.ZipFile(out) as z:
        assert z.testzip() is None
        tree = ET.fromstring(z.read("word/document.xml"))
    found = [t for t in tree.iter(w + "tbl") if len(t.findall(w + "tr")) == 13]
    assert len(found) == 1, "native fixture table did not reach .docx"
    props = found[0].find(w + "tblPr")
    assert props.find(w + "tblW").attrib == {w + "type": "dxa", w + "w": "14051"}
    assert props.find(w + "tblLayout").get(w + "type") == "fixed"
    assert_native_settings(out, w)
    reopened = d / "reopened.docx"
    r = convert(out, reopened)
    assert r.returncode == 0, (r.returncode, r.stderr)
    assert_native_settings(reopened, w)
    assert source.read_bytes() == data
    invalid = d / "fake.wps"
    invalid.write_bytes(b"not a native compound file")
    absent = d / "must-not-be-created.docx"
    r = convert(invalid, absent)
    assert r.returncode != 0 and not absent.exists() and b"WPS import" in r.stderr, (r.returncode, r.stderr)
    normal = d / "normal.txt"
    normal.write_text("usual import path", encoding="utf-8")
    r = convert(normal, d / "normal.docx")
    assert r.returncode == 0, (r.returncode, r.stderr)
print("Windows WordCraft CLI: exact native width/layout, 420-twip default tab, absent lists through fresh reopen, native-only rejection and normal import passed")
