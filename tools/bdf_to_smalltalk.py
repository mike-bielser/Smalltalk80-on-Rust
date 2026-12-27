#!/usr/bin/env python3
"""Converts BDF bitmap fonts into a Smalltalk file-in of strikes for
HostFonts (smalltalk/HostFonts.st): codes 0 to 127 and a box for the others, 94
and 95 as the up and left arrows of Smalltalk-80, drawn here for a font
that has none.

    tools/bdf_to_smalltalk.py [--use=POINTS] FAMILY OUT.st NOTE.txt FONT.bdf...

FAMILY is the name the image knows the fonts by; NOTE.txt is put at the
top of OUT.st as its comment (the licence notice). Each FONT.bdf becomes
one strike; a font is bold if its WEIGHT_NAME is Bold. With --use, filing
OUT.st in also sets the text in FAMILY at POINTS points.
"""
import sys

MAX_ASCII = 127


def parse(path):
    font = {"glyphs": {}}
    with open(path, encoding="latin-1") as f:
        lines = iter(f.read().splitlines())
    for line in lines:
        key, _, rest = line.partition(" ")
        if key == "FONT_ASCENT":
            font["ascent"] = int(rest)
        elif key == "FONT_DESCENT":
            font["descent"] = int(rest)
        elif key == "WEIGHT_NAME":
            font["bold"] = rest.strip('"').lower() == "bold"
        elif key == "STARTCHAR":
            g = {}
            for line in lines:
                k, _, r = line.partition(" ")
                if k == "ENCODING":
                    g["code"] = int(r.split()[0])
                elif k == "DWIDTH":
                    g["advance"] = int(r.split()[0])
                elif k == "BBX":
                    g["bbx"] = [int(v) for v in r.split()]
                elif k == "BITMAP":
                    rows = []
                    for line in lines:
                        if line == "ENDCHAR":
                            break
                        rows.append(int(line, 16) if line else 0)
                    g["rows"] = rows
                    break
            # Row width in bits: rows are padded to whole bytes.
            w = g["bbx"][0]
            g["rowbits"] = (w + 7) // 8 * 8
            font["glyphs"][g["code"]] = g
    return font


def wanted(code):
    if code == 94:
        return [0x2191, ord("^")]
    if code == 95:
        return [0x2190, ord("_")]
    if 32 <= code <= 126:
        return [code]
    return []


