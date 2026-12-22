"""Test the exact native WPS TOC candidate; no app build or artifact upload."""
import argparse
from hashlib import sha1, sha256
import json
import os
from pathlib import Path
import shutil
from subprocess import DEVNULL, run
import sys
import tarfile
from tempfile import TemporaryDirectory
import tomllib

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parents[1]
sys.path.insert(0, str(REPO / "scripts"))
from prepare_writer_samples import download as download_https, parse_manifest, prepare as fetch_sample
from verify import ET, read_document, toc, verify
from verify_linked_docx import verify_linked_candidate, verify_ordinary_identical
from verify_spacing_docx import verify_spacing_candidate
from verify_widow_docx import verify_widow_candidate
from verify_table_layout_docx import verify_table_layout
from native_dxa_balance import run_dxa_balance
from verify_split_page_break_docx import verify_split_page_break
from native_page_format import run_header_page_format
from native_corpus_pair import run_east_asia, run_east_asia_cross_samples, run_pairs, run_tracking_only, run_header_insets

REF = "4d175476c6d1f5edc677553509cf88e5178de228"
ARCHIVE_SHA = "510a649fcbcca40be7c45f5861d8aa792c4f577ab110fe251d592bad132a1cb7"
REGISTRY_SHA = "21644d9c02f423b5a117b8fcf44c903e9daf602ac559c7b96d1ecb51bb512044"
NDRC_SIZE = 47_132_160
NDRC_SHA = "af4399fe7afdd0bb81a85e13a745fa67e3026618327cb3b5c2b5f193a302cfd4"
NDRC = ("ndrc.wps", NDRC_SHA,
        "https://www.ndrc.gov.cn/xxgk/zcfb/ghwb/202103/P020210323716228657730.wps",
        "https://www.ndrc.gov.cn/xxgk/zcfb/ghwb/202103/t20210323_1270124_ext.html")
SOURCES = {
    "lib.rs": "e79dfddbaf4891f2c9f3d19beedd855d16578cf3850eb970295fb8883eb070a6",
    "notes.rs": "c8a9624d71eaa51137cf29533321d8a7529b6ceacac5e844edb51e4639048cb9",
    "tests.rs": "3b77d67015135a4179bac0bc860a85997f0cd23444a9b690ecf3bfd90e368cae",
}


def checked(path, expected):
    actual = sha256(path.read_bytes()).hexdigest()
    if actual != expected:
        raise ValueError(f"SHA-256 mismatch for {path.name}: got {actual}, expected {expected}")


def curls():
    if os.name == "nt":
        git = Path(os.environ.get("ProgramFiles", "C:/Program Files")) / "Git/mingw64/bin/curl.exe"
        system = Path(os.environ.get("SystemRoot", "C:/Windows")) / "System32/curl.exe"
        if git.is_file():
            return str(git), str(system) if system.is_file() else None
    return "curl", None


def registry(lockfile):
    result = set()
    for p in tomllib.loads(lockfile.read_text(encoding="utf-8"))["package"]:
        if p.get("source") is None:
            continue
        if p["source"] == "registry+https://github.com/rust-lang/crates.io-index" and p.get("checksum"):
            result.add((p["name"], p["version"], p["source"], p["checksum"]))
        else:
            raise ValueError(f"unexpected source in narrowed crate lock: {p['name']}: {p['source']}")
    return result


def upstream_registry(lockfile):
    packages = tomllib.loads(lockfile.read_text(encoding="utf-8"))["package"]
    return {(p["name"], p["version"], p["source"], p["checksum"]) for p in packages if "checksum" in p}


