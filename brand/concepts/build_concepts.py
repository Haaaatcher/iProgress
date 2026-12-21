"""Generate iProgress logo concept SVGs (exploration)."""
import math
import os
import re

HERE = os.path.dirname(os.path.abspath(__file__))
FONT = "'Segoe UI', 'Helvetica Neue', Arial, sans-serif"
DARK = "#12161F"
ACCENT = "#38BDF8"
TRACK = "#2B3444"
LIGHT = "#F1F5FA"
INK = "#111111"


def write(name, content):
    path = os.path.join(HERE, name)
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(content)
    print("wrote", name)


def svg_doc(title, body, width=256, height=256):
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" '
        f'width="{width}" height="{height}" role="img" aria-labelledby="title">\n'
        f'  <title id="title">{title}</title>\n{body}\n</svg>\n'
    )


# ---------------------------------------------------------------- Concept A
def concept_a(variant="liquid"):
    """Rising i: the dot is the progress thumb; the stem is a fill gauge."""
    dot_r = 23
    dot_cy = 70
    sx0, sx1 = 103, 153  # stem x
    sy0, sy1 = 106, 206  # stem y
    r = (sx1 - sx0) / 2  # 25
    if variant == "liquid":
        top = 146
        fill = (
            f'    <path fill="{LIGHT}" d="M {sx0} {top} H {sx1} V {sy1 - r} '
            f'A {r} {r} 0 0 1 {sx0} {sy1 - r} Z"/>\n'
        )
    else:
        top = 144
        fill = f'    <rect x="{sx0}" y="{top}" width="{sx1 - sx0}" height="{sy1 - top}" rx="{r}" fill="{LIGHT}"/>\n'
    body = (
        f'  <rect x="16" y="16" width="224" height="224" rx="52" fill="{DARK}"/>\n'
        f'  <circle cx="128" cy="{dot_cy}" r="{dot_r}" fill="{ACCENT}"/>\n'
        f'  <rect x="{sx0}" y="{sy0}" width="{sx1 - sx0}" height="{sy1 - sy0}" rx="{r}" fill="{TRACK}"/>\n'
        + fill
    )
    return svg_doc("iProgress concept A", body)


def concept_a_bare():
    """Bare letterform: outlined track, solid fill, dot on top, all one colour."""
    dot_r = 30
    dot_cy = 42
    sx0, sx1 = 96, 160
    sy0, sy1 = 88, 244
    r = (sx1 - sx0) / 2  # 32
    sw = 14
    # outline track: outer bounds sx0..sx1, sy0..sy1, stroke centred sw/2 inside
    rx0, ry0 = sx0 + sw / 2, sy0 + sw / 2
    rw, rh = (sx1 - sx0) - sw, (sy1 - sy0) - sw
    rr = r - sw / 2
    ix0, ix1 = sx0 + sw, sx1 - sw
    iy0, iy1 = sy0 + sw, sy1 - sw
    fill_top = 160
    body = (
        '  <g fill="#111111">\n'
        f'    <circle cx="128" cy="{dot_cy}" r="{dot_r}"/>\n'
        f'    <rect x="{rx0}" y="{ry0}" width="{rw}" height="{rh}" rx="{rr}" '
        f'fill="none" stroke="#111111" stroke-width="{sw}"/>\n'
        f'    <path d="M {ix0} {fill_top} H {ix1} V {iy1 - (ix1 - ix0) / 2} '
        f'A {(ix1 - ix0) / 2} {(ix1 - ix0) / 2} 0 0 1 {ix0} {iy1 - (ix1 - ix0) / 2} Z"/>\n'
        '  </g>\n'
    )
    return svg_doc("iProgress concept A bare", body)


# ---------------------------------------------------------------- Concept B
def polar(cx, cy, r, deg):
    a = math.radians(deg)
    return cx + r * math.cos(a), cy + r * math.sin(a)


