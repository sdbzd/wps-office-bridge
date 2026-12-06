"""Check the cached TOC on physical pages 2–5 of the pinned NDRC PDF pair.

This is a text-structure check, not visual acceptance or a full PDF diff.
Both PDFs are local inputs; no document is sent anywhere.
"""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

REFERENCE_SHA256 = "fe7642827ef37e0eba2297116cb9ec92131bb01c68166addb76ead0f285ab6ba"
FIRST, LAST = 2, 5
EXPECTED_ENTRIES = [22, 26, 26, 10]
ENTRY = re.compile(r"(.+?)\s*\.{2,}\s*([0-9]+)\s*")


def digest(path):
    with Path(path).open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def parse_pages(raw):
    """Preserve lines, physical pages, titles and numbers; ignore spacing and dot count."""
    if not raw.endswith("\f"):
        raise ValueError("missing final PDF page break")
    pages = raw[:-1].split("\f")
    if len(pages) != LAST - FIRST + 1:
        raise ValueError(f"expected {LAST - FIRST + 1} extracted pages, got {len(pages)}")
    records = []
    for page in pages:
        rows = []
        for line in page.splitlines():
            line = line.strip()
            if not line:
                continue
            match = ENTRY.fullmatch(line)
            if match:
                rows.append(("entry", "".join(match[1].split()), match[2]))
            else:
                rows.append(("text", "".join(line.split()), ""))
        records.append(rows)
    return records


def compare(reference, candidate):
    def counts(pages):
        return [sum(row[0] == "entry" for row in page) for page in pages]
    result = {
        "physical_pages": [FIRST, LAST],
        "reference_entries_per_page": counts(reference),
        "candidate_entries_per_page": counts(candidate),
        "match": reference == candidate,
        "first_differing_page": next(
            (i for i, (a, b) in enumerate(zip(reference, candidate), FIRST) if a != b), None
        ),
    }
    return result


def extract(program, path):
    cmd = [
        program, "-f", str(FIRST), "-l", str(LAST), "-layout",
        "-enc", "UTF-8", str(Path(path).resolve()), "-",
    ]
    completed = subprocess.run(cmd, capture_output=True, check=True, timeout=60)
    return parse_pages(completed.stdout.decode("utf-8"))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path, help="pinned official 147-page NDRC PDF")
    parser.add_argument("candidate", type=Path, help="PDF rendered from the paired WPS")
    parser.add_argument("--pdftotext", default="pdftotext", help="Poppler executable")
    args = parser.parse_args(argv)
    try:
        if digest(args.reference) != REFERENCE_SHA256:
            raise ValueError("official reference SHA-256 does not match")
        reference = extract(args.pdftotext, args.reference)
        candidate = extract(args.pdftotext, args.candidate)
        result = compare(reference, candidate)
        if result["reference_entries_per_page"] != EXPECTED_ENTRIES:
            raise ValueError("reference extraction no longer yields the pinned TOC counts")
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        print(f"TOC PDF check could not run: {exc}", file=sys.stderr)
        return 2
    print(json.dumps(result, indent=2))
    return 0 if result["match"] else 1


if __name__ == "__main__":
    sys.exit(main())
