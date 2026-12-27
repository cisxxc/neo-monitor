"""Draws the app icon: python tools/make_icon.py  (needs Pillow and rsvg-convert)

A dark key with a two-colour dial (CPU blue, GPU green) and the Neo's info bar in its opening.
Small sizes get thicker shapes so that they stay clear in the tray."""
import io, math, struct, subprocess, sys
from PIL import Image

def svg(size):
    small = size <= 24
    r, w = (72, 40) if small else (74, 29)
    cx, cy = 128, 126 if small else 122
    def arc(a, b, colour, cap="round"):
        p = lambda t: (cx + r * math.cos(math.radians(t)), cy + r * math.sin(math.radians(t)))
        (x0, y0), (x1, y1) = p(a), p(b)
        big = 1 if b - a > 180 else 0
        return f'<path d="M{x0:.2f} {y0:.2f}A{r} {r} 0 {big} 1 {x1:.2f} {y1:.2f}" stroke="{colour}" stroke-width="{w}" stroke-linecap="{cap}" fill="none"/>'
    edge = 4 if small else 12
    bar = '' if small else '<rect x="98" y="186" width="60" height="17" rx="8.5" fill="#fff"/>'
    hub = '' if small else f'<circle cx="{cx}" cy="{cy}" r="17" fill="#fff"/>'
    edge_line = '' if size < 48 else f'<rect x="{edge+2}" y="{edge+2}" width="{252-2*edge}" height="{252-2*edge}" rx="54" fill="none" stroke="#3A3E46" stroke-width="4"/>'
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="{size}" height="{size}">
<rect x="{edge}" y="{edge}" width="{256-2*edge}" height="{256-2*edge}" rx="56" fill="#15171B"/>{edge_line}
{arc(270, 405, "#4FD1A1")}{arc(135, 270, "#5AA9F5")}{arc(255, 270, "#5AA9F5", "butt")}
<path d="M{cx} {cy}L{cx + (36 if small else 40)} {cy - (36 if small else 40)}" stroke="#fff" stroke-width="{26 if small else 15}" stroke-linecap="round"/>{hub}{bar}
</svg>'''

def render(size):
    png = subprocess.run(["rsvg-convert", "-w", str(size), "-h", str(size)], input=svg(size).encode(), capture_output=True, check=True).stdout
    return Image.open(io.BytesIO(png)).convert("RGBA")

def bitmap(im):
    n = im.width
    rows = im.transpose(Image.FLIP_TOP_BOTTOM).tobytes("raw", "BGRA")
    mask = bytes(((n + 31) // 32) * 4 * n)  # unused: the picture has its own transparency
    return struct.pack("<IiiHHIIiiII", 40, n, n * 2, 1, 32, 0, len(rows), 0, 0, 0, 0) + rows + mask

def png(im):
    b = io.BytesIO(); im.save(b, "PNG"); return b.getvalue()

sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
images = [bitmap(render(s)) if s <= 48 else png(render(s)) for s in sizes]
at = 6 + 16 * len(sizes)
head = struct.pack("<HHH", 0, 1, len(sizes))
for s, d in zip(sizes, images):
    head += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(d), at); at += len(d)
open("assets/icon.ico", "wb").write(head + b"".join(images))
open("assets/icon.svg", "w").write(svg(256))
side = Image.new("RGB", (164, 314), (21, 23, 27))  # picture beside the installer's first and last pages
big = render(256).resize((132, 132), Image.LANCZOS); side.paste(big, (16, 91), big)
side.save("installer/sidebar.bmp")
sheet = Image.new("RGB", (1000, 330), (243, 243, 243)); sheet.paste((32, 32, 32), (500, 0, 1000, 330))
for half in (0, 500):
    x = 15
    for s in (256, 48, 32, 24, 16):
        im = render(s); sheet.paste(im, (half + x, 30), im)
        x += s + 14
for i, z in enumerate((32, 24, 16)):
    im = render(z).resize((z * 4, z * 4), Image.NEAREST)
    for half in (0, 500):
        sheet.paste(im, (half + 285 + (0, 100, 0)[i], 100 + (0, 130, 135)[i]), im)
if len(sys.argv) > 1:
    sheet.save(sys.argv[1])
print(at, "bytes")
