"""Bakes the few letter sizes the app needs into assets/font.bin.
Only needed to change the font: python tools/make_font.py <folder with Inter .otf files>"""
import struct, sys
from PIL import Image, ImageDraw, ImageFont
ALL = "".join(map(chr, range(32, 127))) + "\u00b0"
BIG = " 0123456789:.-WGB%\u00b0"
FACES = [("Inter-SemiBold", 13, ALL), ("Inter-SemiBold", 14, ALL), ("Inter-SemiBold", 24, BIG),
         ("Inter-SemiBold", 28, BIG), ("Inter-Medium", 33, BIG),
         ("Inter-SemiBold", 17, ALL), ("Inter-SemiBold", 20, ALL)]
out, pixels = bytearray([len(FACES)]), bytearray()
for name, size, chars in FACES:
    font = ImageFont.truetype(f"{sys.argv[1]}/{name}.otf", size)
    digit = max(font.getlength(d) for d in "0123456789")
    out += struct.pack("<BB", size, len(chars))
    for c in chars:
        adv, dx = font.getlength(c), 0
        if c.isdigit():  # equal-width digits, so numbers don't jiggle
            dx, adv = round((digit - adv) / 2), digit
        l, t, r, b = font.getbbox(c, anchor="ls")
        w, h = max(0, r - l), max(0, b - t)
        out += struct.pack("<BHbbBBI", ord(c), round(adv * 64), l + dx, t, w, h, len(pixels))
        if w and h:
            im = Image.new("L", (w, h))
            ImageDraw.Draw(im).text((-l, -t), c, font=font, fill=255, anchor="ls")
            pixels += im.tobytes()
open("assets/font.bin", "wb").write(out + pixels)
print(len(out) + len(pixels), "bytes")
