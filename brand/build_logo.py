"""Build the iProgress logo kit masters (custom lettering + symbol).

Usage: python brand/build_logo.py
Writes masters to brand/masters/ and working previews to brand/iterations/.
"""
import math
import os

HERE = os.path.dirname(os.path.abspath(__file__))
MASTERS = os.path.join(HERE, "masters")
ITERS = os.path.join(HERE, "iterations")

INK = "#12161F"
ACCENT = "#38BDF8"
SLATE = "#3B4A66"     # unfilled gauge track on Ink
SLATE_S = "#44546F"   # slightly lighter track for the small-size cut
MIST = "#F1F5FA"      # gauge fill
BLACK = "#111111"

# ------------------------------------------------------------------ helpers


def fmt(v):
    s = f"{v:.2f}".rstrip("0").rstrip(".")
    return "0" if s == "-0" else s


def polar(cx, cy, r, deg):
    a = math.radians(deg)
    return cx + r * math.cos(a), cy + r * math.sin(a)


def circle_sub(cx, cy, r, clockwise=True):
    sweep = 1 if clockwise else 0
    return (f"M {fmt(cx - r)} {fmt(cy)} "
            f"A {fmt(r)} {fmt(r)} 0 1 {sweep} {fmt(cx + r)} {fmt(cy)} "
            f"A {fmt(r)} {fmt(r)} 0 1 {sweep} {fmt(cx - r)} {fmt(cy)} Z")


def ring_path(cx, cy, r_out, r_in):
    return circle_sub(cx, cy, r_out, True) + " " + circle_sub(cx, cy, r_in, False)


def capsule_contour(x, y, w, h, ccw=False):
    """Rounded capsule outline (rx = half the short side); clockwise by default."""
    if h >= w:
        r = w / 2.0
        if not ccw:
            return (f"M {fmt(x)} {fmt(y + r)} A {fmt(r)} {fmt(r)} 0 0 1 {fmt(x + w)} {fmt(y + r)} "
                    f"V {fmt(y + h - r)} A {fmt(r)} {fmt(r)} 0 0 1 {fmt(x)} {fmt(y + h - r)} Z")
        return (f"M {fmt(x)} {fmt(y + r)} V {fmt(y + h - r)} "
                f"A {fmt(r)} {fmt(r)} 0 0 0 {fmt(x + w)} {fmt(y + h - r)} V {fmt(y + r)} "
                f"A {fmt(r)} {fmt(r)} 0 0 0 {fmt(x)} {fmt(y + r)} Z")
    r = h / 2.0
    if not ccw:
        return (f"M {fmt(x + r)} {fmt(y)} H {fmt(x + w - r)} "
                f"A {fmt(r)} {fmt(r)} 0 0 1 {fmt(x + w - r)} {fmt(y + h)} H {fmt(x + r)} "
                f"A {fmt(r)} {fmt(r)} 0 0 1 {fmt(x + r)} {fmt(y)} Z")
    return (f"M {fmt(x + w - r)} {fmt(y)} H {fmt(x + r)} "
            f"A {fmt(r)} {fmt(r)} 0 0 0 {fmt(x + r)} {fmt(y + h)} H {fmt(x + w - r)} "
            f"A {fmt(r)} {fmt(r)} 0 0 0 {fmt(x + w - r)} {fmt(y)} Z")


def arc_band(cx, cy, r_mid, w, a0, a1, d):
    """Filled annular arc with round caps; d=+1 clockwise, -1 counter-clockwise."""
    r_out = r_mid + w / 2.0
    r_in = r_mid - w / 2.0
    cap = w / 2.0
    sweep_deg = (d * (a1 - a0)) % 360
    if sweep_deg == 0:
        sweep_deg = 360
    large = 1 if sweep_deg > 180 else 0
    p0 = polar(cx, cy, r_out, a0)
    p1 = polar(cx, cy, r_out, a1)
    q0 = polar(cx, cy, r_in, a0)
    q1 = polar(cx, cy, r_in, a1)
    cap_sweep = 1 if d > 0 else 0
    inner_sweep = 0 if d > 0 else 1
    return (
        f"M {fmt(p0[0])} {fmt(p0[1])} "
        f"A {fmt(r_out)} {fmt(r_out)} 0 {large} {cap_sweep} {fmt(p1[0])} {fmt(p1[1])} "
        f"A {fmt(cap)} {fmt(cap)} 0 0 {cap_sweep} {fmt(q1[0])} {fmt(q1[1])} "
        f"A {fmt(r_in)} {fmt(r_in)} 0 {large} {inner_sweep} {fmt(q0[0])} {fmt(q0[1])} "
        f"A {fmt(cap)} {fmt(cap)} 0 0 {cap_sweep} {fmt(p0[0])} {fmt(p0[1])} Z"
    )