def concept_b():
    """Lowercase ip ligature; the p bowl is a 270-degree progress ring with round caps."""
    dx, dy = 10, -1
    cx, cy = 128 + dx, 160 + dy
    r_out, r_in = 66, 24
    cap = (r_out - r_in) / 2
    a0, a1 = 45, 315  # gap opens east, the natural reading of a 'p' bowl
    sweep_deg = (a1 - a0) % 360
    large = 1 if sweep_deg > 180 else 0
    p1 = polar(cx, cy, r_out, a0)
    p2 = polar(cx, cy, r_out, a1)
    q1 = polar(cx, cy, r_in, a0)
    q2 = polar(cx, cy, r_in, a1)
    bowl = (
        f'M {p1[0]:.1f} {p1[1]:.1f} '
        f'A {r_out} {r_out} 0 {large} 1 {p2[0]:.1f} {p2[1]:.1f} '
        f'A {cap} {cap} 0 0 1 {q2[0]:.1f} {q2[1]:.1f} '
        f'A {r_in} {r_in} 0 {large} 0 {q1[0]:.1f} {q1[1]:.1f} '
        f'A {cap} {cap} 0 0 1 {p1[0]:.1f} {p1[1]:.1f} Z'
    )
    # stem: square top, rounded descender bottom
    x0, x1 = 62 + dx, 114 + dx
    y0, y1 = 96 + dy, 242 + dy
    xm = (x0 + x1) / 2
    r = (x1 - x0) / 2
    stem = f'M {x0} {y0} H {x1} V {y1 - r} A {r} {r} 0 0 1 {x0} {y1 - r} Z'
    body = (
        '  <g fill="#111111">\n'
        f'    <path d="{stem}"/>\n'
        f'    <circle cx="{xm:g}" cy="{46 + dy}" r="30"/>\n'
        f'    <path d="{bowl}"/>\n'
        '  </g>\n'
    )
    return svg_doc("iProgress concept B", body)


# ---------------------------------------------------------------- Concept C
def concept_c():
    """Three cascading rounded cards; the front card carries a progress bar."""
    # cards: 120x120 r=30 at (28,108) front, (68,68) middle, (108,28) back.
    # Each back card is the rounded square minus the expanded card in front of it (r 30+12=42).
    middle = (
        '    <path d="'
        'M 68 98 '
        'A 30 30 0 0 1 98 68 H 158 A 30 30 0 0 1 188 98 '
        'V 158 A 30 30 0 0 1 158 188 H 160 V 138 '
        'A 42 42 0 0 0 118 96 H 68 Z"/>'
    )
    back = (
        '    <path d="'
        'M 108 58 '
        'A 30 30 0 0 1 138 28 H 198 A 30 30 0 0 1 228 58 '
        'V 118 A 30 30 0 0 1 198 148 H 200 V 98 '
        'A 42 42 0 0 0 158 56 H 108 Z"/>'
    )
    # front card with a negative-space track: capsule hole x 48..128, y 154..182, r 14
    front_card = (
        '    <path fill-rule="evenodd" d="'
        'M 58 108 H 118 A 30 30 0 0 1 148 138 V 198 A 30 30 0 0 1 118 228 H 58 '
        'A 30 30 0 0 1 28 198 V 138 A 30 30 0 0 1 58 108 Z '
        'M 62 154 H 114 A 14 14 0 0 1 114 182 H 62 A 14 14 0 0 1 62 154 Z"/>'
    )
    # progress fill: starts left of the hole edge so no hairline seam shows (about 65%)
    fill_bar = '    <rect x="40" y="154" width="60" height="28" rx="14"/>'
    body = (
        '  <g fill="#111111">\n'
        + back + '\n' + middle + '\n' + front_card + '\n' + fill_bar + '\n'
        '  </g>\n'
    )
    return svg_doc("iProgress concept C", body)


def lockup(symbol_file, text="iprogress", tx=8, ty=28, scale=0.78, text_x=250, font_size=150, width=1080):
    raw = open(os.path.join(HERE, symbol_file), encoding="utf-8").read()
    inner = re.sub(r"^.*?<svg[^>]*>", "", raw, count=1, flags=re.S)
    inner = re.sub(r"<title[^>]*>.*?</title>", "", inner, flags=re.S)
    inner = re.sub(r"</svg>\s*$", "", inner, flags=re.S)
    inner = re.sub(r'id="title"', 'id="lock-title"', inner)
    body = (
        f'  <g id="symbol" transform="translate({tx} {ty}) scale({scale})">\n{inner}  </g>\n'
        f'  <text x="{text_x}" y="182" font-family="{FONT}" font-weight="700" font-size="{font_size}" '
        f'letter-spacing="-4" fill="{INK}">{text}</text>\n'
    )
    return svg_doc("iProgress lockup", body, width=width, height=256)


if __name__ == "__main__":
    write("concept-a-v3.svg", concept_a("liquid"))
    write("concept-a-v4.svg", concept_a("pill"))
    write("concept-a-v5.svg", concept_a_bare())
    write("concept-b-v3.svg", concept_b())
    write("concept-c-v2.svg", concept_c())
    write("concept-a.svg", concept_a("liquid"))
    write("concept-b.svg", concept_b())
    write("concept-c.svg", concept_c())
    write("concept-a-lockup.svg", lockup("concept-a.svg"))
    write("concept-b-lockup.svg", lockup("concept-b.svg"))
    write("concept-c-lockup.svg", lockup("concept-c.svg"))
