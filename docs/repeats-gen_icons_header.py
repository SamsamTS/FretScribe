"""Measure header icons (same style as gen_icons.py). Usage: gen_icons_header.py OUT_DIR"""
import os, sys

P_, S_ = "#E8EAEE", "#9AA3B2"


def p(d, c=P_):
    return f'<path d="{d}" stroke="{c}"/>'


def dots(x):
    return "".join(f'<circle cx="{x}" cy="{y}" r="1.3" fill="{P_}" stroke="none"/>' for y in (9, 15))


ICONS = {
    "check": p("M5 12.5l4.5 4.5L19 7.5"),
    "close": p("M6 6l12 12M18 6 6 18"),
    "anchor": f'<circle cx="12" cy="5" r="2" stroke="{S_}"/>' + p("M12 7v14M8 11h8M5 14a7 7 0 0 0 14 0", S_),
    "repeat-start": '<path d="M6 4v16" stroke="#E8EAEE" stroke-width="3"/>' + p("M11 4v16") + dots(16),
    "repeat-end": '<path d="M18 4v16" stroke="#E8EAEE" stroke-width="3"/>' + p("M13 4v16") + dots(8),
    "alt-ending": p("M4 19V6h16") + p("M10 12l2.5-1.5V19", S_),
}

for name, body in ICONS.items():
    svg = ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" '
           f'stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">{body}</svg>\n')
    open(os.path.join(sys.argv[1], name + ".svg"), "w").write(svg)