TABLE_ROOT = REPO / "integration/wps-table-fidelity"
TABLE_PATCHES = {
    "01-huge.patch": "0ff27a163ff2d569dcdaf6b4276c3cf170790e7e07e95eb300f90b6142e7ed5a",
    "02-geometry.patch": "cfc79b763647660adcc34b81955dfcc9b1cbc9d375253cb6c0264831e5e97434",
    "03-vertical.patch": "894fc7fd28d801a4cbccbb912862a39851edc7c7c65259bff1ff5a937807a5bc",
    "04-padding.patch": "59a9a2c9c8ea48426afaae8c3e4ac8b254174aa7f553af1c9ed3321c71d23120",
    "05-valign.patch": "bda7be1ef6f1fdaf3f700286885bbf1b7aa9b3e3de1d845d5e867219adc87d82",
    "06-tc80-borders.patch": "83f27264188c2d2fdebe064f135d3f34fa0ebbdfa1eabefc5bfc53f767027198",
    "07-review-guards.patch": "7299d38fad7a33b53d4141934c0a4e0afde127c5de229653377b0c21f79dc426",
}
TABLE_SOURCES = {
    "lib.rs": "8cf73dbb73ba594c5bc933c6389daa74789b096fd00810202a6a9b838b177cac",
    "notes.rs": "cc06d38970299993817d8c3b626b722fa06dd05ef63455d33e382edbf3bd8dba",
    "tests.rs": "b4790a285deee4876e54e484d8dde8ecc92b7ac26e0a8b24e1f2f910fe251088",
}
NATIVE_DOCX_LINK_SHA = "754c3f42842402032c563ae79d475fdbd6ce9b8b4bad96ba9f785f59203a562a"
NATIVE_DOP_SPACING_SHA = "ba4cea0a7b57a6894fcbba6130a56454edcb3ea0abc8cacae986e119bb68a972"
NATIVE_WIDOW_SHA = "70bdacac70528f988a1820a38a5288ea29ed03df5819cfd70c9cec68ad329e95"
NATIVE_TABLE_LAYOUT_SHA = "5c8106229ba98a5668adb40ebdea2e388c8fafc847eaa02f2c33770879f39ae7"
NATIVE_SPLIT_PAGE_BREAK_SHA = "7a491fa3e0c071f99c381dfb79dbc584528524c87f44fd833a836c0068ae46a0"
JOINT_SHA = "2a625ac03a4567218884d1a1f854cf12fe3ee5eef03cf36e42c41ca2880340af"
JOINT_SOURCES = {
    "lib.rs": "5d7af1d674c559c490f901e6f19cbcdcd7d533b3fbc21faf9835a631e6a91a95",
    "notes.rs": SOURCES["notes.rs"],
    "tests.rs": "fceb671f7c0467d78072a292ed7ebae7043ccb56bd2f010fb10e4ebd758cb54c",
}
PAGE_BREAK_OFF_PATCH = REPO / "integration/patches/0003-craft-libs-page-break-before-off.patch"
PAGE_BREAK_OFF_SHA = "31a417ef8e1d17c17ea14dd9be22727aa2d427a2d042b3ee72ef968c764ee093"
PAGE_BREAK_OFF_PRE = "8c5a0db958e535727124771044b2e19de3b04264"
PAGE_BREAK_OFF_POST = "27fe3a1c5bd957b2cf1ca554729f2d9158b628a5"

TABLE_FILES = ("futian-01.wps", "hbut-01.wps", "yantai-04.wps", "guangan-03.wps", "ujs-paper.wps")


def apply_patch(lib, work, source, digest=None):
    patch = work / source.name
    patch.write_bytes(source.read_bytes().replace(b"\r\n", b"\n"))
    if digest:
        checked(patch, digest)
    cmd = ["git", "-c", "core.autocrlf=false", "-c", "core.eol=lf", "apply"]
    run([*cmd, "--check", str(patch)], cwd=lib, check=True)
    run([*cmd, str(patch)], cwd=lib, check=True)


def verify_git_blob(path, expected):
    data = path.read_bytes()
    actual = sha1(f"blob {len(data)}\0".encode("ascii") + data, usedforsecurity=False).hexdigest()
    if actual != expected:
        raise ValueError(f"unexpected Git blob for {path.name}: got {actual}, expected {expected}")


def apply_page_break_off(lib, work):
    target = lib / "crates/doc-binary/src/fmt.rs"
    verify_git_blob(target, PAGE_BREAK_OFF_PRE)
    apply_patch(lib, work, PAGE_BREAK_OFF_PATCH, PAGE_BREAK_OFF_SHA)
    verify_git_blob(target, PAGE_BREAK_OFF_POST)


def verify_sources(lib, sources):
    for name, digest in sources.items():
        file = lib / "crates/doc-binary/src" / name
        if os.name == "nt" and b"\r\n" in (content := file.read_bytes()):
            file.write_bytes(content.replace(b"\r\n", b"\n"))
        checked(file, digest)


