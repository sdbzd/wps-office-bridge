"""Run pinned upstream crates and real WPS roundtrip fixtures; no release build."""
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from pathlib import Path
from subprocess import DEVNULL, run
from tempfile import TemporaryDirectory
import os
import re
import shutil
import sys
import tarfile
import tomllib

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from prepare_writer_samples import prepare as prepare_sample

ROOT = Path(__file__).resolve().parent
FIXTURES = ("futian-01.wps", "hbut-01.wps", "yantai-04.wps", "guangan-03.wps", "ujs-paper.wps")
CRAFT_ARCHIVE_SHA = "510a649fcbcca40be7c45f5861d8aa792c4f577ab110fe251d592bad132a1cb7"
PATCHED_FILES = {
    "lib.rs": "8cf73dbb73ba594c5bc933c6389daa74789b096fd00810202a6a9b838b177cac",
    "table.rs": "0dcb2634e658a39d0256ed51e9a067f905470c8fb1a4e77076d6650541894518",
}


def checked(path, expected):
    actual = sha256(path.read_bytes()).hexdigest()
    if actual != expected:
        raise ValueError(f"SHA-256 mismatch: {path.name}: got {actual}, expected {expected}")


def download(url, target, referer=None):
    cmd = ["curl", "-fLsS", "--proto", "=https", "--proto-redir", "=https", "--max-redirs", "4",
           "--retry", "2", "--connect-timeout", "25", "--max-time", "120", "--max-filesize", "50000000",
           "--user-agent", "Mozilla/5.0", "--output", str(target)]
    if referer:
        cmd += ["--referer", referer]
    run([*cmd, url], check=True)


def get_fixtures(work, override):
    spec = ROOT.parents[1] / "tests" / "native_wps_samples.tsv"
    rows = dict((a[0], a[1:4]) for line in spec.read_text(encoding="utf-8").splitlines()
                if not line.startswith("#") and len(a := line.split("\t")) >= 4)
    curl = "curl"
    fallback = None
    if os.name == "nt":
        git_curl = Path(os.environ.get("ProgramFiles", "C:/Program Files")) / "Git" / "mingw64" / "bin" / "curl.exe"
        system_curl = Path(os.environ.get("SystemRoot", "C:/Windows")) / "System32" / "curl.exe"
        if git_curl.is_file():
            curl = str(git_curl)
            if system_curl.is_file():
                fallback = str(system_curl)

    def one(name):
        digest, url, page = rows[name]
        target = work / name
        if override:
            shutil.copyfile(override / name, target)
        else:
            _, error = prepare_sample((name, digest, url, page), work, False, curl, fallback)
            if error:
                raise RuntimeError(f"{name}: {error}")
        checked(target, digest)
        return target
    with ThreadPoolExecutor(max_workers=3) as pool:
        return list(pool.map(one, FIXTURES))


def registry(path):
    return {(p["name"], p["version"], p["checksum"])
            for p in tomllib.loads(path.read_text(encoding="utf-8"))["package"] if "checksum" in p}


def main():
    if len(sys.argv) > 2:
        raise SystemExit("usage: run.py [cached-fixture-directory]")
    override = Path(sys.argv[1]).resolve() if len(sys.argv) == 2 else None
    pins = dict(line.split("\t") for line in (ROOT / "pins.tsv").read_text().splitlines())
    ref = pins["storytold/craft-libs"]
    if not re.fullmatch(r"[0-9a-f]{40}", ref):
        raise ValueError("expected exact craft-libs revision")
    with TemporaryDirectory(prefix="wps-tables-") as folder:
        work = Path(folder)
        arc = work / "craft.tar.gz"
        download(f"https://codeload.github.com/storytold/craft-libs/tar.gz/{ref}", arc)
        checked(arc, CRAFT_ARCHIVE_SHA)
        with tarfile.open(arc) as handles:
            handles.extractall(work, filter="data")
        lib = work / "lib"
        (work / f"craft-libs-{ref}").rename(lib)
        baseline = registry(lib / "Cargo.lock")
        patches = sorted((ROOT / "patches").glob("*.patch"))
        if len(patches) != 7:
            raise ValueError("expected six feature patches and one review guard patch")
        for patch in patches:
            # Windows checkout may convert patch text to CRLF; upstream archive stays LF.
            staged = work / patch.name
            staged.write_bytes(patch.read_bytes().replace(b"\r\n", b"\n"))
            apply = ["git", "-c", "core.autocrlf=false", "-c", "core.eol=lf", "apply"]
            run([*apply, "--check", str(staged)], cwd=lib, check=True)
            run([*apply, "--verbose", str(staged)], cwd=lib, check=True)
        for file, digest in PATCHED_FILES.items():
            source = lib / "crates" / "doc-binary" / "src" / file
            if os.name == "nt":
                data = source.read_bytes()
                lf = data.replace(b"\r\n", b"\n")
                if lf != data:
                    source.write_bytes(lf)
            checked(source, digest)
        run([sys.executable, str(ROOT / "narrow.py")], cwd=work, check=True)

        docx = lib / "crates" / "docx"
        manifest = docx / "Cargo.toml"
        data = manifest.read_text(encoding="utf-8")
        marker = "[dev-dependencies]\n"
        if data.count(marker) != 1:
            raise ValueError("DOCX dev-dependencies layout changed")
        manifest.write_text(data.replace(marker, marker + 'craft-doc-binary = { path = "../doc-binary" }\n'),
                            encoding="utf-8")
        examples = docx / "examples"
        examples.mkdir(exist_ok=True)
        shutil.copyfile(ROOT / "native_tables.rs", examples / "wps_native_tables.rs")
        fixtures = get_fixtures(work, override)

        env = {**os.environ, "CARGO_INCREMENTAL": "0", "CARGO_PROFILE_DEV_DEBUG": "0"}
        run(["cargo", "metadata", "--format-version", "1"], cwd=lib, env=env, check=True, stdout=DEVNULL)
        actual = registry(lib / "Cargo.lock")
        if not actual or not actual <= baseline:
            raise ValueError(f"registry pins changed: {sorted(actual - baseline)}")
        print(f"Verified {len(actual)} exact upstream registry package pins.", flush=True)
        run(["cargo", "test", "--locked", "-p", "craft-doc-binary", "-p", "craft-docx"],
            cwd=lib, env=env, check=True)
        run(["cargo", "run", "--locked", "-p", "craft-docx", "--example", "wps_native_tables", "--",
             *(str(p) for p in fixtures)], cwd=lib, env=env, check=True)


if __name__ == "__main__":
    main()
