"""Scope oracle for the opt-in native header PAGE formatting path."""
from pathlib import Path
from hashlib import sha256
from subprocess import run
from zipfile import ZipFile
import re
import xml.etree.ElementTree as ET
W = '{http://schemas.openxmlformats.org/wordprocessingml/2006/main}'
def strip_verified(data):
    xml = ET.fromstring(data)
    changes = 0
    for t in xml.iter(W+'txbxContent'):
        for p in t.findall(W+'p'):
            runs = list(p)
            for i, el in enumerate(runs):
                it = el.find(W+'instrText')
                if it is None or (it.text or '').strip().split()[:1] != ['PAGE']:
                    continue
                fields = runs[i-1:i+4]
                if i < 1 or len(fields) != 5 or any(f.tag != W+'r' for f in fields):
                    continue
                if any(fields[j].find(W+'fldChar') is None or fields[j].find(W+'fldChar').attrib.get(W+'fldCharType') != role
                       for j, role in ((0,'begin'), (2,'separate'), (4,'end'))):
                    continue
                if fields[3].findtext(W+'t') != '12':
                    continue
                for f in fields:
                    rp = f.find(W+'rPr')
                    assert rp is not None and {x.tag for x in rp} == {W+'rFonts',W+'sz'}, ET.tostring(f)
                    rf = rp.find(W+'rFonts')
                    assert rf.get(W+'ascii') == rf.get(W+'hAnsi') == rf.get(W+'eastAsia') == '宋体', ET.tostring(rf)
                    assert rp.find(W+'sz').get(W+'val') == '28'
                    f.remove(rp)
                changes += 1
    return ET.tostring(xml), changes

def validate_pair(before, after, expect):
    with ZipFile(before) as left, ZipFile(after) as right:
        names = left.namelist()
        assert len(names) == len(set(names)) and names == right.namelist()
        changed_fields = 0
        for name in names:
            baseline, candidate = left.read(name), right.read(name)
            if baseline == candidate:
                continue
            assert expect and re.fullmatch(r"word/footer\d+\.xml", name), name
            stripped, count = strip_verified(candidate)
            changed_fields += count
            assert stripped == ET.tostring(ET.fromstring(baseline)), name
        assert changed_fields == (2 if expect else 0), (before.name, changed_fields)
    return changed_fields


def run_header_page_format(lib, work, output, sources, opt, env):
    output = output.resolve(strict=True)
    cmd = ["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example",
           "native_header_page_pair", "--"]
    records = []
    for source in [*sources, "--ordinary"]:
        ordinary = source == "--ordinary"
        stem = "ordinary-doc" if ordinary else source.stem
        expected = stem == "yantai-03"
        before = work / f"{stem}-page-format.internal-baseline.docx"
        after = output / f"{stem}-header-page-format.docx" if expected else work / f"{stem}-page-format.internal-candidate.docx"
        run([*cmd, str(source), str(before), str(after)], cwd=lib, env=env, check=True)
        count = validate_pair(before, after, expected)
        if ordinary:
            assert before.read_bytes() == after.read_bytes()
        records.append(f"header PAGE scoped format {stem} copies={count} (all other components unchanged)\n")
        if expected:
            records.append(f"{sha256(after.read_bytes()).hexdigest()}  {after.name}\n")
    with (output / "VERIFICATION.txt").open("a", encoding="ascii", newline="\n") as log:
        log.write("".join(records))
