"""Strict A/B validation for the independently pinned native-DXA lane."""
from pathlib import Path
from subprocess import run
from xml.etree import ElementTree as ET
from zipfile import ZipFile
from hashlib import sha256
import shutil
import os

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
LAYOUT = W + "tblLayout"
BALANCE = W + "balanceSingleByteDoubleByteWidth"
EXPECTED = {"word/document.xml", "word/settings.xml"}


def inspect(base: Path, candidate: Path, target: str):
    if target not in ('yantai-03', 'futian-01'):
        assert base.read_bytes() == candidate.read_bytes(), base.name
        return
    with ZipFile(base) as before, ZipFile(candidate) as after:
        assert before.namelist() == after.namelist()
        assert {n for n in before.namelist() if before.read(n) != after.read(n)} == (EXPECTED if target == 'yantai-03' else {'word/document.xml'})
        db, da = [ET.fromstring(z.read("word/document.xml")) for z in (before, after)]
        assert not db.findall(".//" + LAYOUT)
        node, = da.findall(".//" + LAYOUT)
        assert node.attrib == {W + "type": "fixed"} and len(da.findall(".//" + W + "tbl")) == 1
        da.find(".//" + W + "tblPr").remove(node)
        if target == 'futian-01':
            b_width = db.find(".//" + W + "tblPr/" + W + "tblW")
            a_width = da.find(".//" + W + "tblPr/" + W + "tblW")
            assert b_width is not None and b_width.attrib == {W + "w": "0", W + "type": "auto"}
            assert a_width is not None and a_width.attrib == {W + "w": "9175", W + "type": "dxa"}
            a_width.attrib = b_width.attrib.copy()
        assert ET.tostring(db) == ET.tostring(da)
        if target == 'futian-01':
            assert len(db.findall(".//" + W + "tr")) == 45
            return
        sb, sa = [ET.fromstring(z.read("word/settings.xml")) for z in (before, after)]
        cb, ca = [s.find(W + "compat") for s in (sb, sa)]
        assert cb is not None and ca is not None and cb.find(BALANCE) is None
        balance, = ca.findall(BALANCE)
        assert not balance.attrib
        ca.remove(balance)
        assert ET.tostring(sb) == ET.tostring(sa)


def run_dxa_balance(lib, work, output, fixtures, opt, env):
    preview = os.environ.get("WPSIO_WINDOWS_DXA_PREVIEW") == "1"
    if preview and os.name != "nt":
        raise RuntimeError("DXA preview packaging is Windows-only")
    if preview:
        env = {**env, "CARGO_TARGET_DIR": str(work / "preview-target")}
    profile = ["--release"] if preview else []
    root = Path(__file__).resolve().parent
    name = "native_dxa_balance_pair"
    shutil.copyfile(root / (name + ".rs"), lib / "crates/docx/examples" / (name + ".rs"))
    run(["cargo", "test", "--locked", *opt, "-p", "craft-doc-binary", "native_preferred_dxa"],
        cwd=lib, env=env, check=True)
    for original in [*fixtures, "--ordinary"]:
        name_out = original.stem if isinstance(original, Path) else "ordinary"
        base = work / (name_out + "-dxa-baseline.docx")
        candidate = work / (name_out + "-dxa-candidate.docx")
        run(["cargo", "run", "--locked", *opt, *profile, "-p", "craft-docx", "--example", name, "--",
             str(original), str(base), str(candidate)], cwd=lib, env=env, check=True)
        inspect(base, candidate, name_out)
        if name_out in ("yantai-03", "futian-01"):
            out = output / ("native-" + name_out.removesuffix("-03").removesuffix("-01") + "-dxa-balance")
            out.mkdir()
            for file in (base, candidate):
                shutil.copyfile(file, out / file.name)
            (out / "SHA256SUMS.txt").write_text("".join(
                f"{sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in (base, candidate)
            ), encoding="ascii", newline="\n")
        print(f"{name_out}: {('fixed layout plus 9175-twip preferred width' if name_out == 'futian-01' else 'only fixed layout plus width balance' if name_out == 'yantai-03' else 'byte-identical')}")

    if preview:
        exe = work / "preview-target" / "release" / "examples" / (name + ".exe")
        out = output.parent / "wpsio-native-wps-docx-windows-x64-preview"
        out.mkdir()
        copy = out / "wpsio-native-wps-docx-preview.exe"
        shutil.copyfile(exe, copy)
        (out / "SHA256SUMS.txt").write_text(
            f"{sha256(copy.read_bytes()).hexdigest()}  {copy.name}\n",
            encoding="ascii", newline="\n",
        )
        for license_name in ("LICENSE-MIT", "LICENSE-APACHE"):
            shutil.copyfile(root.parents[1] / license_name, out / ("bridge-" + license_name))
            shutil.copyfile(lib / license_name, out / ("craft-libs-" + license_name))
        (out / "BUILD.txt").write_text(
            f"bridge_checkout={os.environ.get('GITHUB_SHA', 'local')}\n"
            "craft_libs_pin=4d175476c6d1f5edc677553509cf88e5178de228\n"
            "dxa_patch_sha256=77e17a83479586e6743bb2f0263560902780cfef6c90ffa12b6899c2bc5bbf1d\n"
            "rust_toolchain=1.95.0 (Windows workflow)\n",
            encoding="ascii", newline="\n",
        )
        (out / "README.txt").write_text(
            "Windows x64 test converter, not WordCraft Desktop.\n"
            "Syntax: wpsio-native-wps-docx-preview.exe input.wps baseline.docx candidate.docx\n"
            "Use two fresh and distinct paths; existing files will not be overwritten.\n"
            "Use candidate.docx. This is a comparison build, not a full visual-fidelity guarantee.\n"
            "This preview does not address Zhuhai cropping.\n",
            encoding="ascii", newline="\n",
        )
