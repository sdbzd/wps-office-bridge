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
# Independently verified Dop2003 Copts bit 27 is On for these exact inputs.
ON_SHA256 = {
    "zhuhai-03.wps": "9b2c0c78e25ba45f092fe36b44cd57f8d49f134ba5eadcb145dd0c87e20ee099",
    "yantai-03.wps": "e95fcf07f3b105173b15c350d393d426f5362dc1af2fc8946723145ef803a8ad",
    "hbut-01.wps": "39b6f68b34d3b23795912a0f5726d5381ef15b9acfe8231336c631b570b1c488",
}
SAMPLES = tuple(ON_SHA256)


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
            if row[1] != ON_SHA256[source]:
                raise ValueError(f"{source}: unverified split-page-break fixture SHA-256")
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
        expected = "Some(true)" if real else "None"
        if found != [expected]:
            raise ValueError(f"{stem}: expected {expected}, got {found!r}")
        checked_parts(before, after, expected)
        ledger.append(f"split {found[0]}  {stem}\n")
        print(f"{stem}: paired ZIP members verified; split state {found[0]}", flush=True)
    output.mkdir(exist_ok=False)
    for stem in (*(Path(name).stem for name in SAMPLES), "ordinary-doc"):
        for variant in ("before", "after"):
            f = f"{stem}.{variant}.docx"
            shutil.copyfile(work / f, output / f)
            ledger.append(f"{sha256((output / f).read_bytes()).hexdigest()}  {f}\n")
    (output / "VERIFICATION.txt").write_text("".join(ledger), encoding="ascii", newline="\n")

def run_east_asia(lib, work, output, opt, env):
    """Separate HBUT/source-property control; not a visual parity or full conversion claim."""
    # cargo executes in the extracted WordCraft workspace, not the bridge checkout.
    output = output.resolve(strict=True)
    baseline = output / "hbut-typography.base.docx"
    candidate = output / "hbut-typography.source-layout.docx"
    command = ["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example",
               "native_corpus_pair", "--"]
    run([*command, str(work / "hbut-01.wps"), str(baseline), str(candidate), "--east-asia"],
        cwd=lib, env=env, check=True)
    with ZipFile(baseline) as left, ZipFile(candidate) as right:
        assert set(left.namelist()) == set(right.namelist())
        changed = {f for f in left.namelist() if left.read(f) != right.read(f)}
        assert changed == {SETTINGS, "word/document.xml"}, changed
        flag = re.compile(rb'<w:balanceSingleByteDoubleByteWidth/>')
        xml, number = flag.subn(b"", right.read(SETTINGS))
        assert number == 1 and xml == left.read(SETTINGS)
        tree = ET.fromstring(right.read("word/document.xml"))
        grids = tree.findall(f".//{W}sectPr/{W}docGrid")
        assert len(grids) == 1 and grids[0].attrib == {
            W+"type": "linesAndChars", W+"linePitch": "579", W+"charSpace": "-849"}, [e.attrib for e in grids]
        old = ET.fromstring(left.read("word/document.xml"))
        def text_of(p):
            return "".join(t.text or "" for t in p.iter(W+"t"))
        old_paragraphs = [text_of(p) for p in old.iter(W+"p")]
        paragraphs = list(tree.iter(W+"p"))
        assert old_paragraphs == [text_of(p) for p in paragraphs], "text or paragraph structure changed"
        for kind in ("tbl", "tr", "tc", "sectPr"):
            assert sum(1 for _ in old.iter(W+kind)) == sum(1 for _ in tree.iter(W+kind)), kind
        targets = {"其中省部级以上奖励", "其中省部级以上人才"}
        for text in targets:
            rows = [p for p in paragraphs if text_of(p) == text]
            assert len(rows) == 1, text
            p = rows[0]
            mark = p.find(f"{W}pPr/{W}rPr/{W}spacing")
            runs = [r for r in p.findall(W+"r") if text_of(r)]
            observed = [r.find(f"{W}rPr/{W}spacing") for r in runs]
            assert mark is not None and mark.get(W+"val") == "-4", ("paragraph mark", text)
            assert observed and all(v is not None and v.get(W+"val") == "-4" for v in observed), ("run", text)
    one, two = work / "east-asian-ordinary.base.docx", work / "east-asian-ordinary.after.docx"
    run([*command, "--ordinary", str(one), str(two), "--east-asia"], cwd=lib, env=env, check=True)
    assert one.read_bytes() == two.read_bytes(), "the same opt-in must not alter an ordinary binary DOC"
    with (output / "VERIFICATION.txt").open("a", encoding="ascii", newline="\n") as log:
        for doc in (baseline, candidate):
            log.write(f"{sha256(doc.read_bytes()).hexdigest()}  {doc.name}\n")
    print("HBUT grid (579/-849), inverse DOP width balance and two exact -4 twip run/mark pairs; ordinary DOC byte-identical.", flush=True)