def capsule(x, y, w, h):
    r = min(w, h) / 2.0
    return f'<rect x="{fmt(x)}" y="{fmt(y)}" width="{fmt(w)}" height="{fmt(h)}" rx="{fmt(r)}"/>'


# ------------------------------------------------------------------ wordmark
W = 22.0            # stroke weight
BASE = 192.0        # baseline
XT = 88.0           # x-height top (round letters overshoot to 86)
RO = 54.0           # round outer radius
RI = RO - W         # 32
RM = (RO + RI) / 2  # 43 centreline radius
CY = 140.0          # vertical centre of bowls
DESC = 240.0        # descender bottom
DOT_R = 13.5
DOT_CY = 68.0
WM_TOP = DOT_CY - DOT_R      # 54.5
WM_BOTTOM = DESC             # 240
WM_WIDTH = 0.0


def letter_i(x):
    return [
        capsule(x, XT, W, BASE - XT),
        f'<circle cx="{fmt(x + W / 2)}" cy="{fmt(DOT_CY)}" r="{fmt(DOT_R)}" fill="{ACCENT}"/>',
    ], W


def letter_p(x):
    return [
        f'<path fill-rule="evenodd" d="{ring_path(x + RO, CY, RO, RI)}"/>',
        capsule(x, XT, W, DESC - XT),
    ], 2 * RO


def letter_r(x):
    return [
        capsule(x, XT, W, BASE - XT),
        f'<path d="{arc_band(x + RO, CY, RM, W, 180, 270, +1)}"/>',
    ], 65.0


def letter_o(x):
    return [f'<path fill-rule="evenodd" d="{ring_path(x + RO, CY, RO, RI)}"/>'], 2 * RO


def letter_g(x):
    stem_cx = x + RO + RM
    hook_r = 20.0
    hook_cy = DESC - hook_r - W / 2
    return [
        f'<path fill-rule="evenodd" d="{ring_path(x + RO, CY, RO, RI)}"/>',
        capsule(stem_cx - W / 2, CY, W, hook_cy - CY),
        f'<path d="{arc_band(stem_cx - hook_r, hook_cy, hook_r, W, 0, 150, +1)}"/>',
    ], 2 * RO


def letter_e(x):
    cx = x + RO
    return [
        f'<path d="{arc_band(cx, CY, RM, W, 0, 45, -1)}"/>',
        capsule(cx - RM, CY - W / 2, 2 * RM, W),
    ], 2 * RO


def letter_s(x):
    R = (108.0 - W) / 4.0
    cx = x + R + W / 2
    return [
        f'<path d="{arc_band(cx, CY - R, R, W, 315, 90, -1)}"/>',
        f'<path d="{arc_band(cx, CY + R, R, W, 270, 135, +1)}"/>',
    ], 2 * R + W


def wordmark_elements():
    seq = [
        ("i", 26), ("p", 18), ("r", 14), ("o", 20), ("g", 18),
        ("r", 14), ("e", 18), ("s", 18), ("s", 0),
    ]
    builders = {"i": letter_i, "p": letter_p, "r": letter_r, "o": letter_o,
                "g": letter_g, "e": letter_e, "s": letter_s}
    els = []
    x = 0.0
    for ch, gap in seq:
        letter_els, width = builders[ch](x)
        els.extend(letter_els)
        x += width + gap
    return els, x


def wordmark_group(ink=INK, accent=True, scale=1.0, tx=0.0, ty=0.0):
    els, width = wordmark_elements()
    out = []
    for e in els:
        if not accent and ACCENT in e:
            e = e.replace(ACCENT, ink)
        out.append("      " + e)
    transform = f' transform="translate({fmt(tx)} {fmt(ty)}) scale({fmt(scale)})"' if (tx or ty or scale != 1.0) else ""
    return (f'    <g id="wordmark" fill="{ink}"{transform}>\n' + "\n".join(out) + "\n    </g>", width)