def drawn_arrow(font, up):
    """An up or left arrow for a font that lacks it (Tamsyn, some sizes of
    Spleen): strokes as thick as the font's |, as wide as the space, the up arrow as tall
    as a capital H, the left arrow at half the height of a small x, both
    with a head of two diagonals."""
    ascent, descent = font["ascent"], font["descent"]
    glyphs = font["glyphs"]
    advance = glyphs[32]["advance"]
    height = ascent + descent

    def top_of(code, default):
        # How many pixels above the baseline the glyph's ink reaches: its
        # box may be taller than the ink.
        g = glyphs.get(code)
        if g is None or not any(g["rows"]):
            return default
        w, h, xoff, yoff = g["bbx"]
        blank = next(i for i, row in enumerate(g["rows"]) if row)
        return yoff + h - blank

    cap = top_of(ord("H"), ascent * 3 // 4)
    xh = top_of(ord("x"), ascent // 2)
    thick = stroke(glyphs.get(ord("|")), 2 if font.get("bold") else 1)
    ink = set()

    def put(x, y_up):
        # x from the left, y_up pixels above the baseline (0 is the row
        # just above it).
        for t in range(thick):
            if 0 <= x + t < advance:
                ink.add((x + t, y_up))

    if up:
        centre = (advance - thick) // 2
        for y in range(cap):
            put(centre, y)
        head = max(1, min(centre, advance - thick - centre, cap // 3))
        for i in range(1, head + 1):
            put(centre - i, cap - 1 - i)
            put(centre + i, cap - 1 - i)
    else:
        mid = max(xh // 2, 1)
        left, right = (1 if advance > 5 else 0), advance - (2 if advance > 5 else 1)
        for x in range(left, right + 1):
            for t in range(thick):
                ink.add((x, mid - t))
        head = max(1, min(xh // 2, (right - left) // 2))
        for i in range(1, head + 1):
            put(left + i, mid + i)
            put(left + i, mid - i - (thick - 1))
    rowbits = (advance + 7) // 8 * 8
    rows = []
    for r in range(height):
        y_up = ascent - 1 - r
        row = 0
        for x in range(advance):
            if (x, y_up) in ink:
                row |= 1 << (rowbits - 1 - x)
        rows.append(row)
    return {
        "advance": advance,
        "bbx": [advance, height, 0, -descent],
        "rows": rows,
        "rowbits": rowbits,
    }


def stroke(g, default):
    """The width of the vertical stroke in the middle row of glyph g."""
    if g is None or not any(g["rows"]):
        return default
    rows = [r for r in g["rows"] if r]
    row = rows[len(rows) // 2]
    bits = [row >> (g["rowbits"] - 1 - c) & 1 for c in range(g["rowbits"])]
    runs, run = [], 0
    for b in bits + [0]:
        if b:
            run += 1
        elif run:
            runs.append(run)
            run = 0
    return max(runs) if runs else default


def with_arrows(font):
    """The font's glyphs, with drawn arrows where it has none."""
    glyphs = dict(font["glyphs"])
    if 0x2191 not in glyphs:
        glyphs[0x2191] = drawn_arrow(font, up=True)
    if 0x2190 not in glyphs:
        glyphs[0x2190] = drawn_arrow(font, up=False)
    return glyphs


def strike(font):
    ascent, descent = font["ascent"], font["descent"]
    height = ascent + descent
    glyphs = with_arrows(font)
    space = glyphs[32]["advance"]
    pictures = []
    for code in range(MAX_ASCII + 1):
        g = next((glyphs[c] for c in wanted(code) if c in glyphs), None)
        pictures.append(g)
    missing = max(space, 3)
    width = sum(g["advance"] for g in pictures if g) + missing
    raster = (width + 15) // 16
    words = [0] * (raster * height)

    def put(x, y):
        words[y * raster + x // 16] |= 0x8000 >> (x % 16)

    x_table = []
    left = 0
    for g in pictures:
        x_table.append(left)
        if g is None:
            continue
        w, h, xoff, yoff = g["bbx"]
        top = ascent - (yoff + h)  # first row of the glyph's box, from the top
        for r, row in enumerate(g["rows"]):
            y = top + r
            if not 0 <= y < height:
                continue
            for c in range(w):
                if row & (1 << (g["rowbits"] - 1 - c)):
                    x = xoff + c
                    if 0 <= x < g["advance"]:
                        put(left + x, y)
        left += g["advance"]
    # The box for characters not in the font, as the VM draws it.
    x_table.append(left)
    top = max(height - descent - max(ascent * 3 // 4, 2), 0)
    bottom = max(ascent - 1, top)
    for y in range(top, bottom + 1):
        for x in range(left + 1, left + missing - 1):
            if y in (top, bottom) or x in (left + 1, left + missing - 2):
                put(x, y)
    left += missing
    x_table.append(left)
    assert len(x_table) == MAX_ASCII + 3
    return width, height, ascent, x_table, words


def encode(words):
    """Four hexadecimal digits a word, except that a run of 1 to 20 zero
    words is one letter from G (1) to Z (20)."""
    out, zeros = [], 0
    for w in words + [None]:
        if w == 0:
            zeros += 1
            if zeros == 20:
                out.append("Z")
                zeros = 0
            continue
        if zeros:
            out.append(chr(ord("F") + zeros))
            zeros = 0
        if w is not None:
            out.append(f"{w:04X}")
    return "".join(out)


def main():
    args = sys.argv[1:]
    use = None
    if args[0].startswith("--use="):
        use = int(args.pop(0)[len("--use="):])
    family, out, note = args[0], args[1], args[2]
    with open(note) as f:
        comment = f.read().replace('"', "''")
    chunks = [f'"{comment}"!\n']
    for path in args[3:]:
        font = parse(path)
        width, height, ascent, x_table, words = strike(font)
        hexed = encode(words)
        chunks.append(
            f"HostFonts bitmapFamily: '{family}' bold: {'true' if font.get('bold') else 'false'}\n"
            f"\twidth: {width} height: {height} ascent: {ascent}\n"
            f"\txTable: #({' '.join(map(str, x_table))})\n"
            f"\tbits: '{hexed}'!\n"
        )
    chunks.append(
        f"Transcript show: 'Bitmap font {family}: ', (HostFonts bitmapSizes: '{family}') printString; cr!\n"
    )
    if use is not None:
        chunks.append(f"HostFonts family: '{family}' points: {use}!\n")
    with open(out, "w") as f:
        f.write("\n".join(chunks))


if __name__ == "__main__":
    main()
