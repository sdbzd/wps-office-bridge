import argparse, hashlib, os, pathlib, re, subprocess

p = argparse.ArgumentParser()
p.add_argument("bridge", type=pathlib.Path)
p.add_argument("wordcraft", type=pathlib.Path)
p.add_argument("craft", type=pathlib.Path)
args = p.parse_args()
bridge, wc, craft = [x.resolve() for x in (args.bridge, args.wordcraft, args.craft)]
base = bridge / "integration/wordcraft-v3"
word_sha = "2082c6265a5bad3c2cf3db4d6f3678a48c75c9a5"
craft_sha = "823197fcff9ec689f6e09abca9d6976f64f06f84"
craft_tree = "9b1a3e203f7e0acc67338901f9186f1b33c38258"
ui_sha = "bd1c4c7073c3f59d3c02f5608dca387fb2d8ae98eb2bcba97838bf53e067291a"

def git(repo, *args, env=None, data=None):
    return subprocess.check_output(["git", "-C", str(repo), *args], input=data, env=env).decode().strip()

def require(ok, msg):
    if not ok:
        raise SystemExit(msg)

def patch(repo, rel, digest):
    path = (bridge / rel).resolve()
    require(path.is_relative_to(bridge) and path.is_file(), f"bad patch path {rel}")
    data = path.read_bytes().replace(b"\r\n", b"\n")
    require(hashlib.sha256(data).hexdigest() == digest, f"hash mismatch {rel}")
    git(repo, "apply", "--check", "-", data=data)
    git(repo, "apply", "--index", "-", data=data)

for repo, rev in [(wc, word_sha), (craft, craft_sha)]:
    require(git(repo, "rev-parse", "HEAD") == rev, f"unexpected checkout {repo.name}")
    require(not git(repo, "status", "--porcelain"), f"dirty checkout {repo.name}")
require(git(craft, "rev-parse", "HEAD^{tree}") == craft_tree, "wrong craft-libs base tree")
rows = (base / "craft-libs.sha256").read_text(encoding="ascii").splitlines()
require(len(rows) == 42, "expected 19 base overlays and twenty-three V3 supplemental patches")
require(rows[23].startswith("2e74f3d37a4867b3f4d84c4926a102774fb7ea1d0cc8738a2dd46a34fbb307d5  "), "V3 checked width overlay missing")
require(rows[24] == "b818fa9caca640d405b3c730061d2027bc41b45817757e37922e7c72bda5b308  integration/wordcraft-v3/native-autofit-dxa.patch", "V3 AutoFit width overlay missing")
require(rows[25] == "0c4eb71cd67e463644b2f513e50bfa1f25f4328628aa8989e8246db6ae50a087  integration/wordcraft-v3/read-split-page-break.patch", "V3 DOCX split mark read overlay missing")
require(rows[26] == "8fe94bd821ed500e76876cb9c449154c94d686bccf64f062ddb002bbe5cff181  integration/wordcraft-v3/read-character-spacing-control.patch", "V3 DOCX character spacing read overlay missing")
require(rows[27] == "76d11308a9318b454e08aa5395481257d2180384ec27bd48a52ba7f137b9b1cb  integration/wordcraft-v3/direct-table-indent.patch", "V3 direct table indent overlay missing")
require(rows[28] == "f56ae93bfb212b7ef4541b16f1018c6e45224b3aa74844e942eefbbe7cf9e48d  integration/wordcraft-v3/native-common-textbox-page-format.patch", "V3 native textbox overflow and section page format overlay missing")
require(rows[29] == "140a53d9690f8c993d59466de44c6122bc5dde4cf3e3da7eb8e8b0f6867dca51  integration/wordcraft-v3/fast-scroll-canvas.patch", "V3 fast-scroll text press overlay missing")
require(rows[30] == "b321c69b866957d2e5164e41edeb4bb801519ebeb35144588c40778d09452f14  integration/wordcraft-v3/native-default-tab.patch", "V3 native default tab stop overlay missing")
require(rows[31] == "37c2cfb740b9742eefe077bf9a9c132824300387fb5fe358c4abc2a2c7abc6cc  integration/wordcraft-v3/native-list-declarations.patch", "V3 list declaration bounds overlay missing")
require(rows[32] == "d992eab0a8bd4961b927a5015fbf6e0f5d1dd820bc2d0363a763dfdaec68d4f6  integration/wordcraft-v3/cross-section-rulers-craft.patch", "V3 cross-section passive rulers overlay missing")
require(rows[33] == "d8498024f9ecd3b870ae5fcd29748859b18dec3c1c95018f603d6a6d136479a5  integration/wordcraft-v3/native-script-position.patch", "V3 native script and position overlay missing")
require(rows[34] == "a0bea9c7f7329f4611079644b21bf683464e33ded12a0c25e175a1c4d2d7e1aa  integration/wordcraft-v3/docx-paragraph-line-spacing.patch", "V3 DOCX paragraph line spacing overlay missing")
require(rows[35] == "d63b94bf421d55b0cbf6ab1dc967bece3148cf50bb7b2d24ccb879089a4cf3e1  integration/wordcraft-v3/native-char-scale.patch", "V3 native character horizontal scale overlay missing")
require(rows[36] == "278d80b41c1188913e97d903dfaad926cf0b7c6c8f177dc0cf45effefdf5096e  integration/wordcraft-v3/native-highlight-ico.patch", "V3 native highlight palette overlay missing")
require(rows[37] == "2fe3ad4ddd7d72ada41a72956db6c560fa0e942d0d1c93bd581f093f01587fc8  integration/wordcraft-v3/native-kern.patch", "V3 Test.8 native kerning reader overlay missing")
require(rows[38] == "580b2ca190dc708874d1e400e66d78e4d626640a20bf07be44182c434ee98f33  integration/wordcraft-v3/native-kern-writer.patch", "V3 Test.8 native kerning writer overlay missing")
require(rows[39] == "2b6b776af3f614582cda08a8c4b8cec616ed0bf041bd9c25528031d214bb2964  integration/wordcraft-v3/native-word-wrap.patch", "V3 Test.8 native word-wrap reader overlay missing")
require(rows[40] == "99729e76ef4ed7cb21e88a6b7c1c62a84c956f4484e50003c52084abd3f3b4f7  integration/wordcraft-v3/native-bilingual-language.patch", "V3 Test.9 measured bilingual language overlay missing")
require(rows[41] == "4beddc2c016d929a696db256701e9bf849eefb13526077fe28476f965f9af693  integration/wordcraft-v3/native-font-alignment.patch", "V3 Test.9 native font alignment overlay missing")
seen = set()
for row in rows:
    require(re.fullmatch(r"[0-9a-f]{64}  [A-Za-z0-9_/.-]+\.patch", row) is not None, "bad hash manifest row")
    digest, rel = row.split("  ")
    require(rel not in seen, f"duplicate overlay {rel}")
    seen.add(rel)
    patch(craft, rel, digest)
