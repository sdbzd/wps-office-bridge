#!/usr/bin/env python3
"""Prepare an exact copy of a pinned Writer corpus; never accept a subset."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from hashlib import file_digest
from pathlib import Path
import re
import subprocess
import tempfile
import time
from urllib.parse import urlsplit


def https(url):
    value = urlsplit(url)
    if value.scheme not in {"http", "https"} or not value.netloc or value.username:
        raise ValueError(f"invalid source URL: {url}")
    return value._replace(scheme="https").geturl()


def parse_manifest(path):
    rows = []
    seen = set()
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        fields = line.split("\t")
        if len(fields) not in (3, 4):
            raise ValueError(f"{path}:{number}: expected name, SHA-256, URL, optional referer")
        name, checksum, url = fields[:3]
        if (
            not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]*", name)
            or name.casefold() in seen
            or not re.fullmatch(r"[a-f0-9]{64}", checksum)
        ):
            raise ValueError(f"{path}:{number}: invalid or duplicate file name or invalid SHA-256")
        seen.add(name.casefold())
        rows.append((name, checksum, https(url), https(fields[3]) if len(fields) == 4 else None))
    if not rows:
        raise ValueError(f"empty manifest: {path}")
    return rows


def matches(path, expected):
    if path.is_symlink() or not path.is_file():
        return False
    with path.open("rb") as file:
        return file_digest(file, "sha256").hexdigest() == expected


def retryable_transport(result):
    # Inspect the last backend's failure, not an earlier error included for diagnostics.
    details = result.stderr.rsplit("; alternate: ", 1)[-1].lower()
    return result.returncode in (7, 28, 56) or (
        result.returncode == 35 and ("connection reset" in details or "bad ecpoint" in details)
    )


def download(command, url, fallback_curl=None, runner=subprocess.run):
    # Some origins reject the default OpenSSL group. Keep verification on.
    variants = ([], ["--curves", "P-256:X25519:P-384"],
                ["--tlsv1.2", "--tls-max", "1.2", "--curves", "P-256:P-384"])
    for extra in variants:
        result = runner(command + extra + ["--", url], capture_output=True, text=True)
        if result.returncode != 35 or "bad ecpoint" not in result.stderr.lower():
            break

    # Try an alternate TLS backend only for recoverable connection failures.
    # Certificate, HTTP status and checksum errors stay hard failures.
    if retryable_transport(result) and fallback_curl and command[0] != fallback_curl:
        alternate = [fallback_curl, *command[1:], "--http1.1", "--", url]
        retry = runner(alternate, capture_output=True, text=True)
        if retry.returncode:
            retry.stderr = f"primary: {result.stderr.strip()}; alternate: {retry.stderr.strip()}"
        else:
            print(f"Alternate HTTPS transport recovered {urlsplit(url).hostname}", flush=True)
        return retry
    return result

def prepare(sample, output, verify_only, curl, fallback_curl=None):
    name, expected, url, referer = sample
    destination = output / name
    try:
        if matches(destination, expected):
            return name, None
        if verify_only:
            return name, "missing file or SHA-256 mismatch"
        with tempfile.TemporaryDirectory(prefix=".download-", dir=output) as temp:
            staged = Path(temp) / name
            command = [
                curl, "--fail", "--silent", "--show-error", "--location",
                "--proto", "=https", "--proto-redir", "=https", "--retry", "2",
                "--retry-max-time", "60", "--connect-timeout", "8", "--max-time", "25",
                "--max-filesize", "33554432", "--output", str(staged),
            ]
            if referer:
                command.extend(["--referer", referer])
            result = download(command, url, fallback_curl)
            if retryable_transport(result):
                # Reattempt this one sample after both backends report a transient failure.
                # Other downloaded samples remain hash-verified; discard partial bytes.
                staged.unlink(missing_ok=True)
                time.sleep(2)
                result = download(command, url, fallback_curl)
            if result.returncode:
                return name, f"download failed ({result.stderr.strip() or result.returncode})"
            if not matches(staged, expected):
                return name, "downloaded SHA-256 did not match the manifest"
            staged.replace(destination)
            return name, None
    except OSError as error:
        return name, str(error)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--verify-only", action="store_true")
    parser.add_argument("--curl", default="curl", help="absolute curl path when selecting a TLS backend")
    parser.add_argument("--fallback-curl", help="optional alternate TLS backend executable")
    args = parser.parse_args()
    try:
        rows = parse_manifest(args.manifest)
        if not args.verify_only:
            args.output.mkdir(parents=True, exist_ok=True)
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")
    with ThreadPoolExecutor(max_workers=6) as pool:
        results = list(pool.map(lambda row: prepare(row, args.output, args.verify_only, args.curl, args.fallback_curl), rows))
    failures = [(name, error) for name, error in results if error is not None]
    for name, error in failures:
        print(f"{name}: {error}", flush=True)
    print(f"SHA-256 verified: {len(rows) - len(failures)}/{len(rows)}", flush=True)
    return int(bool(failures))


if __name__ == "__main__":
    raise SystemExit(main())
