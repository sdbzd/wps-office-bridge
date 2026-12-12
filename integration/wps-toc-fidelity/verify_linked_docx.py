"""Gate a freshly converted candidate against its ordinary native-WPS export.

Read only: this checker never patches XML or takes an unrelated DOCX as input
to the conversion. A candidate is rejected if anything beyond the approved
instructions changes, including another archive member.
"""
import re
import xml.etree.ElementTree as ET
import zipfile

from verify import W, need, toc

PAGE = re.compile(r'PAGEREF\s+("?)(_[A-Za-z0-9_]{1,63})\1', re.I)
BARE_H = re.compile(r'(?:^|\s)\\h(?:\s|$)', re.I)


def page_fields(root):
    stack, pages = [], []

    def walk(e, link=None):
        if e.tag == W + "hyperlink":
            link = e.get(W + "anchor")
        if e.tag == W + "fldChar":
            marker = e.get(W + "fldCharType")
            if marker == "begin":
                stack.append({"instr": [], "separated": False, "order": len(pages), "cache": []})
            elif marker == "separate":
                need(stack and not stack[-1]["separated"], "bad field separator")
                field = stack[-1]
                field["separated"] = True
                field["code"] = "".join(x.text or "" for x in field["instr"])
                m = PAGE.fullmatch(field["code"].strip().removesuffix(r" \h").rstrip())
                if m:
                    field["anchor"] = m[2]
                    field["parent"] = tuple(f.get("code", "").strip() for f in stack[:-1])
                    pages.append(field)
            elif marker == "end":
                need(stack, "unbalanced field end")
                stack.pop()
        elif e.tag == W + "instrText" and stack and not stack[-1]["separated"]:
            stack[-1]["instr"].append(e)
        elif e.tag == W + "t" and stack and stack[-1]["separated"] and e.text:
            stack[-1]["cache"].append((link, e.text))
        for child in e:
            walk(child, link)

    walk(root)
    need(not stack, "unclosed DOCX fields")
    return pages


def tree(content):
    parser = ET.XMLParser(target=ET.TreeBuilder(insert_comments=True, insert_pis=True))
    return ET.fromstring(content, parser=parser)


def verify_linked_candidate(baseline, candidate, oracle):
    member = "word/document.xml"
    with zipfile.ZipFile(baseline) as a, zipfile.ZipFile(candidate) as b:
        names = a.namelist()
        need(len(set(names)) == len(names) and names == b.namelist(), "package parts changed")
        need(all(a.read(n) == b.read(n) for n in names if n != member), "non-document part changed")
        original, modified = tree(a.read(member)), tree(b.read(member))
    toc(original, oracle, 0)
    toc(modified, oracle, 0)
    before, after = page_fields(original), page_fields(modified)
    need(len(before) == len(after) == 84, "expected all 84 ordered PAGEREFs")
    for old, new in zip(before, after, strict=True):
        need(len(old["parent"]) == 1 and old["parent"] == new["parent"], "PAGEREF outside matched TOC")
        root = old["parent"][0]
        need(root.split()[:1] == ["TOC"] and BARE_H.search(re.sub(r'"(?:\\.|[^"\\])*"', '', root)),
             "TOC has no explicit unquoted \\h")
        need(old["anchor"] == new["anchor"] and old["cache"] == new["cache"], "target or cached result changed")
        cache = "".join(txt for _, txt in old["cache"])
        need(re.fullmatch(r"[0-9]+", cache) and int(cache) > 0
             and {link for link, _ in old["cache"]} == {old["anchor"]}, "cache not fully linked to its target")
        need(len(old["instr"]) == len(new["instr"]) == 1, "unexpected fragmented instruction")
        o, n = old["instr"][0], new["instr"][0]
        raw = o.text or ""
        end = len(raw.rstrip(" \t\r\n"))
        need(n.text == raw[:end] + r" \h" + raw[end:], "not a single trailing \\h on the ordered field")
        n.text = o.text
    need(ET.tostring(original) == ET.tostring(modified), "unrelated document XML changed")
    print("Opt-in candidate: 84/84 explicitly linked PAGEREF instructions; all other XML and package parts unchanged")


def verify_ordinary_identical(baseline, candidate):
    with zipfile.ZipFile(baseline) as a, zipfile.ZipFile(candidate) as b:
        names = a.namelist()
        need(len(set(names)) == len(names) and names == b.namelist()
             and all(a.read(n) == b.read(n) for n in names), "ordinary export changed")