def setup(work, supplied_archive, curl, joint=False, linked_docx=False):
    archive = work / "craft.tar.gz"
    if supplied_archive:
        shutil.copyfile(supplied_archive, archive)
    else:
        run([curl, "-fLsS", "--proto", "=https", "--proto-redir", "=https",
             "--max-redirs", "4", "--retry", "2", "--connect-timeout", "25",
             "--max-time", "120", "--max-filesize", "50000000", "--output", str(archive),
             "--", f"https://codeload.github.com/storytold/craft-libs/tar.gz/{REF}"], check=True)
    checked(archive, ARCHIVE_SHA)
    with tarfile.open(archive) as tgz:
        tgz.extractall(work, filter="data")
    lib = work / "lib"
    (work / f"craft-libs-{REF}").rename(lib)
    original_pins = upstream_registry(lib / "Cargo.lock")
    if joint:
        for name, digest in TABLE_PATCHES.items():
            apply_patch(lib, work, TABLE_ROOT / "patches" / name, digest)
        verify_sources(lib, TABLE_SOURCES)
    else:
        for name in ("lib", "notes", "tests"):
            apply_patch(lib, work, ROOT / "patches" / f"{name}.patch")
        verify_sources(lib, SOURCES)
    # Reuse the existing test-only dependency closure; leave the table workflow untouched.
    run([sys.executable, str(REPO / "integration/wps-table-fidelity/narrow.py")], cwd=work, check=True)
    manifest = lib / "crates/docx/Cargo.toml"
    src = manifest.read_text(encoding="utf-8")
    key = "[dev-dependencies]\n"
    if src.count(key) != 1:
        raise ValueError("unexpected DOCX dev-dependency section")
    manifest.write_text(src.replace(key, key + 'craft-doc-binary = { path = "../doc-binary" }\n'), encoding="utf-8", newline="\n")
    examples = lib / "crates/docx/examples"
    examples.mkdir(exist_ok=True)
    shutil.copyfile(ROOT / "toc_probe.rs", examples / "toc_probe.rs")
    if linked_docx:
        shutil.copyfile(ROOT / "toc_linked_docx.rs", examples / "toc_linked_docx.rs")
    if joint:
        shutil.copyfile(TABLE_ROOT / "native_tables.rs", examples / "wps_native_tables.rs")
    return lib, original_pins


def fetch_ndrc(work, curl, alternate):
    # This one immutable public original is larger than the shared 32 MiB
    # corpus ceiling. Leave that ceiling unchanged for all other files.
    name, digest, url, referer = NDRC
    staged = work / (name + ".part")
    cmd = [curl, "--fail", "--silent", "--show-error", "--location",
           "--proto", "=https", "--proto-redir", "=https", "--max-redirs", "4",
           "--retry", "2", "--retry-max-time", "120", "--connect-timeout", "12",
           "--max-time", "120", "--max-filesize", str(NDRC_SIZE),
           "--referer", referer, "--output", str(staged)]
    result = download_https(cmd, url, alternate)
    if result.returncode:
        raise RuntimeError(f"{name}: download failed ({result.stderr.strip() or result.returncode})")
    if staged.stat().st_size != NDRC_SIZE:
        raise ValueError(f"{name}: unexpected file size")
    checked(staged, digest)
    staged.replace(work / name)


def fixtures(work, cached, curl, alternate):
    manifest = REPO / "tests/native_wps_samples.tsv"
    match = [line.split("\t") for line in manifest.read_text(encoding="utf-8").splitlines()
             if line.startswith("hbut-01.wps\t")]
    if len(match) != 1 or len(match[0]) != 4:
        raise ValueError("expected one published hbut-01 control")
    if match[0][1] != "39b6f68b34d3b23795912a0f5726d5381ef15b9acfe8231336c631b570b1c488":
        raise ValueError("hbut-01 does not match the control oracle version")
    paths = []
    for sample in (NDRC, match[0]):
        filename, digest, _, _ = sample
        target = work / filename
        if cached:
            shutil.copyfile(cached / filename, target)
        elif filename == NDRC[0]:
            fetch_ndrc(work, curl, alternate)
        else:
            _, error = fetch_sample(sample, work, False, curl, alternate)
            if error:
                raise RuntimeError(f"{filename}: {error}")
        checked(target, digest)
        paths.append(target)
    return paths


