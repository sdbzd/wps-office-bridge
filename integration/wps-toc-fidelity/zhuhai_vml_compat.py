"""Opt-in WPS Writer VML compatibility probe for the verified Zhuhai flowchart.

This is an experimental post-conversion adapter, not enabled in ordinary exports.
The native source is matched by full SHA-256; other inputs are rejected.
"""
from argparse import ArgumentParser
from collections import Counter
from copy import copy
from hashlib import sha256
from html import escape
from pathlib import Path
import re
from xml.etree import ElementTree as ET
from zipfile import ZipFile

SOURCE = "9b2c0c78e25ba45f092fe36b44cd57f8d49f134ba5eadcb145dd0c87e20ee099"
PART = "word/document.xml"
A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
P = "{http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing}"
S = "{http://schemas.microsoft.com/office/word/2010/wordprocessingShape}"
G = "{http://schemas.microsoft.com/office/word/2010/wordprocessingGroup}"

def require(ok, msg):
    if not ok:
        raise ValueError(msg)

def one(items, msg):
    items = list(items)
    require(len(items) == 1, msg)
    return items[0]

def integer(element, name):
    require(element is not None and re.fullmatch(r"-?\d+", element.get(name, "")), "missing geometry")
    v = int(element.get(name))
    require(-250000000 <= v <= 250000000, "unexpected geometry")
    return v

def atts(**attributes):
    return "".join(f' {name}="{escape(str(value), quote=True)}"' for name, value in attributes.items())

def points(v):
    return f"{v / 12700:g}pt"

def color(node):
    child = one(node, "non-solid or complex paint")
    require(child.tag == A+"srgbClr" and not len(child) and re.fullmatch("[a-fA-F0-9]{6}", child.get("val", "")), "non-RGB paint")
    return "#"+child.get("val")

def render_shape(raw, e, index):
    nv = e.find(S+"cNvPr")
    require(nv is not None and not list(nv), "unexpected shape metadata")
    sp = e.find(S+"spPr")
    require(sp is not None, "missing shape geometry")
    tr = sp.find(A+"xfrm")
    g = sp.find(A+"prstGeom")
    require(g is not None and g.get("prst") in ("rect","roundRect","rightArrow"), "unsupported shape")
    preset = g.get("prst")
    av = g.find(A+"avLst")
    require(av is not None and not len(av), "explicit preset adjustment")
    require(tr is not None and not (set(tr.attrib)-{"rot"}), "unsupported transform")
    pos, size = tr.find(A+"off"),tr.find(A+"ext")
    left, top, width, height = integer(pos,"x"),integer(pos,"y"),integer(size,"cx"),integer(size,"cy")
    require(width > 0 and height > 0, "zero-size shape")
    style = f"position:absolute;left:{left};top:{top};height:{height};width:{width};"
    if tr.get("rot"):
        rotation=integer(tr,"rot")
        require(rotation in (5400000,10800000), "unexpected rotation")
        style+=f"rotation:{rotation * 65536 // 60000}f;"
    boxes = re.findall(r"<w:txbxContent\b[^>]*>.*?</w:txbxContent>",raw,re.S)
    require(len(boxes)<=1,"unsupported text box")
    tag = {"rect":"shape" if boxes else "rect","roundRect":"roundrect","rightArrow":"shape"}[preset]
    spt = {"rect":202 if boxes else 1,"roundRect":2,"rightArrow":13}[preset]
    attrs={"id":f"WPSIO Shape {index}","o:spid":f"_x0000_s{4000+index}","o:spt":spt,
           "style":style,"coordsize":"21600,21600"}
    if spt in (13,202):
        attrs["type"]=f"#_x0000_t{spt}"
    if spt==13:
        attrs["adj"]="12432,5400"
    if spt==2:
        attrs["arcsize"]="0.166666666666667"
    fill=sp.find(A+"solidFill")
    require(fill is not None or sp.find(A+"noFill") is not None,"unsupported missing fill")
    attrs["filled"]="t" if fill is not None else "f"
    if fill is not None: attrs["fillcolor"]=color(fill)
    line=sp.find(A+"ln")
    require(line is not None, "missing line")
    ln=line.find(A+"solidFill")
    require(ln is not None or line.find(A+"noFill") is not None,"unsupported line")
    attrs["stroked"]="t" if ln is not None else "f"
    if ln is not None:
        extras={"linestyle":"thickThin"} if spt==2 else {}
        stroke="<v:stroke"+atts(weight=points(integer(line,"w")),color=color(ln),joinstyle="round",**extras)+"/>"
    else:
        stroke='<v:stroke on="f"/>'
    textbox="<v:textbox>"+boxes[0]+"</v:textbox>" if boxes else ""
    return ("<v:"+tag+atts(**attrs)+">"+'<v:fill on="'+attrs["filled"]+'" focussize="0,0"/>'+stroke
            +'<v:imagedata o:title=""/><o:lock v:ext="edit" aspectratio="f"/>'+textbox+"</v:"+tag+">")

