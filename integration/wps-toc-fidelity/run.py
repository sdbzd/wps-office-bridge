"""Test the exact native WPS TOC candidate; no app build or artifact upload."""
import argparse
from hashlib import sha256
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
from prepare_writer_samples import download as download_https, prepare as fetch_sample
from verify import verify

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


def setup(work, supplied_archive, curl):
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
    for name in ("lib", "notes", "tests"):
        patch = work / f"{name}.patch"
        patch.write_bytes((ROOT / "patches" / patch.name).read_bytes().replace(b"\r\n", b"\n"))
        cmd = ["git", "-c", "core.autocrlf=false", "-c", "core.eol=lf", "apply"]
        run([*cmd, "--check", str(patch)], cwd=lib, check=True)
        run([*cmd, str(patch)], cwd=lib, check=True)
    for name, digest in SOURCES.items():
        checked(lib / "crates/doc-binary/src" / name, digest)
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


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--fixtures", type=Path, help="local directory holding the two immutable original fixtures")
    p.add_argument("--archive", type=Path, help="local copy of the exact GitHub tar.gz")
    p.add_argument("--offline", action="store_true", help="use only already cached Cargo dependencies")
    args = p.parse_args()
    if args.offline and (args.fixtures is None or args.archive is None):
        p.error("--offline needs --fixtures and --archive")
    curl, alternate = curls()
    with TemporaryDirectory(prefix="wps-toc-") as td:
        work = Path(td)
        lib, original_pins = setup(work, args.archive, curl)
        native, ordinary = fixtures(work, args.fixtures, curl, alternate)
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
        run(["cargo", "test", "--locked", *opt, "-p", "craft-doc-binary", "-p", "craft-docx", "--lib"],
            cwd=lib, env=env, check=True)
        for path, stem in ((native, "toc.docx"), (ordinary, "ordinary.docx")):
            run(["cargo", "run", "--locked", *opt, "-p", "craft-docx", "--example", "toc_probe", "--", str(path), str(work / stem)],
                cwd=lib, env=env, check=True)
        oracle = json.loads((ROOT / "oracle.json").read_text(encoding="utf-8"))
        if oracle["source_sha256"] != NDRC_SHA:
            raise ValueError("wrong NDRC oracle")
        verify(work, oracle)


if __name__ == "__main__":
    main()