def wordmark_svg(ink=INK, accent=True, title="iProgress wordmark", pad=10.0):
    els, width = wordmark_elements()
    left = W / 2 - DOT_R
    top = DOT_CY - DOT_R
    bbox_w = width - left
    bbox_h = DESC - top
    out = []
    for e in els:
        if not accent and ACCENT in e:
            e = e.replace(ACCENT, ink)
        out.append("      " + e)
    tx = pad - left
    ty = pad - top
    body = (f'    <g id="wordmark" fill="{ink}" transform="translate({fmt(tx)} {fmt(ty)})">\n'
            + "\n".join(out) + "\n    </g>")
    vw = math.ceil(bbox_w + 2 * pad)
    vh = math.ceil(bbox_h + 2 * pad)
    return svg_doc(title, body, vw, vh)


# ------------------------------------------------------------------ symbol
def symbol_primary_svg(title="iProgress symbol"):
    body = (
        f'  <rect x="16" y="16" width="224" height="224" rx="52" fill="{INK}"/>\n'
        f'  <circle cx="128" cy="70" r="23" fill="{ACCENT}"/>\n'
        f'  <rect x="103" y="106" width="50" height="100" rx="25" fill="{SLATE}"/>\n'
        f'  <path fill="{MIST}" d="M 103 150 A 4 4 0 0 1 107 146 H 149 A 4 4 0 0 1 153 150 '
        f'V 181 A 25 25 0 0 1 103 181 Z"/>'
    )
    return svg_doc(title, body, 256, 256)


def symbol_small_svg(title="iProgress symbol, small-size cut"):
    body = (
        f'  <rect width="256" height="256" rx="56" fill="{INK}"/>\n'
        f'  <circle cx="128" cy="66" r="27" fill="{ACCENT}"/>\n'
        f'  <rect x="98" y="106" width="60" height="106" rx="30" fill="{SLATE_S}"/>\n'
        f'  <path fill="{MIST}" d="M 98 146 A 4 4 0 0 1 102 142 H 154 A 4 4 0 0 1 158 146 '
        f'V 182 A 30 30 0 0 1 98 182 Z"/>'
    )
    return svg_doc(title, body, 256, 256)


def symbol_mono_inner():
    outer = capsule_contour(88, 100, 80, 144)
    inner = capsule_contour(106, 118, 44, 108, ccw=True)
    fill = ("M 106 165 A 4 4 0 0 1 110 161 H 146 A 4 4 0 0 1 150 165 "
            "V 212 A 22 22 0 0 1 106 212 Z")
    # one path, nonzero winding: outer (+) - hole (-) + fill (+) = seamless union
    return (
        f'<circle cx="128" cy="48" r="34"/>\n'
        f'<path d="{outer} {inner} {fill}"/>'
    )


def symbol_mono_svg(title="iProgress symbol, one colour", pad=16.0):
    # tight canvas around the bare i (bbox x 88..168, y 14..244)
    tx = pad - 88.0
    ty = pad - 14.0
    body = (f'  <g fill="#000000" transform="translate({fmt(tx)} {fmt(ty)})">\n'
            f'{symbol_mono_inner()}\n  </g>')
    return svg_doc(title, body, 80.0 + 2 * pad, 230.0 + 2 * pad)


def inner_of(svg_text):
    import re
    body = re.search(r"<svg\b[^>]*>(.*)</svg>", svg_text, re.S).group(1)
    body = re.sub(r"<title>.*?</title>", "", body, flags=re.S)
    return body.strip("\n")


