"""Strict A/B validation for the independently pinned native-DXA lane."""
from pathlib import Path
from subprocess import run
from xml.etree import ElementTree as ET
from zipfile import ZipFile
from hashlib import sha256
import shutil

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
LAYOUT = W + "tblLayout"
BALANCE = W + "balanceSingleByteDoubleByteWidth"
EXPECTED = {"word/document.xml", "word/settings.xml"}


def inspect(base: Path, candidate: Path, is_target: bool):
    if not is_target:
        assert base.read_bytes() == candidate.read_bytes(), base.name
        return
    with ZipFile(base) as before, ZipFile(candidate) as after:
        assert before.namelist() == after.namelist()
        assert {n for n in before.namelist() if before.read(n) != after.read(n)} == EXPECTED
        db, da = [ET.fromstring(z.read("word/document.xml")) for z in (before, after)]
        assert not db.findall(".//" + LAYOUT)
        node, = da.findall(".//" + LAYOUT)
        assert node.attrib == {W + "type": "fixed"} and len(da.findall(".//" + W + "tbl")) == 1
        da.find(".//" + W + "tblPr").remove(node)
        assert ET.tostring(db) == ET.tostring(da)
        sb, sa = [ET.fromstring(z.read("word/settings.xml")) for z in (before, after)]
        cb, ca = [s.find(W + "compat") for s in (sb, sa)]
        assert cb is not None and ca is not None and cb.find(BALANCE) is None
        balance, = ca.findall(BALANCE)
        assert not balance.attrib
        ca.remove(balance)
        assert ET.tostring(sb) == ET.tostring(sa)


def run_dxa_balance(lib, work, output, fixtures, opt, env):
    root = Path(__file__).resolve().parent
    name = "native_dxa_balance_pair"
    shutil.copyfile(root / (name + ".rs"), lib / "crates/docx/examples" / (name + ".rs"))
    run(["cargo", "test", "--locked", *opt, "-p", "craft-doc-binary", "native_preferred_dxa"],
        cwd=lib, env=env, check=True)
    for original in [*fixtures, "--ordinary"]:
        target = isinstance(original, Path) and original.name == "yantai-03.wps"
        name_out = original.stem if isinstance(original, Path) else "ordinary"
        base = work / (name_out + "-dxa-baseline.docx")
        candidate = work / (name_out + "-dxa-candidate.docx")
        run(["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example", name, "--",
             str(original), str(base), str(candidate)], cwd=lib, env=env, check=True)
        inspect(base, candidate, target)
        if target:
            out = output / "native-yantai-dxa-balance"
            out.mkdir()
            for file in (base, candidate):
                shutil.copyfile(file, out / file.name)
            (out / "SHA256SUMS.txt").write_text("".join(
                f"{sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in (base, candidate)
            ), encoding="ascii", newline="\n")
        print(f"{name_out}: {'only fixed layout plus width balance' if target else 'byte-identical'}")
