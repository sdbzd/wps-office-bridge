from pathlib import Path
import re,tomllib,json
root=Path('lib')
path=root/'Cargo.toml'
s=path.read_text()
o=tomllib.loads(s); defs=o['workspace']['dependencies']
members=set()
def visit(p):
 name=p.relative_to(root).as_posix()
 if name in members:return
 members.add(name)
 def scan(d):
  for k,v in d.items():
   if k in ('dependencies','dev-dependencies','build-dependencies'):
    for dk,x in v.items():
     if not isinstance(x,dict):continue
     if x.get('workspace'):
      y=defs.get(dk,{})
      if isinstance(y,dict) and 'path' in y and not y['path'].startswith('vendor/'):visit((root/y['path']).resolve().relative_to(root.resolve().parent))
     elif 'path' in x:
      a=(p/x['path']).resolve()
      if (a/'Cargo.toml').is_file() and a.is_relative_to((root/'crates').resolve()):visit(a.relative_to(root.resolve().parent))
   elif k=='target' or k.startswith('cfg(') or k=='x86_64-pc-windows-msvc':
    if isinstance(v,dict):scan(v)
 result=tomllib.loads((p/'Cargo.toml').read_text())
 scan(result)
for c in ('doc-binary','docx'):visit(root/'crates'/c)
print(sorted(members))
s,n=re.subn(r'(?ms)^members\s*=\s*\[[^]]*\]', 'members = [\n'+''.join(f'  "{m}",\n' for m in sorted(members))+']',s,count=1);assert n==1
s=re.sub(r'(?ms)^default-members\s*=\s*\[[^]]*\]\n','',s,count=1)
pch=False;out=[]
for l in s.splitlines():
 if l.startswith('['):pch=l=='[patch.crates-io]'
 # GUI-only remote patches aren't in this parser test dependency closure.
 if pch and ('git =' in l) and not any(l.startswith(nx) for nx in ('kurbo ', 'skrifa ')):continue
 out.append(l)
path.write_text('\n'.join(out)+'\n')
