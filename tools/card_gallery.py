#!/usr/bin/env python3
# implements: card-reading
"""Joins the card gallery's pictures into its sheets: one per client, appearance and language.

The pictures come from three tests that run only when asked:

    bazelisk test //crates/cli-tui:cli_tui_test --test_arg=--ignored --test_arg=card_gallery \
        --test_env=RUST_MIN_STACK=268435456 --zip_undeclared_test_outputs=false
    bazelisk test //apple/Testing/Snapshots:AlondraScreenSnapshotTests --test_filter=CardGalleryTests \
        --test_env=CARD_GALLERY=1 --zip_undeclared_test_outputs=false
    bazelisk test //apple/Testing/MacSnapshots:AlondraMacSnapshotTests --test_filter=MacCardGalleryTests \
        --test_env=CARD_GALLERY=1 --zip_undeclared_test_outputs=false

    python3 tools/card_gallery.py tui ios mac

The TUI writes HTML pages, which Chrome draws; iPhone and Mac write PNGs. Each sheet goes to
docs/captures/card-gallery/<client>-<appearance>-<language>.png.
"""

import argparse
import math
import pathlib
import re
import subprocess
import sys
import tempfile

from PIL import Image, ImageDraw, ImageFont

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "captures" / "card-gallery"
TESTLOGS = ROOT / ".bazel-links" / "bazel-testlogs"
PICTURES = {
    "tui": TESTLOGS / "crates/cli-tui/cli_tui_test/test.outputs",
    "ios": TESTLOGS / "apple/Testing/Snapshots/AlondraScreenSnapshotTests/test.outputs/card-gallery/ios",
    "mac": TESTLOGS / "apple/Testing/MacSnapshots/AlondraMacSnapshotTests/test.outputs/card-gallery/mac",
}
WIDTH = {"tui": 830, "ios": 393, "mac": 900}
COLUMNS = {"tui": 4, "ios": 7, "mac": 4}
NAME = re.compile(r"(?:card\.)?(en|es)-(light|dark)-(\d+)-(.+)\.(?:html|png)$")
BACKGROUND = {"light": (246, 246, 246), "dark": (24, 24, 27)}
INK = {"light": (40, 40, 40), "dark": (225, 225, 225)}
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"


def pictures(client: str, folder: pathlib.Path, scratch: pathlib.Path) -> dict:
    found = {}
    for path in sorted(folder.iterdir()):
        match = NAME.match(path.name)
        if not match:
            continue
        lang, theme, index, card = match.groups()
        if path.suffix == ".html":
            path = draw_page(path, scratch)
        found.setdefault((theme, lang), []).append((int(index), card, path))
    return found


def draw_page(page: pathlib.Path, scratch: pathlib.Path) -> pathlib.Path:
    rows = page.read_text().count("\n")
    png = scratch / (page.stem + ".png")
    subprocess.run(
        [CHROME, "--headless=new", "--disable-gpu", "--hide-scrollbars",
         f"--window-size=1110,{int(rows * 18.75) + 26}", f"--screenshot={png}", page.as_uri()],
        check=True, capture_output=True,
    )
    return png


def sheet(client: str, theme: str, lang: str, cards: list) -> Image.Image:
    font = ImageFont.load_default(size=15)
    columns = COLUMNS[client]
    width = WIDTH[client]
    thumbs = []
    for index, card, path in sorted(cards):
        image = Image.open(path).convert("RGB")
        image = image.resize((width, round(image.height * width / image.width)), Image.LANCZOS)
        thumbs.append((f"{index:02d} {card}", image))
    label, gap = 24, 16
    row_heights = [max(image.height for _, image in thumbs[row:row + columns])
                   for row in range(0, len(thumbs), columns)]
    canvas = Image.new("RGB", (gap + columns * (width + gap), gap + sum(h + label + gap for h in row_heights)),
                       BACKGROUND[theme])
    draw = ImageDraw.Draw(canvas)
    y = gap
    for row, height in enumerate(row_heights):
        for column, (name, image) in enumerate(thumbs[row * columns:(row + 1) * columns]):
            x = gap + column * (width + gap)
            draw.text((x, y), name, fill=INK[theme], font=font)
            canvas.paste(image, (x, y + label))
        y += height + label + gap
    return canvas


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("clients", nargs="+", choices=sorted(PICTURES))
    arguments = parser.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as scratch:
        for client in arguments.clients:
            found = pictures(client, PICTURES[client], pathlib.Path(scratch))
            if len(found) != 4 or len({len(cards) for cards in found.values()}) != 1:
                print(f"{client}: expected the same cards in light, dark, English and Spanish, found "
                      f"{ {key: len(cards) for key, cards in found.items()} }", file=sys.stderr)
                return 1
            for (theme, lang), cards in sorted(found.items()):
                target = OUT / f"{client}-{theme}-{lang}.png"
                sheet(client, theme, lang, cards).quantize(256).save(target, optimize=True)
                print(f"{target.relative_to(ROOT)}: {len(cards)} cards")
    return 0


if __name__ == "__main__":
    sys.exit(main())
