#!/usr/bin/env python3
"""Generate the original TikTok Rust Lite icon/logo artwork.

Design (original, not the TikTok logo): a dark rounded-square "studio"
tile with a cyan->magenta gradient rim, a white play triangle with
cyan/magenta chromatic offsets, broadcast arcs, a rust-orange live dot,
and a "LITE" pill badge. Small icon sizes use a simplified variant
(no text, bolder mark) so the icon stays legible at 16-32 px.

Outputs (relative to the project root):
  assets/tiktok-rust-lite-logo.png  (512x512)
  assets/tiktok-rust-lite.ico       (16/24/32/48/64/128/256, PNG entries)

Requires Pillow. Run from anywhere:  python scripts/generate_icon.py
"""

import io
import struct
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
SS = 4  # supersampling factor; artwork is drawn at 1024*SS then downscaled
S = 1024 * SS

CYAN = (37, 224, 238)
MAGENTA = (244, 44, 122)
RUST = (247, 108, 38)
WHITE = (255, 255, 255)


def lerp(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def diagonal_gradient(size, stops):
    """stops: list of (pos 0..1, rgb). Returns RGB image, top-left -> bottom-right."""
    small = 256
    grad = Image.new("RGB", (small, small))
    px = grad.load()
    for y in range(small):
        for x in range(small):
            t = (x + y) / (2 * (small - 1))
            for (p0, c0), (p1, c1) in zip(stops, stops[1:]):
                if p0 <= t <= p1:
                    px[x, y] = lerp(c0, c1, (t - p0) / max(p1 - p0, 1e-9))
                    break
            else:
                px[x, y] = stops[-1][1]
    return grad.resize((size, size), Image.BILINEAR)


def rounded_mask(size, inset, radius):
    mask = Image.new("L", (size, size), 0)
    d = ImageDraw.Draw(mask)
    d.rounded_rectangle([inset, inset, size - inset, size - inset], radius, fill=255)
    return mask


def draw_play(draw, cx, cy, w, h, fill):
    """Play triangle with rounded corners (polygon + thick jointed outline)."""
    pts = [(cx - w * 0.38, cy - h / 2), (cx - w * 0.38, cy + h / 2), (cx + w * 0.62, cy)]
    r = int(h * 0.085)
    draw.polygon(pts, fill=fill)
    draw.line(pts + [pts[0]], fill=fill, width=r * 2, joint="curve")
    for x, y in pts:
        draw.ellipse([x - r, y - r, x + r, y + r], fill=fill)


def render(simplified=False):
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    inset = int(S * 0.045)
    radius = int(S * 0.215)
    tile_mask = rounded_mask(S, inset, radius)

    # Dark studio-tile background with a subtle diagonal falloff.
    bg = diagonal_gradient(S, [(0.0, (17, 24, 54)), (0.55, (13, 13, 30)), (1.0, (8, 8, 16))])
    img.paste(bg, (0, 0), tile_mask)

    # Soft cyan / magenta glows, clipped to the tile.
    glow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    gd = ImageDraw.Draw(glow)
    gd.ellipse([-S * 0.25, -S * 0.35, S * 0.55, S * 0.45], fill=CYAN + (90,))
    gd.ellipse([S * 0.45, S * 0.55, S * 1.25, S * 1.35], fill=MAGENTA + (85,))
    glow = glow.filter(ImageFilter.GaussianBlur(S * 0.09))
    glow.putalpha(Image.composite(glow.getchannel("A"), Image.new("L", (S, S), 0), tile_mask))
    img.alpha_composite(glow)

    # Gradient rim: outer tile shape minus a slightly smaller tile.
    rim_w = int(S * (0.030 if simplified else 0.024))
    inner_mask = rounded_mask(S, inset + rim_w, max(radius - rim_w, 1))
    rim_mask = Image.new("L", (S, S), 0)
    rim_mask.paste(tile_mask, (0, 0))
    rim_mask.paste(0, (0, 0), inner_mask)
    rim = diagonal_gradient(S, [(0.0, CYAN), (0.55, (124, 92, 246)), (1.0, MAGENTA)])
    img.paste(rim, (0, 0), rim_mask)

    d = ImageDraw.Draw(img)
    cx = S * 0.425
    cy = S * (0.50 if simplified else 0.455)
    pw = S * (0.42 if simplified else 0.345)
    ph = S * (0.50 if simplified else 0.42)
    off = S * 0.022

    # Broadcast arcs to the right of the play mark.
    arc_w = int(S * (0.045 if simplified else 0.036))
    for i, (scale, color) in enumerate([(0.58, CYAN), (0.86, MAGENTA)]):
        r = ph * scale
        box = [cx + pw * 0.28 - r, cy - r, cx + pw * 0.28 + r, cy + r]
        d.arc(box, start=-52, end=52, fill=color + (255,), width=arc_w)
        # Round the arc caps.
        import math

        for ang in (-52, 52):
            ex = cx + pw * 0.28 + r * math.cos(math.radians(ang))
            ey = cy + r * math.sin(math.radians(ang))
            d.ellipse([ex - arc_w / 2, ey - arc_w / 2, ex + arc_w / 2, ey + arc_w / 2],
                      fill=color + (255,))

    # Play triangle: chromatic offsets under a white core.
    draw_play(d, cx - off, cy - off * 0.7, pw, ph, CYAN + (255,))
    draw_play(d, cx + off, cy + off * 0.7, pw, ph, MAGENTA + (255,))
    play_mask = Image.new("L", (S, S), 0)
    draw_play(ImageDraw.Draw(play_mask), cx, cy, pw, ph, 255)
    core = diagonal_gradient(S, [(0.0, (255, 255, 255)), (1.0, (214, 222, 255))])
    img.paste(core, (0, 0), play_mask)
    d = ImageDraw.Draw(img)

    # Rust-orange "live" dot, top-right.
    dr = S * (0.052 if simplified else 0.046)
    dx, dy = S * 0.805, S * 0.195
    halo = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(halo).ellipse(
        [dx - dr * 1.7, dy - dr * 1.7, dx + dr * 1.7, dy + dr * 1.7], fill=RUST + (80,))
    img.alpha_composite(halo.filter(ImageFilter.GaussianBlur(S * 0.012)))
    d = ImageDraw.Draw(img)
    d.ellipse([dx - dr, dy - dr, dx + dr, dy + dr], fill=RUST + (255,))
    d.ellipse([dx - dr * 0.38, dy - dr * 0.38, dx + dr * 0.38, dy + dr * 0.38],
              fill=WHITE + (255,))

    if not simplified:
        # "LITE" pill badge along the bottom.
        pill_w, pill_h = S * 0.46, S * 0.135
        px0, py0 = (S - pill_w) / 2, S * 0.765
        pill_mask = Image.new("L", (S, S), 0)
        ImageDraw.Draw(pill_mask).rounded_rectangle(
            [px0, py0, px0 + pill_w, py0 + pill_h], pill_h / 2, fill=255)
        strip = Image.new("RGB", (256, 1))
        for x in range(256):
            strip.putpixel((x, 0), lerp(CYAN, MAGENTA, x / 255))
        pill = strip.resize((S, S), Image.BILINEAR)
        img.paste(pill, (0, 0), pill_mask)
        d = ImageDraw.Draw(img)
        font = load_font(int(pill_h * 0.62))
        text = "L I T E"
        bbox = d.textbbox((0, 0), text, font=font)
        tx = (S - (bbox[2] - bbox[0])) / 2 - bbox[0]
        ty = py0 + (pill_h - (bbox[3] - bbox[1])) / 2 - bbox[1]
        d.text((tx, ty), text, font=font, fill=(10, 10, 22, 255))

    return img


def load_font(size):
    for candidate in (
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "C:/Windows/Fonts/arialbd.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
    ):
        if Path(candidate).is_file():
            return ImageFont.truetype(candidate, size)
    return ImageFont.load_default(size)


def png_bytes(img, size):
    buf = io.BytesIO()
    img.resize((size, size), Image.LANCZOS).save(buf, "PNG", optimize=True)
    return buf.getvalue()


def write_ico(path, entries):
    """entries: list of (size, png_bytes). PNG-compressed ICO (Vista+)."""
    header = struct.pack("<HHH", 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    directory = b""
    payload = b""
    for size, data in entries:
        directory += struct.pack(
            "<BBBBHHII",
            0 if size >= 256 else size,
            0 if size >= 256 else size,
            0, 0, 1, 32, len(data), offset,
        )
        payload += data
        offset += len(data)
    path.write_bytes(header + directory + payload)


def main():
    ASSETS.mkdir(parents=True, exist_ok=True)
    full = render(simplified=False)
    simple = render(simplified=True)

    logo_path = ASSETS / "tiktok-rust-lite-logo.png"
    full.resize((512, 512), Image.LANCZOS).save(logo_path, "PNG", optimize=True)

    entries = []
    for size in (16, 24, 32, 48, 64, 128, 256):
        src = simple if size <= 32 else full
        entries.append((size, png_bytes(src, size)))
    ico_path = ASSETS / "tiktok-rust-lite.ico"
    write_ico(ico_path, entries)

    for p in (logo_path, ico_path):
        print(f"{p.relative_to(ROOT)}: {p.stat().st_size} bytes")


if __name__ == "__main__":
    main()
