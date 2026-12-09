"""Verify the fixed NDRC source oracle and independent no-TOC control."""
from collections import defaultdict
from hashlib import sha256
from itertools import groupby, pairwise
import json
import re
import xml.etree.ElementTree as ET
import zipfile

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
CODE = re.compile(r"^\s*([A-Za-z]+)\b")
PAGE = re.compile(r'PAGEREF\s+("?)([_a-zA-Z][_a-zA-Z0-9]*)\1', re.I)
LINK = re.compile(r'HYPERLINK\s+\\l\s+("?)([_a-zA-Z][_a-zA-Z0-9]*)\1', re.I)
LEAK = re.compile(r"\b(?:HYPERLINK\s+\\l|PAGEREF\s+_Toc)", re.I)


def need(condition, message):
    if not condition:
        raise ValueError(message)


def hash_text(s):
    return sha256(s.encode()).hexdigest()


def hash_list(x):
    return hash_text(json.dumps(x, separators=(",", ":"), ensure_ascii=False))


def read_document(path):
    with zipfile.ZipFile(path) as archive:
        return archive.read("word/document.xml")


def normalized_span(s):
    return "".join(c for c in s if not c.isspace() and ord(c) >= 32)


def bookmarks(doc, expected):
    ids, starts, ends = defaultdict(list), defaultdict(list), defaultdict(list)
    shown = []
    offset = 0
    for i, e in enumerate(doc.iter()):
        mid = e.get(W + "id")
        if e.tag == W + "bookmarkStart":
            ids[e.get(W + "name")].append(mid)
            starts[mid].append((i, offset))
        elif e.tag == W + "bookmarkEnd":
            ends[mid].append((i, offset))
        elif e.tag == W + "t":
            text = e.text or ""
            shown.append(text)
            offset += len(text)
    # Also reject unexpected dangling TOC-family starts. Expected target
    # assertions below alone would miss an extra unrelated-to-this-TOC ID.
    for name, mids in ids.items():
        if not name or not name.casefold().startswith("_toc"):
            continue
        need(len(mids) == 1 and mids[0] is not None, f"duplicate or unnamed TOC bookmark ID: {name}")
        mid = mids[0]
        need(len(starts[mid]) == len(ends[mid]) == 1 and starts[mid][0][0] < ends[mid][0][0],
             f"unpaired TOC-family bookmark ID: {name}")
    text = "".join(shown)
    boundaries = []
    for name, (native_start, native_end, span_sha) in expected.items():
        need(len(ids[name]) == 1 and ids[name][0] is not None, f"expected one bookmark start: {name}")
        mid = ids[name][0]
        need(len(starts[mid]) == len(ends[mid]) == 1, f"unpaired bookmark ID: {name}")
        (sta, x), (end, y) = starts[mid][0], ends[mid][0]
        need(sta < end and native_start <= native_end, f"invalid range order: {name}")
        need(hash_text(normalized_span(text[x:y])) == span_sha, f"bookmark CP-span text mismatch: {name}")
        boundaries.extend([(sta,native_start),(end,native_end)])
    need(all(a[1] <= b[1] for a,b in pairwise(sorted(boundaries))), "bookmark boundaries depart from native CP order")


def toc(doc, oracle, stage):
    stack = []
    outside = []
    rows = []
    row_links = []
    pages = []
    outer = 0
    for paragraph in doc.iter(W + "p"):
        visible, links = [], []
        for e in paragraph.iter():
            if e.tag == W + "fldChar":
                marker = e.get(W + "fldCharType")
                if marker == "begin":
                    stack.append([[], False, ""])
                elif marker == "separate":
                    need(stack and not stack[-1][1], "unexpected/repeated field separator")
                    f = stack[-1]
                    f[1] = True
                    instruction = "".join(f[0]).strip()
                    code = CODE.match(instruction)
                    f[2] = code[1].upper() if code else ""
                    if f[2] == "TOC":
                        need(len(stack) == 1, "TOC not an outer field")
                        outer += 1
                    if any(a[2] == "TOC" for a in stack[:-1]):
                        if m := PAGE.match(instruction): pages.append(m[2])
                        if m := LINK.match(instruction): links.append(m[2])
                elif marker == "end":
                    need(stack, "unbalanced field end")
                    stack.pop()
            in_toc = any(a[2]=="TOC" and a[1] for a in stack)
            if e.tag == W + "instrText" and stack and not stack[-1][1]:
                stack[-1][0].append(e.text or "")
            elif e.tag == W + "hyperlink" and in_toc:
                if a := e.get(W + "anchor"): links.append(a)
            elif e.tag == W + "t":
                text = e.text or ""
                need(not LEAK.search(text), "field instruction leaked into visible text")
                (visible if in_toc else outside).append(text)
            elif e.tag == W + "tab" and in_toc and not e.attrib:
                visible.append("\t")
        if (text := "".join(visible)).strip():
            rows.append(hash_text(text))
            # A single native link may be split into adjoining WordprocessingML
            # containers around a scalar PAGEREF; compare targets in row order.
            row_links.append([target for target, _ in groupby(links)])
    need(not stack and outer == 1, "expected one balanced outer TOC")
    need(len(rows) == 84 and rows == oracle["row_text_sha256"], "cached ordered title, tab, or page mismatch")
    need(sum(map(len,row_links)) == 86 and hash_list(row_links) == oracle["row_link_order_sha256"], "native row-link target/order mismatch")
    need(len(pages) == 84 and hash_list(pages) == oracle["pageref_order_sha256"], "nested PAGEREF target/order mismatch")
    expected=oracle["native_bookmarks"]
    need(len(expected)==86 and set(pages)|{a for row in row_links for a in row} == expected.keys(), "unresolved or unexpected bookmark targets")
    bookmarks(doc, expected)
    need(hash_text("".join(outside)) == oracle["ndrc_outside_text_sha256"][stage], "unrelated visible text changed")


def reject_extra_orphan_control(xml, expected):
    doc = ET.fromstring(xml)
    paragraph = next(doc.iter(W + "p"))
    ET.SubElement(paragraph, W + "bookmarkStart",
                  {W + "name": "_TocUnpairedRegression", W + "id": "987654321"})
    try:
        bookmarks(doc, expected)
    except ValueError as error:
        if str(error) == "unpaired TOC-family bookmark ID: _TocUnpairedRegression":
            return
        raise
    raise ValueError("an extra orphan escaped TOC bookmark validation")


def verify(work, oracle):
    for stage, suffix in enumerate(("docx", "docx.reread.docx")):
        xml = read_document(work / ("toc." + suffix))
        toc(ET.fromstring(xml), oracle, stage)
        if stage == 0:
            reject_extra_orphan_control(xml, oracle["native_bookmarks"])
        actual = sha256(read_document(work / ("ordinary." + suffix))).hexdigest()
        need(actual == oracle["ordinary_control_xml_sha256"][stage], "no-TOC ordinary control changed")
        print(f"{suffix}: original 84/84 rows, 84/84 page references, 86/86 correct paired bookmark spans, ordinary XML unchanged")