def run_east_asia_cross_samples(lib, work, output, source_paths, opt, env):
    """Export same-source baseline and typography pairs for structure then WPS layout."""
    output = output.resolve(strict=True)
    cmd = ["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example",
           "native_corpus_pair", "--"]
    logs = []
    for source in source_paths:
        baseline = output / f"{source.stem}-typography.base.docx"
        candidate = output / f"{source.stem}-typography.source-layout.docx"
        run([*cmd, str(source), str(baseline), str(candidate), "--east-asia"],
            cwd=lib, env=env, check=True)
        with ZipFile(baseline) as left, ZipFile(candidate) as right:
            a, b = left.namelist(), right.namelist()
            assert len(a) == len(set(a)) and len(b) == len(set(b)) and set(a) == set(b)
            changed = {name for name in a if left.read(name) != right.read(name)}
            for name in changed:
                if name == SETTINGS:
                    xml, n = re.subn(rb'<w:balanceSingleByteDoubleByteWidth/>', b"", right.read(name))
                    assert n == 1 and xml == left.read(name), (source.name, name)
                    continue
                assert re.fullmatch(r"word/(?:document|header[0-9]+|footer[0-9]+)\.xml", name), (source.name, name)
                before = ET.fromstring(left.read(name))
                after = ET.fromstring(right.read(name))
                if source.name == "ndrc.wps" and name == "word/document.xml":
                    def title_matches(tree):
                        return [part for part in tree.iter(W+"p") if "".join("".join(t.text or "" for t in part.iter(W+"t")).split()) == "专栏7国家水网骨干工程"]
                    old_title, new_title = title_matches(before), title_matches(after)
                    assert len(old_title) == len(new_title) == 1, "unique NDRC page-boundary title"
                    path = W+"pPr/"+W+"snapToGrid"
                    snap = new_title[0].find(path)
                    assert old_title[0].find(path) is None
                    assert snap is not None and snap.get(W+"val") == "0", "direct native PAPX 0x2447=0 lost"
                def paragraphs(tree):
                    return ["".join(t.text or "" for t in part.iter(W+"t")) for part in tree.iter(W+"p")]
                assert paragraphs(before) == paragraphs(after), (source.name, name, "visible text")
                for tag in ("hyperlink", "bookmarkStart", "bookmarkEnd", "fldSimple", "instrText", "drawing", "pict"):
                    def tokens(tree):
                        return [(node.attrib, node.text if tag == "instrText" else None) for node in tree.iter(W+tag)]
                    assert tokens(before) == tokens(after), (source.name, name, tag)
                for tag in ("tbl", "tr", "tc", "sectPr"):
                    assert sum(1 for _ in before.iter(W+tag)) == sum(1 for _ in after.iter(W+tag)), (source.name, name, tag)
        logs.append(f"source {sha256(source.read_bytes()).hexdigest()}  {source.name}\n")
        for doc in (baseline, candidate):
            logs.append(f"{sha256(doc.read_bytes()).hexdigest()}  {doc.name}\n")
        print(f"{source.name}: typography structural A/B; changed parts {sorted(changed)}", flush=True)
    with (output / "VERIFICATION.txt").open("a", encoding="ascii", newline="\n") as log:
        log.write("".join(logs))


