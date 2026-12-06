#!/usr/bin/env python3
"""Refresh bundled item icons from item-icon-sources.json. Requires Pillow.

Run without arguments to refresh all icons, or pass one or more catalog keys.
An unsuccessful download leaves the bundled icon in place.

A catalog source is a URL, or {"url": ..., "crop": [left, top, right, bottom]}
with fractions of the source image, for logos whose mark sits beside a wordmark.

Every icon is normalized to a 96x96 RGBA PNG whose corners are transparent, so
it reads on both the light and the dark theme:

- a white background is removed;
- a logo on a solid colored tile becomes a disc of that color;
- a logo too dark to read on the dark theme sits on a white disc;
- currency flags and other images that fill their square are cut to a disc.
"""

import argparse
from collections import deque
from concurrent.futures import ThreadPoolExecutor
from io import BytesIO
import json
from pathlib import Path
import re
from urllib.request import Request, urlopen

from PIL import Image, ImageDraw, ImageOps

ASSETS = Path(__file__).resolve().parents[1] / "crates/workbench/assets"
SIZE = 96
# Radius the mark may take inside a disc, leaving a little of the plate around it.
MARK_RADIUS = 40
WHITE = (255, 255, 255)
# The darkest surface an icon is drawn on: the dark theme's card.
DARK_SURFACE = (28, 30, 38)


def download(url):
    request = Request(url, headers={"User-Agent": "Yian Assets (item icon catalog)"})
    with urlopen(request, timeout=12) as response:
        data = response.read(2_000_001)
    if len(data) > 2_000_000:
        raise ValueError("image exceeds 2 MB")
    return data


def distance(a, b):
    return max(abs(x - y) for x, y in zip(a[:3], b[:3]))


def luminance(color):
    def channel(value):
        value /= 255
        return value / 12.92 if value <= 0.03928 else ((value + 0.055) / 1.055) ** 2.4

    r, g, b = (channel(value) for value in color[:3])
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def contrast(a, b):
    high, low = sorted((luminance(a), luminance(b)), reverse=True)
    return (high + 0.05) / (low + 0.05)


def white_background(image):
    """Whether the opaque pixels along the edges are white, as around a logo on white."""
    pixels = image.load()
    width, height = image.size
    opaque = [
        pixels[x, y]
        for x in range(width)
        for y in range(height)
        if min(x, y, width - 1 - x, height - 1 - y) < 2 and pixels[x, y][3] > 200
    ]
    return bool(opaque) and sum(min(pixel[:3]) > 214 for pixel in opaque) >= 0.85 * len(opaque)


def edges_opaque(image):
    """Whether the image fills its whole square, like an app icon or a photo."""
    alpha = image.getchannel("A").load()
    width, height = image.size
    edge = [
        alpha[x, y]
        for x in range(width)
        for y in range(height)
        if min(x, y, width - 1 - x, height - 1 - y) < 2
    ]
    return sum(value > 200 for value in edge) >= 0.97 * len(edge)


def fit_disc(image):
    image = ImageOps.fit(image, (SIZE, SIZE), Image.Resampling.LANCZOS)
    image.putalpha(disc_mask())
    return image