# ------------------------------------------------------------------ lockups
def horizontal_svg(colour=True, title="iProgress logo, horizontal", wm_ink=INK):
    wm_scale = 0.95
    els, wm_w = wordmark_elements()
    wm_w_s = wm_w * wm_scale
    if colour:
        sym_svg = symbol_primary_svg()
        sym_scale = 0.84
        # tile (16..240 in the 256 canvas) centred on y = 128
        sym_ty = 128.0 - (16.0 + 112.0) * sym_scale
        sym_tx = 20.0 - 16.0 * sym_scale
        sym_bbox_w = 224.0 * sym_scale
        sym_inner = inner_of(sym_svg)
        sym_el = (f'    <g id="symbol" transform="translate({fmt(sym_tx)} {fmt(sym_ty)}) scale({fmt(sym_scale)})">\n'
                  f'{sym_inner}\n    </g>')
    else:
        # bare i bbox: x 88..168 (80 wide), y 14..244 (230 tall)
        sym_scale = 188.0 / 230.0
        sym_bbox_w = 80.0 * sym_scale
        sym_ty = 128.0 - 129.0 * sym_scale
        sym_tx = 22.0 - 88.0 * sym_scale
        sym_inner = symbol_mono_inner()
        sym_el = (f'    <g id="symbol" fill="{INK}" transform="translate({fmt(sym_tx)} {fmt(sym_ty)}) scale({fmt(sym_scale)})">\n'
                  f'{sym_inner}\n    </g>')
    gap = 46.0
    wm_x = 22.0 + sym_bbox_w + gap
    wm_y = 128.0 - CY * wm_scale
    wm_el, _ = wordmark_group(wm_ink, colour, wm_scale, wm_x, wm_y)
    width = math.ceil(wm_x + wm_w_s + 18.0)
    return svg_doc(title, sym_el + "\n" + wm_el, width, 256)


def stacked_svg(colour=True, title="iProgress logo, stacked"):
    wm_scale = 0.95
    els, wm_w = wordmark_elements()
    wm_w_s = wm_w * wm_scale
    width = round(wm_w_s + 48.0)
    if colour:
        sym_svg = symbol_primary_svg()
        sym_scale = 0.84
        sym_tx = (width - 224.0 * sym_scale) / 2.0 - 16.0 * sym_scale
        sym_ty = 30.0 - 16.0 * sym_scale
        sym_bottom = sym_ty + 240.0 * sym_scale
        sym_el = (f'    <g id="symbol" transform="translate({fmt(sym_tx)} {fmt(sym_ty)}) scale({fmt(sym_scale)})">\n'
                  f'{inner_of(sym_svg)}\n    </g>')
    else:
        sym_scale = 0.80
        sym_tx = (width - 80.0 * sym_scale) / 2.0 - 88.0 * sym_scale
        sym_ty = 28.0 - 14.0 * sym_scale
        sym_bottom = sym_ty + 244.0 * sym_scale
        sym_el = (f'    <g id="symbol" fill="{INK}" transform="translate({fmt(sym_tx)} {fmt(sym_ty)}) scale({fmt(sym_scale)})">\n'
                  f'{symbol_mono_inner()}\n    </g>')
    gap = 34.0
    wm_x = (width - wm_w_s) / 2.0
    wm_y = sym_bottom + gap - WM_TOP * wm_scale
    wm_el, _ = wordmark_group(INK, colour, wm_scale, wm_x, wm_y)
    height = math.ceil(wm_y + WM_BOTTOM * wm_scale + 26.0)
    return svg_doc(title, sym_el + "\n" + wm_el, width, height)


def svg_doc(title, body, width, height):
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {fmt(width)} {fmt(height)}" '
        f'width="{fmt(width)}" height="{fmt(height)}" role="img" aria-labelledby="title">\n'
        f'  <title id="title">{title}</title>\n{body}\n</svg>\n'
    )


def write(path, content):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(content)
    print("wrote", os.path.relpath(path, HERE))


def main():
    files = {
        "iprogress-symbol.svg": symbol_primary_svg(),
        "iprogress-symbol-small.svg": symbol_small_svg(),
        "iprogress-symbol-mono.svg": symbol_mono_svg(),
        "iprogress-wordmark.svg": wordmark_svg(INK, True, "iProgress wordmark"),
        "iprogress-wordmark-mono.svg": wordmark_svg(INK, False, "iProgress wordmark, one colour"),
        "iprogress-horizontal.svg": horizontal_svg(True, "iProgress logo, horizontal"),
        "iprogress-horizontal-dark.svg": horizontal_svg(True, "iProgress logo, horizontal, on dark", wm_ink=MIST),
        "iprogress-horizontal-mono.svg": horizontal_svg(False, "iProgress logo, horizontal, one colour"),
        "iprogress-stacked.svg": stacked_svg(True, "iProgress logo, stacked"),
        "iprogress-stacked-mono.svg": stacked_svg(False, "iProgress logo, stacked, one colour"),
    }
    for name, content in files.items():
        write(os.path.join(MASTERS, name), content)


if __name__ == "__main__":
    main()