def tracking_only_xml(xml):
    """Strip only run/mark tracking, then compare XML with adjacent text runs coalesced."""
    root = ET.fromstring(xml)
    count = 0
    for parent in root.iter():
        if parent.tag not in (W+"r", W+"pPr"):
            continue
        props = parent.find(W+"rPr")
        if props is None:
            continue
        for spacing in props.findall(W+"spacing"):
            props.remove(spacing)
            count += 1
        if not list(props) and not props.attrib and not (props.text or "").strip():
            parent.remove(props)

    def canonical(node):
        children = []
        for child in node:
            # A run mark may be the only reason the writer opens pPr.
            # Empty pPr is equivalent to absent; never discard a real paragraph property.
            if (node.tag == W+"p" and child.tag == W+"pPr" and not list(child)
                    and not child.attrib and not (child.text or "").strip()):
                continue
            if child.tag == W+"r" and not (child.text or "").strip():
                parts = [part for part in child if part.tag != W+"rPr"]
                if parts and all(part.tag == W+"t" and not list(part) and
                                 set(part.attrib) <= {"{http://www.w3.org/XML/1998/namespace}space"}
                                 for part in parts):
                    pr = child.find(W+"rPr")
                    key = (tuple(sorted(child.attrib.items())), canonical(pr) if pr is not None else None)
                    value = "".join(part.text or "" for part in parts)
                    if children and children[-1][0] == "text-run" and children[-1][1] == key:
                        children[-1] = ("text-run", key, children[-1][2]+value)
                    else:
                        children.append(("text-run", key, value))
                    continue
            children.append(canonical(child))
        return (node.tag, tuple(sorted(node.attrib.items())), node.text or "", tuple(children))

    return canonical(root), count


def tracking_first_difference(left, right, path=()):
    """Print only XML ancestry, shape and lengths, never document text."""
    def name(v):
        return v[0].rsplit("}", 1)[-1]
    here = (*path, name(left))
    if name(left) != name(right):
        return (here, "tags", name(left), name(right))
    if left[0] == "text-run":
        return (here, "run", "properties differ" if left[1] != right[1] else "text differs",
                len(left[2]), len(right[2]))
    if left[:3] != right[:3]:
        return (here, "node attributes/text differ")
    a, b = left[3], right[3]
    for i, (x, y) in enumerate(zip(a, b)):
        if x != y:
            return tracking_first_difference(x, y, (*here, i))
    return (here, "child count differs", len(a), len(b))


def run_tracking_only(lib, work, output, sources, opt, env):
    """Prove independent CHPX/PRM correction without adding bundled layout defaults."""
    output = output.resolve(strict=True)
    cmd = ["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example",
           "native_corpus_pair", "--"]
    ledger = []
    for source in [*sources, "--ordinary"]:
        ordinary = source == "--ordinary"
        stem = "ordinary-doc" if ordinary else source.stem
        baseline = work / (stem+"-tracking.internal-baseline.docx")
        candidate = output / (stem+"-tracking-only.docx")
        run([*cmd, str(source), str(baseline), str(candidate), "--tracking-only"], cwd=lib, env=env, check=True)
        if ordinary:
            assert baseline.read_bytes() == candidate.read_bytes(), "tracking-only must not affect ordinary DOC"
        else:
            with ZipFile(baseline) as left, ZipFile(candidate) as right:
                a, b = left.namelist(), right.namelist()
                assert len(a) == len(set(a)) and len(b) == len(set(b)) and set(a) == set(b)
                count = 0
                for name in a:
                    old, new = left.read(name), right.read(name)
                    if old == new:
                        continue
                    assert re.fullmatch(r"word/(?:document|header[0-9]+|footer[0-9]+|footnotes|endnotes|comments)\.xml", name), (stem, name)
                    before, old_count = tracking_only_xml(old)
                    after, new_count = tracking_only_xml(new)
                    if before != after:
                        # Save only this public fixture's derived DOCX pair. The failing
                        # validation remains red; these cannot enter the acceptance artifact.
                        diagnostic = output.parent / "tracking-diagnostic"
                        diagnostic.mkdir(exist_ok=True)
                        for path in (baseline, candidate):
                            shutil.copyfile(path, diagnostic / path.name)
                        raise AssertionError((stem, name, "change outside explicit tracking",
                                              tracking_first_difference(before, after)))
                    assert new_count > old_count, (stem, name, "no new native tracking")
                    count += new_count - old_count
                if stem in ("hbut-01", "ndrc"):
                    assert count > 0, (stem, "native signed tracking not emitted")
                if stem == "hbut-01":
                    tree = ET.fromstring(right.read("word/document.xml"))
                    for text in ("其中省部级以上奖励", "其中省部级以上人才"):
                        matches = [p for p in tree.iter(W+"p") if
                                   "".join(t.text or "" for t in p.iter(W+"t")) == text]
                        assert len(matches) == 1, text
                        para = matches[0]
                        mark = para.find(f"{W}pPr/{W}rPr/{W}spacing")
                        runs = [r for r in para.findall(W+"r") if any(t.text for t in r.iter(W+"t"))]
                        values = [r.find(f"{W}rPr/{W}spacing") for r in runs]
                        assert mark is not None and mark.get(W+"val") == "-4", text
                        assert values and all(v is not None and v.get(W+"val") == "-4" for v in values), text
                print(f"{stem}: tracking-only change ({count} run/mark entries); all other layout XML unchanged", flush=True)
        ledger.append(f"{sha256(candidate.read_bytes()).hexdigest()}  {candidate.name}\n")
    with (output / "VERIFICATION.txt").open("a", encoding="ascii", newline="\n") as log:
        log.write("".join(ledger))

