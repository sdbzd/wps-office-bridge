"""Paired cross-sample coverage for the isolated native split-page-break overlay."""
from hashlib import sha256
from pathlib import Path
import re
import shutil
from subprocess import run
from xml.etree import ElementTree as ET
from zipfile import ZipFile

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
SETTINGS = "word/settings.xml"
SPLIT = re.compile(rb'<w:splitPgBreakAndParaMark(?: w:val="0")?/>')
SAMPLES = ("zhuhai-03.wps", "yantai-03.wps", "hbut-01.wps")


def checked_parts(before, after, expected):
    with ZipFile(before) as left, ZipFile(after) as right:
        a, b = left.namelist(), right.namelist()
        if len(a) != len(set(a)) or len(b) != len(set(b)) or set(a) != set(b):
            raise ValueError("DOCX member sets differ or contain duplicates")
        for name in a:
            if name != SETTINGS and left.read(name) != right.read(name):
                raise ValueError(f"unexpected change in {name}")
        old, new = left.read(SETTINGS), right.read(SETTINGS)
    old_flags = ET.fromstring(old).findall(f"{W}compat/{W}splitPgBreakAndParaMark")
    flags = ET.fromstring(new).findall(f"{W}compat/{W}splitPgBreakAndParaMark")
    if old_flags:
        raise ValueError("baseline already sets the split-page-break flag")
    if expected == "None":
        if flags or old != new:
            raise ValueError("missing source flag must leave settings unchanged")
    else:
        if expected not in ("Some(true)", "Some(false)") or len(flags) != 1:
            raise ValueError("unexpected source tri-state or writer flag count")
        want = {} if expected == "Some(true)" else {W + "val": "0"}
        if flags[0].attrib != want:
            raise ValueError("settings writer did not preserve explicit On/Off")
        stripped, count = SPLIT.subn(b"", new)
        if count != 1 or old != stripped:
            raise ValueError("settings changed beyond the verified split flag")


def run_pairs(lib, work, rows, output, local, fetch, checked, curl, alternate, opt, env):
    ledger = []
    for source in (*SAMPLES, "--ordinary"):
        real = source != "--ordinary"
        stem = Path(source).stem if real else "ordinary-doc"
        if real:
            row = rows[source]
            path = work / source
            if local:
                shutil.copyfile(local / source, path)
            else:
                _, error = fetch(row, work, False, curl, alternate)
                if error:
                    raise RuntimeError(f"{source}: {error}")
            checked(path, row[1])
            ledger.append(f"source {row[1]}  {source}\n")
        else:
            path = source
        before, after = (work / f"{stem}.{variant}.docx" for variant in ("before", "after"))
        result = run(["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example",
                      "native_corpus_pair", "--", str(path), str(before), str(after)],
                     cwd=lib, env=env, check=True, capture_output=True, text=True)
        key = "source_split_page_break="
        found = [line[len(key):] for line in result.stdout.splitlines() if line.startswith(key)]
        if len(found) != 1 or not real and found != ["None"]:
            raise ValueError(f"{stem}: expected exactly one valid source tri-state")
        checked_parts(before, after, found[0])
        ledger.append(f"split {found[0]}  {stem}\n")
        print(f"{stem}: paired ZIP members verified; split state {found[0]}", flush=True)
    output.mkdir(exist_ok=False)
    for stem in (*(Path(name).stem for name in SAMPLES), "ordinary-doc"):
        for variant in ("before", "after"):
            f = f"{stem}.{variant}.docx"
            shutil.copyfile(work / f, output / f)
            ledger.append(f"{sha256((output / f).read_bytes()).hexdigest()}  {f}\n")
    (output / "VERIFICATION.txt").write_text("".join(ledger), encoding="ascii", newline="\n")
