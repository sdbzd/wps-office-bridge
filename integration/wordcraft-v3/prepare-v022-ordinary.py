"""Reconstruct the independent ordinary-document v0.22 candidate in disposable CI checkouts."""
import argparse
import hashlib
import json
import os
import pathlib
import re
import subprocess

p = argparse.ArgumentParser()
p.add_argument("bridge", type=pathlib.Path)
p.add_argument("wordcraft", type=pathlib.Path)
p.add_argument("craft", type=pathlib.Path)
p.add_argument("--source-only", action="store_true", help="Verify exact source overlays and dependency preimages; do not verify font checkout or invoke Cargo")
args = p.parse_args()
bridge, wc, craft = [x.resolve() for x in (args.bridge, args.wordcraft, args.craft)]
base = bridge / "integration/wordcraft-v3"

def git(repo, *args, env=None, data=None):
    return subprocess.check_output(["git", "-C", str(repo), *args], input=data, env=env).decode("utf-8").strip()

def require(ok, msg):
    if not ok:
        raise SystemExit(msg)

def sha256(data):
    return hashlib.sha256(data).hexdigest()

def git_blob(data):
    return hashlib.sha1(f"blob {len(data)}\0".encode("ascii") + data).hexdigest()

def index_entry(repo, rel):
    raw = git(repo, "ls-files", "--stage", "--", rel)
    if not raw:
        return None
    m = re.fullmatch(r"100644 ([0-9a-f]{40}) 0\t" + re.escape(rel), raw)
    require(m is not None, f"not an ordinary exact staged entry: {rel}")
    return m.group(1)

def patch(repo, item):
    rel = item["path"]
    path = (bridge / rel).resolve()
    require(path.is_relative_to(bridge) and path.is_file(), f"bad overlay path: {rel}")
    data = path.read_bytes()
    require(len(data) == item["bytes"] and sha256(data) == item["sha256"]
            and git_blob(data) == item["blob"], f"overlay identity mismatch: {rel}")
    git(repo, "apply", "--check", "-", data=data)
    git(repo, "apply", "--index", "-", data=data)

def apply_reviewed(repo, spec):
    require(git(repo, "rev-parse", "HEAD") == spec["commit"], f"unexpected checkout {repo.name}")
    require(git(repo, "rev-parse", "HEAD^{tree}") == spec["base_tree"], f"wrong base tree: {repo.name}")
    require(not git(repo, "status", "--porcelain"), f"dirty checkout: {repo.name}")
    for rel, pin in spec["files"].items():
        require(isinstance(pin, dict) and set(pin) == {"before", "after"}
                and (pin["before"] is None or isinstance(pin["before"], str)
                     and re.fullmatch(r"[0-9a-f]{40}", pin["before"]) is not None)
                and isinstance(pin["after"], str)
                and re.fullmatch(r"[0-9a-f]{40}", pin["after"]) is not None,
                f"invalid overlay pin schema: {rel}")
        require(index_entry(repo, rel) == pin["before"], f"wrong overlay preimage: {rel}")
    paths = [item["path"] for item in spec["patches"]]
    require(len(paths) == len(set(paths)), "duplicate overlay")
    for item in spec["patches"]:
        patch(repo, item)
    actual = git(repo, "diff", "--cached", "--name-only", "--no-renames").splitlines()
    require(set(actual) == set(spec["files"]) and len(actual) == len(spec["files"]),
            f"wrong staged source paths: {repo.name}")
    for rel, pin in spec["files"].items():
        require(index_entry(repo, rel) == pin["after"], f"wrong combined postimage: {rel}")
    git(repo, "diff", "--cached", "--check")
    tree = git(repo, "write-tree")
    require(tree == spec["final_tree"], f"wrong integrated tree: {repo.name}")
    return tree

manifest_data = (base / "v022-ordinary-pins.json").read_bytes()
pins = json.loads(manifest_data)
require(pins.get("schema") == 1 and pins.get("ready") is True and not pins.get("pending"),
        "v0.22 candidate pins are not finalized; do not build")
require(pins["version"] == "0.22.0", "wrong upstream version")
require(pins.get("integration_revision") == "ordinary-v022-r1-source-candidate", "wrong integration revision")
word_sha = pins["wordcraft"]["commit"]
craft_sha = pins["craft"]["commit"]
require(word_sha == "e059dd7ec2d5477a367195d7789ad085a39a8368", "wrong WordCraft release")
require(craft_sha == "c09cc994ba803972cbf7ae7f0c911035a6f43ce4", "wrong pinned Craft")
require(pins["i18n"] == "02f5956811881daad9ea25c87501671b1e140a97", "wrong translations pin")
require(pins["fonts"] == "b076417b5880bd4154bd22f00695b1d28c6bea83", "wrong font pin")
require(len(pins["craft"]["patches"]) == 5 and len(pins["craft"]["files"]) == 25
        and len(pins["wordcraft"]["patches"]) == 23 and len(pins["wordcraft"]["files"]) == 44,
        "wrong integration inventory")
# The upstream font tree contains real Git blobs, not LFS pointers.
# Recheck the complete default native resource set against the exact manifest;
# the optional LXGW face is deliberately not in this 13-face list.
if not args.source_only:
    font_repo = bridge.parent / "craft-fonts"
    require(git(font_repo, "rev-parse", "HEAD") == pins["fonts"], "wrong font checkout")
    require(git(font_repo, "rev-parse", "HEAD^{tree}") == pins["font_tree"], "wrong font tree")
    require(len(pins["font_files"]) == 13, "wrong native font count")
    for item in [pins["font_manifest"], *pins["font_files"]]:
        path = (font_repo / item["path"]).resolve()
        require(path.is_relative_to(font_repo) and path.is_file(), "missing pinned font resource")
        data = path.read_bytes()
        require(len(data) == item["bytes"] and sha256(data) == item["sha256"]
                and git_blob(data) == item["blob"], f"wrong font resource: {item['path']}")
