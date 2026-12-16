#!/usr/bin/env python3
"""Explicit experimental Zhuhai VML export, outside the default DOCX converter."""
from argparse import ArgumentParser
from hashlib import sha256
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory
from xml.etree import ElementTree
from zipfile import BadZipFile, ZipFile

BUNDLE = Path(__file__).resolve().parent
WPS_SHA = "9b2c0c78e25ba45f092fe36b44cd57f8d49f134ba5eadcb145dd0c87e20ee099"
ADAPTER = "zhuhai_vml_compat.py"
ADAPTER_SHA = "079c4a7eb4519da6bafdb56d2d9147439d2a86859aaea1e74c9a19982af5c01d"
RAW_SHA = "d61ee6796d02c7f4b04f71af953503397f9cfc026af0d31e685ff92b74aa5bd6"
WINDOWS = (
    ("checked_native_wps_export.exe", "6640c79f98908783a09af762abcb30ffe358db60eddef71708609de9a7e58477"),
    ("libunwind.dll", "507dba40b5c12e8d9c0b39b8ce745d53e37fcbda2d0cc5f5e769105610da4c12"),
)
# Linux is used only for testing the helper logic. The opt-in CLI pins the
# actually COM-reviewed Windows artifact, not an arbitrary Linux executable.
PART = "word/document.xml"
DRAWING = rb"<w:drawing\b[^>]*>.*?</w:drawing>"
PICT = rb"<w:pict\b[^>]*>.*?</w:pict>"
TXBX = rb"<w:txbxContent\b[^>]*>.*?</w:txbxContent>"
VML = "{urn:schemas-microsoft-com:vml}"


def reject_unless(condition, message):
    if not condition:
        raise ValueError(message)


def exact_bytes(path, expected, limit, label):
    info = path.lstat()
    reject_unless(stat.S_ISREG(info.st_mode) and 0 < info.st_size <= limit,
                  f"{label}: expected a bounded regular file")
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    reject_unless(len(data) == info.st_size and sha256(data).hexdigest() == expected,
                  f"{label}: SHA-256 did not match")
    return data


def fresh_copy(path, data):
    with path.open("xb") as f:
        f.write(data)


def package_members(path):
    with ZipFile(path) as z:
        items = z.infolist()
        names = [m.filename for m in items]
        reject_unless(0 < len(names) < 128 and len(set(names)) == len(names)
                      and sum(m.file_size for m in items) < 30_000_000,
                      "unexpected output DOCX package")
        return names, {m.filename: z.read(m) for m in items}


def verify_sidecar(raw, ready):
    names_a, a = package_members(raw)
    names_b, b = package_members(ready)
    reject_unless(names_a == names_b and [n for n in names_a if a[n] != b[n]] == [PART],
                  "VML exporter changed parts outside word/document.xml")
    x, y = a[PART], b[PART]
    d = re.findall(DRAWING, x, re.S)
    p = re.findall(PICT, y, re.S)
    reject_unless(len(d) == len(p) == 1 and not re.search(DRAWING, y, re.S)
                  and x.replace(d[0], b"", 1) == y.replace(p[0], b"", 1),
                  "unexpected change outside the one checked drawing")
    stories = re.findall(TXBX, d[0], re.S)
    reject_unless(len(stories) == 8 and stories == re.findall(TXBX, p[0], re.S),
                  "editable textbox contents changed")
    g = list(ElementTree.fromstring(y).iter(VML + "group"))
    reject_unless(len(g) == 1 and len(g[0]) == 15, "unexpected VML group")


def run_checked(argv, work):
    env = {k: os.environ[k] for k in ("SystemRoot", "WINDIR") if k in os.environ}
    env.update(TMP=str(work), TEMP=str(work), TMPDIR=str(work))
    p = subprocess.run([str(a) for a in argv], cwd=work, env=env, stdin=subprocess.DEVNULL,
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=35)
    reject_unless(p.returncode == 0,
                  "checked conversion step failed: " + p.stderr.decode("utf-8", "replace").strip()[-1000:])


def export(source, dest, bundle, backend, raw_hash=RAW_SHA):
    # Inputs are validated before either adapter or converter process can run.
    reject_unless(source.suffix.lower() == ".wps", "only a .wps input is accepted")
    reject_unless(dest.suffix.lower() == ".docx", "output must end in .docx")
    original = exact_bytes(source, WPS_SHA, 1_999_999, "approved Zhuhai original")
    target = dest.parent.resolve(strict=True) / dest.name
    reject_unless(not os.path.lexists(target), "destination already exists")
    exact_adapter = exact_bytes(bundle / ADAPTER, ADAPTER_SHA, 50_000, "#73 adapter")
    with TemporaryDirectory(prefix=".wpsio-zhuhai-", dir=target.parent) as tmp:
        work = Path(tmp)
        newly_pinned = []
        for name, digest in backend:
            frozen = work / name
            fresh_copy(frozen, exact_bytes(bundle / name, digest, 100_000_000, "checked converter asset"))
            newly_pinned.append(frozen)
        if os.name != "nt":
            newly_pinned[0].chmod(0o700)
        src, raw, ready = (work / "zhuhai-03.wps", work / "checked-raw.docx", work / "checked-vml.docx")
        script = work / ADAPTER
        fresh_copy(src, original)
        fresh_copy(script, exact_adapter)
        run_checked([newly_pinned[0], src, raw], work)
        exact_bytes(src, WPS_SHA, 1_999_999, "converter's staged original")
        exact_bytes(raw, raw_hash, 30_000_000, "fresh checked converter output")
        run_checked([sys.executable, "-I", "-B", script, src, raw, ready], work)
        exact_bytes(raw, raw_hash, 30_000_000, "adapter's staged raw input")
        reject_unless(stat.S_ISREG(ready.lstat().st_mode), "adapter output was not a regular file")
        verify_sidecar(raw, ready)
        with ready.open("r+b") as handle:
            os.fsync(handle.fileno())
        # Same parent volume, a verified complete regular file, atomic exclusive
        # destination creation. If unavailable, fail, never replace or copy.
        try:
            os.link(ready, target)
        except FileExistsError:
            raise ValueError("destination already exists") from None
        except OSError as error:
            raise ValueError("cannot publish without replacing; use an existing local NTFS output directory") from error


def main():
    p = ArgumentParser(description=__doc__)
    p.add_argument("--zhuhai-vml", required=True, action="store_true",
                   help="explicitly request the single verified Zhuhai flowchart compatibility route")
    p.add_argument("source", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    try:
        reject_unless(os.name == "nt", "the pinned adapter launcher is Windows test-only")
        export(a.source, a.output, BUNDLE, WINDOWS)
    except (OSError, ValueError, subprocess.SubprocessError, BadZipFile, ElementTree.ParseError) as e:
        p.exit(1, f"Zhuhai VML export refused: {e}\n")


if __name__ == "__main__":
    main()