def table_fixtures(work, cached, curl, alternate):
    rows = {row[0]: row for row in parse_manifest(REPO / "tests/native_wps_samples.tsv")}
    paths = []
    for name in TABLE_FILES:
        sample = rows[name]
        target = work / name
        if not target.exists():
            if cached:
                shutil.copyfile(cached / name, target)
            else:
                _, error = fetch_sample(sample, work, False, curl, alternate)
                if error:
                    raise RuntimeError(f"{name}: {error}")
        checked(target, sample[1])
        paths.append(target)
    return paths


def verify_joint(work, oracle):
    # Keep the original source-backed first-export digest in both stages.
    # Do not accept the old standalone reread hash: it drops native table text.
    expected = dict(oracle, ndrc_outside_text_sha256=[oracle["ndrc_outside_text_sha256"][0]] * 2)
    for stage, suffix in enumerate(("docx", "docx.reread.docx")):
        toc(ET.fromstring(read_document(work / ("toc." + suffix))), expected, stage)
        ordinary = read_document(work / ("ordinary." + suffix))
        baseline = read_document(work / ("table-control." + suffix))
        if ordinary != baseline:
            raise ValueError("no-TOC control changed relative to the exact table-only baseline")
        print(f"{suffix}: 84/84 TOC rows, 84/84 refs, 86/86 bookmark ranges; original outside text and table-only control preserved")


