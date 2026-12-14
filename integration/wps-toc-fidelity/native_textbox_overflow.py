from pathlib import Path
from zipfile import ZipFile
from hashlib import sha256
from xml.etree import ElementTree as E
from subprocess import run
import shutil
import sys

W="{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
P=W+"p"; PR=W+"pPr"; O=W+"overflowPunct"; BOX=W+"txbxContent"; T=W+"t"
TARGET="并出证或出具批复意见"


def verify_zhuhai(a, b):
    with ZipFile(a) as x, ZipFile(b) as y:
     assert x.namelist()==y.namelist()
     changed=[f for f in x.namelist() if x.read(f)!=y.read(f)]
     print("changed members",changed)
     assert changed==["word/document.xml"],changed
     na,nb=E.fromstring(x.read(changed[0])),E.fromstring(y.read(changed[0]))
     pa,pb=list(na.iter(P)),list(nb.iter(P))
     assert len(pa)==len(pb)
     boxed={e for box in nb.iter(BOX) for e in box.iter(P)}
     added=[]
     for i,(before,after) in enumerate(zip(pa,pb,strict=True)):
      bpr,apr=before.find(PR),after.find(PR)
      bo=bpr.find(O) if bpr is not None else None
      ao=apr.find(O) if apr is not None else None
      if bo is not None:
       assert ao is not None and E.tostring(ao)==E.tostring(bo),i
      elif ao is not None:
       assert after in boxed,(i,E.tostring(after))
       assert ao.attrib in ({},{W+"val":"0"}),(i,ao.attrib)
       added.append((i,ao.attrib,"".join(t.text or "" for t in after.iter(T))))
       apr.remove(ao)
       if bpr is None and len(apr)==0 and not apr.attrib:after.remove(apr)
     print("overflow directives", len(added), "paragraph indexes", [i for i, _, _ in added])
     assert len(added)==6 and sum(TARGET in text for _,_,text in added)==1,added
     assert E.tostring(na)==E.tostring(nb)

def run_textbox_overflow(lib, work, output, fixtures, opt, env):
    name = "native_textbox_overflow_pair"
    root = Path(__file__).resolve().parent
    shutil.copyfile(root / (name + ".rs"), lib / "crates/docx/examples" / (name + ".rs"))
    run(["cargo", "test", "--locked", *opt, "-p", "craft-doc-binary",
         "native_direct_textbox_overflow_keeps"], cwd=lib, env=env, check=True)
    retained = []
    for original in [*fixtures, "--ordinary"]:
        sample = original.stem if isinstance(original, Path) else "ordinary"
        a = work / (sample + "-overflow-baseline.docx")
        b = work / (sample + "-overflow-candidate.docx")
        run(["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example", name, "--",
             str(original), str(a), str(b)], cwd=lib, env=env, check=True)
        if sample == "zhuhai-03":
            verify_zhuhai(a, b)
            retained = [a, b]
            approved_wps = original
        else:
            assert a.read_bytes() == b.read_bytes(), sample
            print(f"{sample}: byte-identical")
    assert len(retained) == 2
    compatibility = work / "zhuhai-03-wps-vml-compat.docx"
    run([sys.executable, str(root / "zhuhai_vml_compat.py"), str(approved_wps), str(retained[1]),
         str(compatibility)], check=True)
    retained.append(compatibility)
    target = output / "native-zhuhai-textbox-overflow"
    target.mkdir()
    for path in retained:
        shutil.copyfile(path, target / path.name)
    (target / "SHA256SUMS.txt").write_text("".join(
        f"{sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in retained
    ), encoding="ascii", newline="\n")
