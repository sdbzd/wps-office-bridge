import hashlib, pathlib, shutil, subprocess, sys

bridge, craft = map(lambda s: pathlib.Path(s).resolve(strict=True), sys.argv[1:])
lane = bridge / "release/windows-rc1"
def git(*args, data=None):
    return subprocess.check_output(["git","-C",str(craft),*args],input=data).decode().strip()
assert git("rev-parse","HEAD") == "823197fcff9ec689f6e09abca9d6976f64f06f84"
assert git("rev-parse","HEAD^{tree}") == "9b1a3e203f7e0acc67338901f9186f1b33c38258"
assert not git("status","--porcelain")
rows=(lane/"build-overlays.sha256").read_text("ascii").splitlines()
assert len(rows)==24 and len(set(rows))==24
for row in rows:
    digest, rel=row.split("  ")
    path=(bridge/rel).resolve(strict=True)
    assert path.is_relative_to(bridge)
    data=path.read_bytes().replace(b"\r\n",b"\n")
    assert hashlib.sha256(data).hexdigest()==digest, rel
    git("apply","--check","-",data=data)
    git("apply","--index","-",data=data)
git("diff","--cached","--check")
print("craft-libs-overlays-tree="+git("write-tree"))
example=craft/"crates/docx/examples/checked_native_wps_export.rs"
assert not example.exists()
example.parent.mkdir(parents=True,exist_ok=True)
shutil.copyfile(lane/"checked_native_wps_export.rs",example)
# The already locked example links both reader and writer explicitly; normal
# craft-docx code does not depend on the reader. Add the example-only edge.
example_manifest=craft/"crates/docx/Cargo.toml"
dev=example_manifest.read_text(encoding="utf-8")
marker="[dev-dependencies]\n"
assert dev.count(marker)==1 and "craft-doc-binary =" not in dev
example_manifest.write_text(dev.replace(marker,marker+"craft-doc-binary = { workspace = true }\n",1),encoding="utf-8")
# The saved lock belongs to the native DOC/DOCX subset, not to the
# complete multidomain craft-libs workspace. Keep workspace dependencies and
# source pins unchanged and select only these two roots on the runner.
manifest=craft/"Cargo.toml"
text=manifest.read_text(encoding="utf-8")
old='members = ["crates/*"]'
assert text.count(old)==1, "unexpected workspace"
manifest.write_text(text.replace(old,'members = ["crates/doc-binary", "crates/docx"]',1),encoding="utf-8")
shutil.copyfile(lane/"Cargo.lock",craft/"Cargo.lock")
print("standalone-locked-sha256="+hashlib.sha256((craft/"Cargo.lock").read_bytes()).hexdigest())

# Cargo resolves an edited runner workspace one time before --locked mode.
# Never accept a changed package/version/source/checksum set from the reviewed lock.
import tomllib
lock=craft/"Cargo.lock"
def identities():
    rows=tomllib.loads(lock.read_text(encoding="utf-8"))["package"]
    return {(x["name"],x["version"],x.get("source",""),x.get("checksum","")) for x in rows}
before=identities()
subprocess.run(["cargo","metadata","--format-version","1"],cwd=craft,stdout=subprocess.DEVNULL,check=True)
after=identities()
assert before==after, f"Locked identity change: added={sorted(after-before)!r}, removed={sorted(before-after)!r}"
print("normalized-standalone-lock-sha256="+hashlib.sha256(lock.read_bytes()).hexdigest())
