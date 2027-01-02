#!/usr/bin/env python3
# implements: card-reading
# implements: spec-summaries/captures
# implements: design-choices/a-question-with-several-designs-reads-well-in-every-app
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
docs/captures/<gallery>/<client>-<appearance>-<language>.png.

The screens of a task's specs are the gallery `spec-map-apps`, from two tests run the same way:
`--test_filter=SpecMapSnapshotTests/test_gallery` on the same iPhone target, and
`--test_filter=MacSpecMapScreenTests/test_gallery` on `//apple/Testing/MacSnapshots:AlondraMacSpecMapTests`.

    python3 tools/card_gallery.py --gallery spec-map-apps ios mac

A plan, its specs and a result that open with a summary are the gallery `visual-summaries`, in
Spanish only: `--test_arg=summaries_gallery` in place of `--test_arg=card_gallery` on the TUI target,
`--test_filter=CardGalleryTests/test_summariesGallery` on the iPhone one and
`--test_filter=MacCardGalleryTests/test_summariesGallery` on the Mac one.

    python3 tools/card_gallery.py --gallery visual-summaries tui ios mac

A question with three designs of a screen is the gallery `design-choices`, in Spanish only:
`--test_arg=designs_gallery` on the TUI target, `--test_filter=SpecSheetSnapshotTests/test_designsGallery`
on the iPhone one and `--test_filter=MacSpecSheetSnapshotTests/test_designsGallery` on
`//apple/Testing/MacSnapshots:AlondraMacSpecSheetSnapshotTests`.

    python3 tools/card_gallery.py --gallery design-choices tui ios mac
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
CAPTURES = ROOT / "docs" / "captures"
TESTLOGS = ROOT / ".bazel-links" / "bazel-testlogs"
IOS = TESTLOGS / "apple/Testing/Snapshots/AlondraScreenSnapshotTests/test.outputs"
MAC = TESTLOGS / "apple/Testing/MacSnapshots"
PICTURES = {
    "card-gallery": {"tui": TESTLOGS / "crates/cli-tui/cli_tui_test/test.outputs", "ios": IOS / "card-gallery/ios", "mac": MAC / "AlondraMacSnapshotTests/test.outputs/card-gallery/mac"},
    "spec-map-apps": {"ios": IOS / "spec-map-apps/ios", "mac": MAC / "AlondraMacSpecMapTests/test.outputs/spec-map-apps/mac"},
    "visual-summaries": {"tui": TESTLOGS / "crates/cli-tui/cli_tui_test/test.outputs/visual-summaries", "ios": IOS / "visual-summaries/ios", "mac": MAC / "AlondraMacSnapshotTests/test.outputs/visual-summaries/mac"},
    "design-choices": {"tui": TESTLOGS / "crates/cli-tui/cli_tui_test/test.outputs/design-choices", "ios": IOS / "design-choices/ios", "mac": MAC / "AlondraMacSpecSheetSnapshotTests/test.outputs/design-choices/mac"},
}
LANGUAGES = {"card-gallery": ("en", "es"), "spec-map-apps": ("en", "es"), "visual-summaries": ("es",), "design-choices": ("es",)}
WIDTH = {"card-gallery": {"tui": 830, "ios": 393, "mac": 900}, "spec-map-apps": {"ios": 590, "mac": 1100},
         "visual-summaries": {"tui": 1110, "ios": 590, "mac": 1100}, "design-choices": {"tui": 1110, "ios": 590, "mac": 1100}}
COLUMNS = {"card-gallery": {"tui": 4, "ios": 7, "mac": 4}, "spec-map-apps": {"ios": 6, "mac": 3},
           "visual-summaries": {"tui": 2, "ios": 4, "mac": 2}, "design-choices": {"tui": 1, "ios": 2, "mac": 1}}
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


def sheet(gallery: str, client: str, theme: str, lang: str, cards: list) -> Image.Image:
    font = ImageFont.load_default(size=15)
    columns = COLUMNS[gallery][client]
    width = WIDTH[gallery][client]
    thumbs = []
    for index, card, path in sorted(cards):
        image = Image.open(path).convert("RGB")
        shown = min(width, image.width)
        image = image.resize((shown, round(image.height * shown / image.width)), Image.LANCZOS)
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
    parser.add_argument("--gallery", choices=sorted(PICTURES), default="card-gallery")
    parser.add_argument("clients", nargs="+", choices=("tui", "ios", "mac"))
    arguments = parser.parse_args()
    folders = PICTURES[arguments.gallery]
    if missing := [client for client in arguments.clients if client not in folders]:
        parser.error(f"{arguments.gallery} has no pictures of {', '.join(missing)}")
    out = CAPTURES / arguments.gallery
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as scratch:
        for client in arguments.clients:
            found = pictures(client, folders[client], pathlib.Path(scratch))
            wanted = {(theme, lang) for theme in BACKGROUND for lang in LANGUAGES[arguments.gallery]}
            if set(found) != wanted or len({len(cards) for cards in found.values()}) != 1:
                print(f"{client}: expected the same cards in light and dark in {' and '.join(LANGUAGES[arguments.gallery])}, found "
                      f"{ {key: len(cards) for key, cards in found.items()} }", file=sys.stderr)
                return 1
            for (theme, lang), cards in sorted(found.items()):
                target = out / f"{client}-{theme}-{lang}.png"
                sheet(arguments.gallery, client, theme, lang, cards).quantize(256).save(target, optimize=True)
                print(f"{target.relative_to(ROOT)}: {len(cards)} cards")
    return 0


if __name__ == "__main__":
    sys.exit(main())