def adapt(xml):
    # Keep other XML bytes, relationships, text, and package entries unchanged.
    require("mc:AlternateContent" not in xml, "output already contains an alternate representation")
    (raw,) = re.findall(r"<w:drawing\b[^>]*>.*?</w:drawing>",xml,re.S)
    require(not re.search(r"\br:(id|embed|link)\s*=",raw),"shape has external relationships")
    parsed=ET.fromstring(xml)
    group=one(parsed.iter(G+"wgp"),"not one native flowchart")
    anchor=one(parsed.iter(P+"anchor"),"not one anchor")
    require(anchor.find(P+"wrapNone") is not None,"unexpected wrap")
    hp,vp=anchor.find(P+"positionH"),anchor.find(P+"positionV")
    require(hp.get("relativeFrom")=="column" and vp.get("relativeFrom")=="paragraph","unexpected anchor base")
    dx,dy=[int(n.findtext(P+"posOffset")) for n in (hp,vp)]
    extent=anchor.find(P+"extent")
    gs=group.find(G+"grpSpPr").find(A+"xfrm")
    coord=gs.find(A+"chExt")
    size=(integer(extent,"cx"),integer(extent,"cy"))
    coordinates=(integer(coord,"cx"),integer(coord,"cy"))
    require(all(c==s*20 and s>0 for c,s in zip(coordinates,size)),"unexpected group scale")
    children=group.findall(S+"wsp")
    require([n.tag for n in group][:2]==[G+"cNvGrpSpPr",G+"grpSpPr"] and len(group)==17,"unexpected grouped drawing")
    require(Counter(n.find(S+"spPr").find(A+"prstGeom").get("prst") for n in children)
            =={"rect":2,"roundRect":7,"rightArrow":6},"unexpected flowchart profile")
    chunks=re.findall(r"<wps:wsp\b[^>]*>.*?</wps:wsp>",raw,re.S)
    require(len(chunks)==len(children)==15,"unexpected shape count")
    style=("position:absolute;left:0pt;margin-left:"+points(dx)+";margin-top:"+points(dy)
            +";height:"+points(size[1])+";width:"+points(size[0])
            +";z-index:251659264;mso-width-relative:page;mso-height-relative:page;")
    start=('<w:pict xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office">'
           '<v:group'+atts(id="WPSIO Group",**{"o:spid":"_x0000_s4000","o:spt":203},
                    style=style,coordsize=f"{coordinates[0]},{coordinates[1]}")+">")
    pict=start+"".join(render_shape(t,n,i) for i,(t,n) in enumerate(zip(chunks,children),1))+"</v:group></w:pict>"
    require(re.findall(r"<w:txbxContent\b[^>]*>.*?</w:txbxContent>",pict,re.S)
            ==re.findall(r"<w:txbxContent\b[^>]*>.*?</w:txbxContent>",raw,re.S),"text box content changed")
    out=xml.replace(raw,pict,1)
    ET.fromstring(out)
    return out

def main():
    p=ArgumentParser(description=__doc__)
    p.add_argument("source_wps",type=Path)
    p.add_argument("converted_docx",type=Path)
    p.add_argument("compatibility_docx",type=Path)
    a=p.parse_args()
    require(a.source_wps.stat().st_size<2_000_000 and sha256(a.source_wps.read_bytes()).hexdigest()==SOURCE,"unverified native source")
    with ZipFile(a.converted_docx) as z:
        infos=z.infolist()
        require(len(infos)<128 and sum(i.file_size for i in infos)<30_000_000,"unexpected package size")
        require(len(set(z.namelist()))==len(infos),"duplicate archive parts")
        adapted=adapt(z.read(PART).decode()).encode()
        with ZipFile(a.compatibility_docx,"x") as out:
            for entry in infos:
                out.writestr(copy(entry),adapted if entry.filename==PART else z.read(entry.filename))
        with ZipFile(a.compatibility_docx) as out:
            require(out.testzip() is None and [n for n in z.namelist() if z.read(n)!=out.read(n)]==[PART],"unexpected package edit")

if __name__=="__main__":
    main()