# Bind the combined reviewed source files, not just individual patch hashes.
for fname, digest in [
    ("crates/doc-binary/src/fmt.rs", "b8f525d2d5b8093df9f345850193da99691adc0b"),
    ("crates/doc-binary/src/sprm.rs", "5cb8ca7a0a28faa82a362b9a5bd60c50d4f456e0"),
    ("crates/doc-binary/src/write/grpprl.rs", "8632e090a15373794b2501f33f3fc284546e13a8"),
]:
    require(git(craft, "rev-parse", f":{fname}") == digest, f"unexpected combined Craft source {fname}")
git(craft, "diff", "--cached", "--check")
tree = git(craft, "write-tree")
env = dict(os.environ, GIT_AUTHOR_NAME="WPSIO CI", GIT_AUTHOR_EMAIL="ci@example.invalid",
           GIT_COMMITTER_NAME="WPSIO CI", GIT_COMMITTER_EMAIL="ci@example.invalid",
           GIT_AUTHOR_DATE="2026-12-16T00:00:00Z", GIT_COMMITTER_DATE="2026-12-16T00:00:00Z")
candidate = git(craft, "-c", "commit.gpgsign=false", "commit-tree", tree, "-p", craft_sha, "-m", "WPSIO checked V3 overlays", env=env)
git(craft, "update-ref", "refs/heads/wpsio-v3-ci", candidate)
patch(wc, "release/windows-rc1/wordcraft/0001-native-wps-import-2082c626.patch", ui_sha)
patch(wc, "integration/wordcraft-v3/native-split-settings.patch", "59c80f412c2a045f05af686957c678ea9f6592ab6ea9de213e1312ed274d7373")
patch(wc, "integration/wordcraft-v3/preserve-native-trailing-underline.patch", "a0d59f05e4c1f049a7193ed3952beb1d860dc09d19a948b3156f2e0694bae503")
patch(wc, "integration/wordcraft-v3/preserve-table-style-indent.patch", "2d2d3a3ce5cbfc53cdafade6911167377b5f7686d8a259b4c895684fdd4c8d97")
patch(wc, "integration/wordcraft-v3/layout-table-style-indent.patch", "95ae65ba8f72eb770d4102daffbe0386c79600ef1647a2776ae05161bf3c8d10")
patch(wc, "integration/wordcraft-v3/compression.patch", "f1d3c2d906a6e01d2c7c112f2f3f225fd889e407832e60feb0289a4e16b5d403")
patch(wc, "integration/wordcraft-v3/leading-break.patch", "2a503fa90e35d125ec89f67d426298022078b39ae37f047252399bf04528064e")
patch(wc, "integration/wordcraft-v3/fast-scroll-regression.patch", "c93e435739212587eecc4b925fbdca21bbfc2239488f9dc0f302f495b889a68e")
patch(wc, "integration/wordcraft-v3/cross-section-rulers-wordcraft.patch", "06db3c5ce9f4265c38dd64653c86c63591b1ea06ac035c9bffe1c039ffd1d120")
patch(wc, "integration/wordcraft-v3/native-script-position-wordcraft-docbin-test.patch", "66f6d27a9800fc3e10017fb3d2350e979a115f200892cd09616e13fd72fe29a6")
patch(wc, "integration/wordcraft-v3/docx-line-spacing-wordcraft-regression.patch", "5b4f6d30dcde13e182485acc94eea059482a0db5f86bc8fcde76e4a0c38dd2fc")
patch(wc, "integration/wordcraft-v3/native-char-scale-wordcraft-docbin-test.patch", "08454a47f6296be5cb164439cc33b312e741388b97117d3bd31f42ebfdff5723")
patch(wc, "integration/wordcraft-v3/native-highlight-ico-wordcraft-docbin-test.patch", "13d785818497c4b9626758e6ea17924309726cb71866e68d958e428af5b41066")
patch(wc, "integration/wordcraft-v3/native-word-wrap-wordcraft-docbin-test.patch", "17580e9a1258bebc009078b2f0adb4d61cc0f0af30e7d37838475f3806a0dd28")
patch(wc, "integration/wordcraft-v3/native-kern-wordcraft-docbin-test.patch", "e8ca59f88c82124e6eea2a7a8beacc6f09d312d271629f004b2aa548bd30ae4f")
patch(wc, "integration/wordcraft-v3/native-bilingual-language-wordcraft-docbin-test.patch", "e8e8cfecfc439eb9e65564ad04808f2356e0c4a60825dd14b91a2e3d1783e5c8")
patch(wc, "integration/wordcraft-v3/native-font-alignment-wordcraft-docbin-test.patch", "fb693aebb7bc71b1de77cfb39a64c092d02756aa6c64bef45f1cfb67aaf7a4e6")
patch(wc, "integration/wordcraft-v3/native-wps-save-as.patch", "7596dcf5abf5984c7a83469a0a7de9c52059c2f9d5cbc156891c9a7cb07f4639")
require(git(wc, "rev-parse", ":crates/docbin/src/tests.rs") == "9d7729eb57a0e73fd7e38773f32d0e3b22b7c122", "unexpected combined WordCraft docbin regressions")
require(git(wc, "rev-parse", ":crates/ui-egui/src/app/files.rs") == "f4292124d3f76d60752c36bde8b2a2b59bc1a51b", "unexpected WPSIO import-only Save As files.rs")
require(git(wc, "rev-parse", ":crates/ui-egui/src/app/commands.rs") == "026554c32ec620d2567db564a3c7810f5350fa21", "unexpected WPSIO import-only Save As commands.rs")
require(git(wc, "rev-parse", ":crates/ui-egui/src/file_dialogs/tests.rs") == "e99b0bc11c2c68da3fc634fc9bd31841374b4fd1", "unexpected WPSIO import-only Save As tests.rs")
old = b"https://github.com/storytold/craft-libs"
url = craft.as_uri().encode("ascii")
for fname, expected in [("Cargo.toml", 41), ("Cargo.lock", 105)]:
    path = wc / fname
    lines = path.read_bytes().splitlines(keepends=True)
    hits = [line for line in lines if old in line and craft_sha.encode() in line]
    require(len(hits) == expected, f"unexpected pinned source count in {fname}: {len(hits)}")
    path.write_bytes(b"".join(line.replace(old, url).replace(craft_sha.encode(), candidate.encode())
        if line in hits else line for line in lines))
git(wc, "diff", "--check")
print(f"wordcraft={word_sha}\ncraft-libs-base={craft_sha}\ncraft-libs-tree={tree}\ncraft-libs-candidate={candidate}")
print("combined-lock-sha256=" + hashlib.sha256((wc / "Cargo.lock").read_bytes()).hexdigest())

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
        elif source == f"git+{old.decode()}?rev={craft_sha}#{craft_sha}":
            source = "craft-libs-pinned"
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