WPS_SHAPE = "{http://schemas.microsoft.com/office/word/2010/wordprocessingShape}"
VML = "{urn:schemas-microsoft-com:vml}"
DML_INSETS = ("lIns", "tIns", "rIns", "bIns")


def check_header_insets(before, after):
    """Prove exact addition only on text-box margins, not other footer XML."""
    added = []
    a, b = list(ET.fromstring(before).iter()), list(ET.fromstring(after).iter())
    assert len(a) == len(b)
    for old, new in zip(a, b, strict=True):
        assert (old.tag, old.text, old.tail, len(old)) == (new.tag, new.text, new.tail, len(new))
        if old.attrib == new.attrib:
            continue
        attrs = dict(new.attrib)
        if new.tag == WPS_SHAPE+"bodyPr":
            assert all(k not in old.attrib and k in attrs for k in DML_INSETS)
            vals = tuple(int(attrs.pop(k)) for k in DML_INSETS)
            assert all(0 <= x <= 20_116_800 for x in vals)
            added.append(("dml", vals))
        elif new.tag == VML+"textbox":
            assert "inset" not in old.attrib and "inset" in attrs
            vals = tuple(float(x.removesuffix("pt")) for x in attrs.pop("inset").split(","))
            assert len(vals) == 4 and all(0 <= x <= 1584 for x in vals)
            added.append(("vml", vals))
        else:
            raise AssertionError(("unexpected changed node", new.tag))
        assert old.attrib == attrs
    return added


def run_header_insets(lib, work, output, sources, opt, env):
    output = output.resolve(strict=True)
    cmd = ["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example",
           "native_corpus_pair", "--"]
    ledger = []
    for source in [*sources, "--ordinary"]:
        ordinary = source == "--ordinary"
        stem = "ordinary-doc" if ordinary else source.stem
        baseline = work / f"{stem}-inset.internal-baseline.docx"
        candidate = work / f"{stem}-header-insets.docx"
        run([*cmd, str(source), str(baseline), str(candidate), "--header-insets"],
            cwd=lib, env=env, check=True)
        changes = []
        if ordinary:
            assert baseline.read_bytes() == candidate.read_bytes()
        else:
            with ZipFile(baseline) as left, ZipFile(candidate) as right:
                a, b = left.namelist(), right.namelist()
                assert len(a) == len(set(a)) and len(b) == len(set(b)) and set(a) == set(b)
                for name in a:
                    old, new = left.read(name), right.read(name)
                    if old == new:
                        continue
                    assert re.fullmatch(r"word/(?:header|footer)[0-9]+\.xml", name), (stem, name)
                    changes.extend((name, kind, values) for kind, values in check_header_insets(old, new))
        if stem == "yantai-03":
            assert len(changes) == 2, changes
            assert {k for _, k, _ in changes} == {"dml", "vml"}, changes
            assert all(n.startswith("word/footer") and values == (0, 0, 0, 0)
                       for n, _, values in changes), changes
            published = output / candidate.name
            shutil.copyfile(candidate, published)
            ledger.append(f"{sha256(published.read_bytes()).hexdigest()}  {published.name}\n")
        print(f"{stem}: {len(changes)} native header/footer inset declarations, no other package changes", flush=True)
    with (output / "VERIFICATION.txt").open("a", encoding="ascii", newline="\n") as log:
        log.write("".join(ledger))
