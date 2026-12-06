"""Compare blue footer ink bands in the pinned three-page Huangshi raster PDF.

This is a geometry check, not a glyph, pagination, or WPS Desktop check.
Both PDFs stay local. Poppler's pdftoppm is the only external dependency.
"""

import argparse
import hashlib
import json
import re
import subprocess
from pathlib import Path

REFERENCE_SHA256 = "3af56efaaab549e0a29e0a853f8f36c7ea315cb8b9e5f547c35ab255dd2e3ccb"
PAGES = (1, 2, 3)
DPI = 144
CROP_Y = 1390
CROP_HEIGHT = 230
PT_PER_PIXEL = 0.5


def blue_bands(ppm):
    """Return inclusive ink boxes, in pixels relative to the footer crop."""
    header = re.match(rb"P6\n(\d+) (\d+)\n255\n", ppm)
    if not header:
        raise ValueError("invalid Poppler P6 raster header")
    width, height = map(int, header.groups())
    if not (1170 <= width <= 1200 and height == CROP_HEIGHT):
        raise ValueError(f"unexpected footer crop dimensions {width}x{height}")
    pixels = memoryview(ppm)[header.end():]
    if len(pixels) != width * height * 3:
        raise ValueError("incomplete footer raster")
    boxes = []
    for y in range(height):
        xs = []
        row = pixels[y * width * 3:(y + 1) * width * 3]
        for x in range(width):
            r, g, b = row[x * 3:x * 3 + 3]
            if r < 125 and g > r + 15 and b > r + 30:
                xs.append(x)
        if len(xs) < 6:
            continue
        left, right = xs[0], xs[-1]
        if boxes and y <= boxes[-1][3] + 3:
            old_x0, old_y0, old_x1, _ = boxes[-1]
            boxes[-1] = (min(old_x0, left), old_y0, max(old_x1, right), y)
        else:
            boxes.append((left, y, right, y))
    return boxes


def bands_in_points(ppm):
    bands = blue_bands(ppm)
    # Start at the unique full-width rule. Page 3 of the official raster
    # has an unrelated blue speck above it; never count that as footer text.
    rules = [i for i, (x0, _, x1, _) in enumerate(bands) if (x1 - x0) * PT_PER_PIXEL >= 400]
    if len(rules) == 1:
        bands = bands[rules[0]:]
    return [
        [x0 * PT_PER_PIXEL, (y0 + CROP_Y) * PT_PER_PIXEL,
         x1 * PT_PER_PIXEL, (y1 + CROP_Y) * PT_PER_PIXEL]
        for x0, y0, x1, y1 in bands
    ]


def same_geometry(expected, actual, tolerance=1.0):
    return len(expected) == len(actual) and all(
        abs(a - b) <= tolerance
        for reference_box, candidate_box in zip(expected, actual)
        for a, b in zip(reference_box, candidate_box)
    )


def extract(program, path, page):
    return bands_in_points(subprocess.run(
        [program, "-f", str(page), "-l", str(page), "-singlefile", "-r", str(DPI),
         "-x", "0", "-y", str(CROP_Y), "-W", "1200", "-H", str(CROP_HEIGHT),
         str(Path(path).resolve())],
        capture_output=True, check=True, timeout=30,
    ).stdout)


def measure(program, reference, candidate):
    with Path(reference).open("rb") as file:
        if hashlib.file_digest(file, "sha256").hexdigest() != REFERENCE_SHA256:
            raise ValueError("reference SHA-256 does not match the pinned official raster PDF")
    pages = []
    for page in PAGES:
        expected = extract(program, reference, page)
        if (len(expected) != 2 or expected[0][2] - expected[0][0] < 400
                or not 100 <= expected[1][2] - expected[1][0] <= 140):
            raise ValueError(f"unexpected reference footer ink on physical page {page}")
        actual = extract(program, candidate, page)
        pages.append({
            "page": page,
            "reference_boxes_pt": expected,
            "candidate_boxes_pt": actual,
            "match": same_geometry(expected, actual),
        })
    return {"match": all(p["match"] for p in pages), "pages": pages}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--pdftoppm", default="pdftoppm")
    args = parser.parse_args()
    try:
        result = measure(args.pdftoppm, args.reference, args.candidate)
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        parser.exit(2, f"{error}\n")
    print(json.dumps(result, indent=2))
    return 0 if result["match"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