notices = pins["notices"]
notice_data = (bridge / notices["path"]).read_bytes()
require(len(notice_data) == notices["bytes"] and sha256(notice_data) == notices["sha256"]
        and git_blob(notice_data) == notices["blob"], "wrong embedded resource notices")
tree = apply_reviewed(craft, pins["craft"])

env = dict(os.environ, GIT_AUTHOR_NAME="WPSIO CI", GIT_AUTHOR_EMAIL="ci@example.invalid",
           GIT_COMMITTER_NAME="WPSIO CI", GIT_COMMITTER_EMAIL="ci@example.invalid",
           GIT_AUTHOR_DATE="2026-12-28T00:00:00Z", GIT_COMMITTER_DATE="2026-12-28T00:00:00Z")
candidate = git(craft, "-c", "commit.gpgsign=false", "commit-tree", tree, "-p", craft_sha,
                "-m", "WPSIO checked v0.22.0 ordinary document overlays", env=env)
require(candidate == pins["craft"]["candidate"], "wrong deterministic runner-local Craft commit")
git(craft, "update-ref", "refs/heads/wpsio-v022-ordinary-ci", candidate)
word_tree = apply_reviewed(wc, pins["wordcraft"])

old = b"https://github.com/storytold/craft-libs"
url = craft.as_uri().encode("ascii")
# v0.22 ui-egui declares craft-fonts-build directly twice (runtime and build).
# Both declarations must share the exact same runner-local source as the workspace.
dependency_sources = [("Cargo.toml", 41), ("Cargo.lock", 112), ("crates/ui-egui/Cargo.toml", 2)]
require(set(pins["locks"]) == {fname for fname, _ in dependency_sources}, "wrong lock source set")
rewritten = []
for fname, expected in dependency_sources:
    path = wc / fname
    pinned = pins["locks"][fname]["blob"]
    require(pins["locks"][fname]["substitutions"] == expected
            and git(wc, "rev-parse", f"HEAD:{fname}") == pinned
            and index_entry(wc, fname) == pinned
            and not git(wc, "status", "--porcelain", "--", fname),
            f"wrong pinned dependency HEAD/index/status: {fname}")
    # Git's * text=auto permits native Windows checkout line endings.
    # Read exact object bytes without decoding/stripping; reject any checkout
    # variation except the uniform CRLF rendering of this pinned LF object.
    data = subprocess.check_output(["git", "-C", str(wc), "cat-file", "blob", f"HEAD:{fname}"])
    require(git_blob(data) == pinned and b"\r" not in data,
            f"wrong raw pinned dependency blob: {fname}")
    working = path.read_bytes()
    require(working == data or working == data.replace(b"\n", b"\r\n"),
            f"unexpected dependency working bytes: {fname}")
    checkout = "LF" if working == data else "CRLF"
    print(f"dependency-preimage={fname} git-blob={pinned} raw-bytes={len(data)} "
          f"checkout={checkout} working-bytes={len(working)} working-blob={git_blob(working)}")
    lines = data.splitlines(keepends=True)
    hits = [line for line in lines if old in line and craft_sha.encode() in line]
    require(len(hits) == expected, f"unexpected pinned source count in {fname}: {len(hits)}")
    rewritten.append((path, b"".join(line.replace(old, url).replace(craft_sha.encode(), candidate.encode())
        if line in hits else line for line in lines)))
for path, data in rewritten:
    path.write_bytes(data)
git(wc, "diff", "--check")
print(f"wordcraft={word_sha}\nwordcraft-tree={word_tree}\ncraft-libs-base={craft_sha}\ncraft-libs-tree={tree}\ncraft-libs-candidate={candidate}")
print("wordcraft-version=" + pins["version"])
print("integration-revision=" + pins["integration_revision"])
print("craft-i18n=" + pins["i18n"])
print("craft-fonts=" + pins["fonts"])
print("third-party-notices-sha256=" + notices["sha256"])
print("integration-pins-sha256=" + sha256(manifest_data))
print("combined-lock-sha256=" + sha256((wc / "Cargo.lock").read_bytes()))

if args.source_only:
    print("verification=source-only; fonts and Cargo not verified")
    raise SystemExit(0)

# Cargo can canonicalize Git source IDs and resolve edges differently after a
# runner-local source substitution. Seed it with the pinned lock and allow
# only representation changes of the exact craft-libs source, never upgrades.
import tomllib
lock = wc / "Cargo.lock"
def identities():
    doc = tomllib.loads(lock.read_text(encoding="utf-8"))
    ids = set()
    for row in doc["package"]:
        source = row.get("source", "")
        if source.startswith("git+" + craft.as_uri() + "?"):
            require(source == f"git+{craft.as_uri()}?rev={candidate}#{candidate}",
                    "unexpected runner-local craft-libs revision")
            source = "craft-libs-pinned"
        elif source.startswith("git+" + old.decode() + "?"):
            raise SystemExit(f"upstream Craft source survived runner-local substitution: {row['name']} {row['version']} {source}")
        ids.add((row["name"], row["version"], source, row.get("checksum", "")))
    return ids

before = identities()
subprocess.run(["cargo", "metadata", "--format-version", "1"], cwd=wc,
               stdout=subprocess.DEVNULL, check=True)
after = identities()
added, removed = after - before, before - after
require(not added and not removed,
        f"pinned package identities changed: added={sorted(added)!r}; removed={sorted(removed)!r}")
print("normalized-lock-sha256=" + hashlib.sha256(lock.read_bytes()).hexdigest())