def border_color(image):
    """The color of a solid background touching the edges, if there is one."""
    pixels = image.load()
    width, height = image.size
    ring = [
        pixels[x, y]
        for x in range(width)
        for y in range(height)
        if min(x, y, width - 1 - x, height - 1 - y) < 2
    ]
    opaque = [pixel for pixel in ring if pixel[3] > 200]
    if len(opaque) < 0.6 * len(ring):
        return None
    median = tuple(sorted(pixel[channel] for pixel in opaque)[len(opaque) // 2] for channel in range(3))
    if sum(distance(pixel, median) < 40 for pixel in opaque) < 0.85 * len(opaque):
        return None
    return median


def clear_white(image):
    """Make the white connected to the edges transparent, unblending antialiased edges."""
    pixels = image.load()
    width, height = image.size

    def background(x, y):
        r, g, b, a = pixels[x, y]
        return a < 24 or min(r, g, b) > 214

    seen = bytearray(width * height)
    queue = deque()
    for x in range(width):
        for y in range(height):
            if min(x, y, width - 1 - x, height - 1 - y) == 0 and background(x, y):
                seen[y * width + x] = 1
                queue.append((x, y))
    while queue:
        x, y = queue.popleft()
        for nx, ny in ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)):
            if 0 <= nx < width and 0 <= ny < height and not seen[ny * width + nx] and background(nx, ny):
                seen[ny * width + nx] = 1
                queue.append((nx, ny))

    # The region and a two-pixel fringe around it lose their white.
    region = {(index % width, index // width) for index, flag in enumerate(seen) if flag}
    fringe = {
        (x + dx, y + dy)
        for x, y in region
        for dx in range(-2, 3)
        for dy in range(-2, 3)
        if 0 <= x + dx < width and 0 <= y + dy < height
    }
    for x, y in region:
        pixels[x, y] = (0, 0, 0, 0)
    for x, y in fringe - region:
        r, g, b, a = pixels[x, y]
        alpha = max(255 - r, 255 - g, 255 - b) / 255
        if alpha <= 0.02:
            pixels[x, y] = (0, 0, 0, 0)
            continue
        unblend = lambda value: round(min(255, max(0, (value - 255 * (1 - alpha)) / alpha)))
        pixels[x, y] = (unblend(r), unblend(g), unblend(b), round(a * alpha))
    return image


def readable_on_dark(image):
    marks = [pixel for pixel in image.getdata() if pixel[3] > 128]
    if not marks:
        return False
    return sum(contrast(pixel, DARK_SURFACE) >= 2.2 for pixel in marks) >= 0.75 * len(marks)


def disc_mask():
    scale = 4
    mask = Image.new("L", (SIZE * scale, SIZE * scale))
    ImageDraw.Draw(mask).ellipse((scale, scale, (SIZE - 1) * scale, (SIZE - 1) * scale), fill=255)
    return mask.resize((SIZE, SIZE), Image.Resampling.LANCZOS)


def marks_on(image, plate):
    """Pixels of the logo that stand out from the plate."""
    pixels = image.load()
    width, height = image.size
    return [
        (x, y)
        for x in range(width)
        for y in range(height)
        if pixels[x, y][3] > 40 and distance(pixels[x, y], plate) > 48
    ]


def on_disc(image, plate):
    """Center the mark on a disc of the plate color, small enough to stay inside it."""
    width, height = image.size
    marks = marks_on(image, plate)
    if not marks:
        raise ValueError("logo has no mark")
    left = min(x for x, _ in marks)
    right = max(x for x, _ in marks) + 1
    top = min(y for _, y in marks)
    bottom = max(y for _, y in marks) + 1
    center_x, center_y = (left + right) / 2, (top + bottom) / 2
    radius = max(((x + 0.5 - center_x) ** 2 + (y + 0.5 - center_y) ** 2) ** 0.5 for x, y in marks) + 0.7
    scale = min(MARK_RADIUS / radius, 3.0)
    scaled = image.resize(
        (max(1, round(width * scale)), max(1, round(height * scale))), Image.Resampling.LANCZOS
    )
    canvas = Image.new("RGBA", (SIZE, SIZE), (*plate, 255))
    offset = (round(SIZE / 2 - center_x * scale), round(SIZE / 2 - center_y * scale))
    layer = Image.new("RGBA", (SIZE, SIZE))
    layer.paste(scaled, offset)
    canvas = Image.alpha_composite(canvas, layer)
    canvas.putalpha(disc_mask())
    return canvas


def contain(image):
    image = ImageOps.contain(image, (SIZE - 4, SIZE - 4), Image.Resampling.LANCZOS)
    canvas = Image.new("RGBA", (SIZE, SIZE))
    canvas.paste(image, ((SIZE - image.width) // 2, (SIZE - image.height) // 2))
    return canvas


def normalize(data, key, crop=None):
    with Image.open(BytesIO(data)) as source:
        image = ImageOps.exif_transpose(source).convert("RGBA")
    if crop:
        left, top, right, bottom = crop
        image = image.crop(
            (round(left * image.width), round(top * image.height), round(right * image.width), round(bottom * image.height))
        )
    bounds = image.getbbox()
    if bounds is None or min(image.size) < 16:
        raise ValueError("image is empty or too small")
    if len(image.getcolors(1) or []) == 1:
        raise ValueError("image is a solid color")
    if key.startswith("fiat-"):
        return fit_disc(image)

    image = image.crop(bounds)
    if max(image.size) > 512:
        image.thumbnail((512, 512), Image.Resampling.LANCZOS)
    if white_background(image):
        image = clear_white(image)
        bounds = image.getbbox()
        if bounds is None:
            raise ValueError("logo is white on white")
        image = image.crop(bounds)
    # What is left may be an app tile: its color becomes the disc.
    plate = border_color(image)
    if plate is not None and not marks_on(image, plate):
        # A one-color logo that reaches the edges, not a tile.
        plate = None
    if plate is None and edges_opaque(image):
        return fit_disc(image)
    if plate is None and not readable_on_dark(image):
        plate = WHITE
    return on_disc(image, plate) if plate is not None else contain(image)


def sources(entries):
    for entry in entries:
        if isinstance(entry, str):
            yield entry, None
        else:
            yield entry["url"], entry.get("crop")


def refresh(item):
    key, entries = item
    failures = []
    for url, crop in sources(entries):
        try:
            image = normalize(download(url), key, crop)
            destination = ASSETS / "item-icons" / f"{key}.png"
            temporary = destination.with_suffix(".tmp")
            image.save(temporary, format="PNG", optimize=True)
            temporary.replace(destination)
            return f"{key}: {url}", True
        except (OSError, ValueError) as error:
            failures.append(str(error))
    return f"{key}: {'; '.join(failures)}", False


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("keys", nargs="*", help="refresh only these catalog keys")
    args = parser.parse_args()
    catalog = json.loads((ASSETS / "item-icon-sources.json").read_text())
    keys = dict.fromkeys(args.keys or catalog)
    for key in keys:
        if key not in catalog or not re.fullmatch(r"[a-z0-9][a-z0-9.-]*", key):
            parser.error(f"unknown icon: {key}")
    (ASSETS / "item-icons").mkdir(exist_ok=True)
    with ThreadPoolExecutor(max_workers=12) as executor:
        items = ((key, catalog[key]) for key in keys)
        results = list(executor.map(refresh, items))
    for message, success in results:
        print(message if success else f"FAILED {message}")
    return 0 if all(success for _, success in results) else 1


if __name__ == "__main__":
    raise SystemExit(main())
