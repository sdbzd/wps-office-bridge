"""Reject every package change except explicitly serialized widowControl additions."""
from hashlib import file_digest
import re
from shutil import copyfile
import xml.etree.ElementTree as ET
from zipfile import ZipFile

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
PROP, WIDOW, VAL = W + "pPr", W + "widowControl", W + "val"
PARTS = re.compile(r"word/(?:document|styles|header[0-9]+|footer[0-9]+|footnotes|endnotes|comments)\.xml\Z")
ANCHOR = "“十三五”时期是全面建成小康社会决胜阶段"


def compare(a, b, stats, parent=""):
    if (a.tag, a.attrib, a.text, a.tail) != (b.tag, b.attrib, b.text, b.tail):
        raise ValueError(f"unintended XML difference at {parent}/{a.tag}")
    x, y = list(a), list(b)
    if a.tag == PROP and not a.findall(WIDOW):
        added = [el for el in y if el.tag == WIDOW]
        if len(added) > 1:
            raise ValueError("duplicate widowControl")
        if added:
            mark = added[0]
            accept_mark(mark, stats)
            y.remove(mark)
    if len(y) == len(x) + 1 and a.tag in (W + "p", W + "style") and not any(el.tag == PROP for el in x):
        candidates = [i for i, item in enumerate(y) if item.tag == PROP]
        if len(candidates) != 1:
            raise ValueError("unexpected inserted property wrapper")
        index = candidates[0]
        inserted = y[index]
        if inserted.attrib or inserted.text or inserted.tail or len(inserted) != 1:
            raise ValueError("unexpected inserted property wrapper")
        accept_mark(inserted[0], stats)
        y.pop(index)
    if len(x) != len(y):
        raise ValueError(f"unintended XML child count at {a.tag}")
    for ac, bc in zip(x, y):
        compare(ac, bc, stats, a.tag)


def accept_mark(mark, stats):
    if mark.tag != WIDOW or mark.text or mark.tail or len(mark) or mark.attrib not in ({}, {VAL: "0"}, {VAL: "1"}):
        raise ValueError("new element is not an explicit widow control")
    stats[mark.get(VAL, "1")] += 1


def unique_target(document):
    targets = [p for p in document.iter(W + "p")
               if "".join(t.text or "" for t in p.iter(W + "t")).startswith(ANCHOR)]
    if len(targets) != 1:
        raise ValueError("expected one pinned NDRC paragraph")
    return targets[0]


def verify_widow_candidate(baseline, candidate, output):
    with ZipFile(baseline) as a, ZipFile(candidate) as b:
        names = a.namelist()
        if len(names) != len(set(names)) or set(names) != set(b.namelist()) or len(names) != len(b.namelist()):
            raise ValueError("different or duplicate DOCX parts")
        for z, active in ((a, False), (b, True)):
            normal = [s for s in ET.fromstring(z.read("word/styles.xml")).findall(W + "style")
                      if s.get(W + "styleId") == "Normal"]
            if len(normal) != 1:
                raise ValueError("missing source Normal style")
            tag = normal[0].find(f"{PROP}/{WIDOW}")
            if (active and (tag is None or tag.get(VAL) != "0")) or (not active and tag is not None):
                raise ValueError("target's source Normal style must contribute the only effective change, inherited Off")
            target = unique_target(ET.fromstring(z.read("word/document.xml")))
            if target.find(f"{PROP}/{WIDOW}") is not None:
                raise ValueError("target has an injected direct override")
        style_stats = {"0": 0, "1": 0}
        stats = {"0": 0, "1": 0}
        for name in names:
            old, new = a.read(name), b.read(name)
            if old == new:
                continue
            if not PARTS.fullmatch(name):
                raise ValueError(f"unexpected package member delta: {name}")
            per_part = style_stats if name == "word/styles.xml" else stats
            compare(ET.fromstring(old), ET.fromstring(new), per_part)
        if style_stats != {"0": 2, "1": 1}:
            raise ValueError(f"unexpected explicit source style controls: {style_stats}")
        if not stats["0"] or not stats["1"]:
            raise ValueError(f"missing direct source controls: {stats}")
    output.mkdir(exist_ok=False)
    ledger = []
    for src, name in ((baseline, "ndrc-widow-baseline.docx"), (candidate, "ndrc-source-widow.docx")):
        dest = output / name
        copyfile(src, dest)
        with dest.open("rb") as f:
            ledger.append(f"{file_digest(f, 'sha256').hexdigest()}  {name}\n")
    (output / "SHA256SUMS.txt").write_text("".join(ledger), encoding="ascii", newline="\n")
    print(f"Only source widow controls changed: {style_stats=} {stats=}")