def keep_linked_pair(work, output):
    # Only after source, full regression and candidate differential gates passed.
    # Fail rather than overwrite a pre-existing artifact directory.
    output.mkdir(exist_ok=False)
    ledger = []
    for infile, name in (("toc.docx", "ndrc-baseline.docx"), ("toc.linked.docx", "ndrc-linked.docx")):
        path = output / name
        shutil.copyfile(work / infile, path)
        with path.open("rb") as stream:
            digest = sha256()
            while chunk := stream.read(1024 * 1024):
                digest.update(chunk)
        ledger.append(f"{digest.hexdigest()}  {name}\n")
    (output / "SHA256SUMS.txt").write_text("".join(ledger), encoding="ascii", newline="\n")
    print("Exported same-build baseline and linked candidate for a separate real-WPS check")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--fixtures", type=Path, help="local directory holding the two immutable original fixtures")
    p.add_argument("--archive", type=Path, help="local copy of the exact GitHub tar.gz")
    p.add_argument("--offline", action="store_true", help="use only already cached Cargo dependencies")
    p.add_argument("--joint", action="store_true", help="also include the verified table patch set")
    p.add_argument("--page-break-off", action="store_true", help="opt in to the verified direct-Off pagination patch")
    p.add_argument("--wps-docx-linked-toc", action="store_true",
                   help="also export and verify the opt-in native-only linked DOCX candidate")
    p.add_argument("--linked-docx-artifacts", type=Path,
                   help="retain the verified baseline/candidate DOCX pair in a new directory")
    p.add_argument("--wps-docx-spacing-artifacts", type=Path,
                   help="verify and retain same-source linked TOC baseline and DOP-spacing DOCX candidate")
    p.add_argument("--wps-docx-widow-artifacts", type=Path,
                   help="verify and retain native source widow-control A/B for Windows WPS")
    p.add_argument("--wps-docx-table-layout-artifacts", type=Path,
                   help="verify and retain isolated native missing-TableLayout A/B")
    p.add_argument("--wps-docx-split-page-break-artifacts", type=Path,
                   help="verify and retain the one source-backed page-break setting A/B")
    p.add_argument("--wps-docx-native-corpus-artifacts", type=Path,
                   help="verify three additional unmodified public WPS originals and an ordinary DOC control")
    args = p.parse_args()
    if args.wps_docx_native_corpus_artifacts and (not args.joint or any((
        args.page_break_off, args.wps_docx_linked_toc, args.linked_docx_artifacts,
        args.wps_docx_spacing_artifacts, args.wps_docx_widow_artifacts,
        args.wps_docx_table_layout_artifacts, args.wps_docx_split_page_break_artifacts,
    ))):
        p.error("native corpus mode requires --joint and no other candidate flags")
    if args.wps_docx_split_page_break_artifacts and not args.wps_docx_table_layout_artifacts:
        p.error("--wps-docx-split-page-break-artifacts requires --wps-docx-table-layout-artifacts")
    if args.wps_docx_table_layout_artifacts and not args.wps_docx_widow_artifacts:
        p.error("--wps-docx-table-layout-artifacts requires --wps-docx-widow-artifacts")
    if args.wps_docx_widow_artifacts and not args.wps_docx_spacing_artifacts:
        p.error("--wps-docx-widow-artifacts requires --wps-docx-spacing-artifacts")
    if args.wps_docx_spacing_artifacts and not args.wps_docx_linked_toc:
        p.error("--wps-docx-spacing-artifacts requires --wps-docx-linked-toc")
    if args.linked_docx_artifacts and not args.wps_docx_linked_toc:
        p.error("--linked-docx-artifacts requires --wps-docx-linked-toc")
    if args.wps_docx_linked_toc and not args.joint:
        p.error("--wps-docx-linked-toc requires --joint")
    if args.offline and (args.fixtures is None or args.archive is None):
        p.error("--offline needs --fixtures and --archive")
    curl, alternate = curls()
    with TemporaryDirectory(prefix="wps-toc-") as td:
        work = Path(td)
        lib, original_pins = setup(work, args.archive, curl, joint=args.joint, linked_docx=args.wps_docx_linked_toc)
        env = {**os.environ, "CARGO_INCREMENTAL": "0", "CARGO_PROFILE_DEV_DEBUG": "0"}
        opt = ["--offline"] if args.offline else []
        # Cargo only prunes the pinned workspace closure. Check the complete
        # normalized registry set before allowing tests or examples to run.
        run(["cargo", "metadata", "--format-version", "1", *opt], cwd=lib, env=env, check=True, stdout=DEVNULL)
        actual = registry(lib / "Cargo.lock")
        digest = sha256(json.dumps(sorted(actual), separators=(",", ":")).encode()).hexdigest()
        if len(actual) != 174 or not actual <= original_pins or digest != REGISTRY_SHA:
            raise ValueError(f"unexpected locked package set ({len(actual)}, {digest})")
        print("Verified 174 exact registry locks", flush=True)
        if args.wps_docx_native_corpus_artifacts:
            for name, digest in (
                ("joint-after-tables", JOINT_SHA),
                ("native-toc-docx-link", NATIVE_DOCX_LINK_SHA),
                ("native-dop-character-spacing", NATIVE_DOP_SPACING_SHA),
                ("native-widow-control", NATIVE_WIDOW_SHA),
                ("native-table-layout", NATIVE_TABLE_LAYOUT_SHA),
                ("native-split-page-break", NATIVE_SPLIT_PAGE_BREAK_SHA),
                ("native-grid-width-balance", "a89aa19b412cf20cfd52719545c43156b71dbe36bccba75c56f95bb497338086"),
                ("native-signed-tracking", "5098adb812e5d12b49852ca580a9232ea6c3b37d82d54cea7c5a1e435eb307cc"),
                ("native-paragraph-grid-adherence", "e9355ee9a5a66ac0b6f821da28536cd886fd557034c740b5002b9ea0286eb741"),
                ("native-header-text-insets", "832baafefa05a0894bdf4f381ec6ba27fb692e8b890e7a95dd60f2d1be33beb8"),
                ("native-header-page-format", "6fd39959c600a0fd117517bf7ce1bc5260f1b088a94e8dac2a23aabe0fb0c854"),
                ("native-preferred-dxa-balance", "77e17a83479586e6743bb2f0263560902780cfef6c90ffa12b6899c2bc5bbf1d"),
            ):
                apply_patch(lib, work, ROOT / "patches" / f"{name}.patch", digest)
                if name == "joint-after-tables":
                    verify_sources(lib, JOINT_SOURCES)
            example = "native_corpus_pair.rs"
            shutil.copyfile(ROOT / example, lib / "crates/docx/examples" / example)
            rows = {row[0]: row for row in parse_manifest(REPO / "tests/native_wps_samples.tsv")}
            run_pairs(lib, work, rows, args.wps_docx_native_corpus_artifacts, args.fixtures,
                      fetch_sample, checked, curl, alternate, opt, env)
            run(["cargo", "test", "--locked", *opt, "-p", "craft-doc-binary", "native_grid_requires_active_mode"],
                cwd=lib, env=env, check=True)
            run(["cargo", "test", "--locked", *opt, "-p", "craft-doc-binary", "native_balance_is_inverse"],
                cwd=lib, env=env, check=True)
            run(["cargo", "test", "--locked", *opt, "-p", "craft-doc-binary", "native_signed_tracking_keeps"],
                cwd=lib, env=env, check=True)
            run(["cargo", "test", "--locked", *opt, "-p", "craft-doc-binary", "native_grid_adherence_preserves"],
                cwd=lib, env=env, check=True)
            run_east_asia(lib, work, args.wps_docx_native_corpus_artifacts, opt, env)
            ndrc = work / NDRC[0]
            if args.fixtures:
                shutil.copyfile(args.fixtures / NDRC[0], ndrc)
            else:
                fetch_ndrc(work, curl, alternate)
            checked(ndrc, NDRC_SHA)
            run_east_asia_cross_samples(lib, work, args.wps_docx_native_corpus_artifacts,
                                       [work / "zhuhai-03.wps", work / "yantai-03.wps", ndrc], opt, env)
            run_tracking_only(lib, work, args.wps_docx_native_corpus_artifacts,
                              [work / "hbut-01.wps", work / "zhuhai-03.wps", work / "yantai-03.wps", ndrc], opt, env)
            run(["cargo", "test", "--locked", *opt, "-p", "craft-doc-binary", "native_header_insets_require"],
                cwd=lib, env=env, check=True)
            run_header_insets(lib, work, args.wps_docx_native_corpus_artifacts,
                              [work / "hbut-01.wps", work / "zhuhai-03.wps", work / "yantai-03.wps", ndrc], opt, env)
            example = "native_header_page_pair.rs"
            shutil.copyfile(ROOT / example, lib / "crates/docx/examples" / example)
            run(["cargo", "test", "--locked", *opt, "-p", "craft-doc-binary",
                 "native_header_page_preserves_only_explicit_uniform_numeric_format"],
                cwd=lib, env=env, check=True)
            run_header_page_format(lib, work, args.wps_docx_native_corpus_artifacts,
                                   [work / "hbut-01.wps", work / "zhuhai-03.wps", work / "yantai-03.wps", ndrc], opt, env)
            futian = work / "futian-01.wps"
            sample = rows[futian.name]
            if not futian.is_file():
                if args.fixtures:
                    shutil.copyfile(args.fixtures / futian.name, futian)
                else:
                    _, error = fetch_sample(sample, work, False, curl, alternate)
                    if error:
                        raise RuntimeError(f"{futian.name}: {error}")
            checked(futian, sample[1])
            ujs = work / "ujs-paper.wps"
            sample = rows[ujs.name]
            if not ujs.is_file():
                if args.fixtures:
                    shutil.copyfile(args.fixtures / ujs.name, ujs)
                else:
                    _, error = fetch_sample(sample, work, False, curl, alternate)
                    if error:
                        raise RuntimeError(f"{ujs.name}: {error}")
            checked(ujs, sample[1])
            run_dxa_balance(lib, work, args.wps_docx_native_corpus_artifacts,
                            [work / "hbut-01.wps", work / "zhuhai-03.wps", work / "yantai-03.wps", ndrc, futian, ujs], opt, env)
            return
        native, ordinary = fixtures(work, args.fixtures, curl, alternate)
        if args.joint:
            tables = table_fixtures(work, args.fixtures, curl, alternate)
            run(["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example", "toc_probe", "--",
                 str(ordinary), str(work / "table-control.docx")], cwd=lib, env=env, check=True)
            apply_patch(lib, work, ROOT / "patches" / "joint-after-tables.patch", JOINT_SHA)
            verify_sources(lib, JOINT_SOURCES)
        if args.wps_docx_linked_toc:
            apply_patch(lib, work, ROOT / "patches" / "native-toc-docx-link.patch", NATIVE_DOCX_LINK_SHA)
        if args.page_break_off:
            apply_page_break_off(lib, work)
        if args.wps_docx_spacing_artifacts:
            apply_patch(lib, work, ROOT / "patches" / "native-dop-character-spacing.patch", NATIVE_DOP_SPACING_SHA)
            shutil.copyfile(ROOT / "spacing_docx.rs", lib / "crates/docx/examples/spacing_docx.rs")
        if args.wps_docx_widow_artifacts:
            apply_patch(lib, work, ROOT / "patches" / "native-widow-control.patch", NATIVE_WIDOW_SHA)
            shutil.copyfile(ROOT / "widow_docx.rs", lib / "crates/docx/examples/widow_docx.rs")
        if args.wps_docx_table_layout_artifacts:
            apply_patch(lib, work, ROOT / "patches" / "native-table-layout.patch", NATIVE_TABLE_LAYOUT_SHA)
            shutil.copyfile(ROOT / "table_layout_docx.rs", lib / "crates/docx/examples/table_layout_docx.rs")
        if args.wps_docx_split_page_break_artifacts:
            apply_patch(lib, work, ROOT / "patches" / "native-split-page-break.patch", NATIVE_SPLIT_PAGE_BREAK_SHA)
            shutil.copyfile(ROOT / "split_page_break_docx.rs", lib / "crates/docx/examples/split_page_break_docx.rs")
        run(["cargo", "test", "--locked", *opt, "-p", "craft-doc-binary", "-p", "craft-docx", "--lib"],
            cwd=lib, env=env, check=True)
        for path, stem in ((native, "toc.docx"), (ordinary, "ordinary.docx")):
            run(["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example", "toc_probe", "--", str(path), str(work / stem)],
                cwd=lib, env=env, check=True)
        oracle = json.loads((ROOT / "oracle.json").read_text(encoding="utf-8"))
        if oracle["source_sha256"] != NDRC_SHA:
            raise ValueError("wrong NDRC oracle")
        if args.joint:
            verify_joint(work, oracle)
            if args.wps_docx_linked_toc:
                # Both source files were verified above by SHA before any converter read.
                for path, output in ((native, "toc.linked.docx"), (ordinary, "ordinary.linked.docx")):
                    run(["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example", "toc_linked_docx", "--",
                         str(path), str(work / output)], cwd=lib, env=env, check=True)
                verify_linked_candidate(work / "toc.docx", work / "toc.linked.docx", oracle)
                verify_ordinary_identical(work / "ordinary.docx", work / "ordinary.linked.docx")
            run(["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example", "wps_native_tables", "--",
                 *(str(path) for path in tables)], cwd=lib, env=env, check=True)
            if args.linked_docx_artifacts:
                keep_linked_pair(work, args.linked_docx_artifacts)
            if args.wps_docx_spacing_artifacts:
                candidate = work / "toc.spacing.docx"
                run(["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example", "spacing_docx", "--",
                     str(native), str(candidate)], cwd=lib, env=env, check=True)
                baseline = work / "toc.linked.docx"
                verify_spacing_candidate(baseline, candidate, args.wps_docx_spacing_artifacts)
                if args.wps_docx_widow_artifacts:
                    spacing_baseline, widow = candidate, work / "toc.widow.docx"
                    run(["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example", "widow_docx", "--",
                         str(native), str(widow)], cwd=lib, env=env, check=True)
                    verify_widow_candidate(spacing_baseline, widow, args.wps_docx_widow_artifacts)
                    if args.wps_docx_table_layout_artifacts:
                        layout = work / "toc.table-layout.docx"
                        run(["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example", "table_layout_docx", "--",
                             str(native), str(layout)], cwd=lib, env=env, check=True)
                        verify_table_layout(widow, layout, args.wps_docx_table_layout_artifacts)
                        if args.wps_docx_split_page_break_artifacts:
                            split = work / "toc.split-page-break.docx"
                            run(["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example", "split_page_break_docx", "--",
                                 str(native), str(split)], cwd=lib, env=env, check=True)
                            verify_split_page_break(layout, split, args.wps_docx_split_page_break_artifacts)
        else:
            verify(work, oracle)


if __name__ == "__main__":
    main()
