#!/usr/bin/env python3
"""
Draws the SPORTident hardware — the Reader BT and every SI card family — as SVG, and writes them
into `src/components/SiDevices.tsx` as React components. One definition for every drawing, so a
proportion, colour or shading rule is changed once. Proportions were measured from SPORTident's
own product photos; the drawings are ours.

    python3 scripts/si-devices.py                 # rewrite the component
    python3 scripts/si-devices.py preview.html    # and a page showing every drawing, light and dark

**Finished — change only when asked:** every drawing here, signed off 2026-12-14: `ReaderBt`,
`Siac`, `SiCard11`, `SiCard10`, `SiCard9`, `SiCard8`, `SiCard6`, `SiCard6Short`, `SiCard5Alt`,
`SiCard5`, `PCard`, `ComCardUp`, `ComCardPro` and their right-hand variants. Every card takes an
optional `number`.
"""
import json, math, re
import sys
from pathlib import Path
OUT_TSX = Path(__file__).resolve().parent.parent / "src" / "components" / "SiDevices.tsx"
OUT_HTML = sys.argv[1] if len(sys.argv) > 1 else None
FONT='font-family="ui-sans-serif,system-ui,sans-serif"'
EDGE='stroke="#a1a1aa99" stroke-width="0.8" stroke-linejoin="round"'

def svg(view, parts):
    """No text in any drawing: names and numbers do not survive being this small."""
    body = re.sub(r"<text[^>]*>.*?</text>", "", "".join(parts))
    return f'<svg viewBox="{view}" class="h-24 w-auto" aria-hidden="true">' + body + "</svg>"

def _rgb(c): c = c.lstrip("#"); return [int(c[i:i+2], 16) for i in (0, 2, 4)]
def mix(a, b, t):
    """`a` moved a fraction `t` towards `b`."""
    x, y = _rgb(a), _rgb(b)
    return "#" + "".join(f"{round(x[i] + (y[i] - x[i]) * t):02x}" for i in range(3))
def dark(c, t): return mix(c, "#000000", t)
def light(c, t): return mix(c, "#ffffff", t)
def lum(c): r, g, b = _rgb(c); return (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255
def edge(c, w=0.7):
    """A part's outline in its own colour, darker — or a light one where the part is near black,
    so it still shows on a dark page."""
    col = "#a1a1aa99" if lum(c) < 0.16 else dark(c, 0.32)
    return f'stroke="{col}" stroke-width="{w}" stroke-linejoin="round"'
def grad(gid, stops, x1, y1, x2, y2):
    """A linear gradient in the drawing's own units."""
    return (f'<linearGradient id="{gid}" gradientUnits="userSpaceOnUse" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}">'
            + "".join(f'<stop offset="{o}" stop-color="{c}"/>' for o, c in stops) + "</linearGradient>")
def round_stops(c, hi=0.2, lo=0.24):
    """Across a rounded part: darker at both edges, a soft highlight left of the middle."""
    return [(0, dark(c, lo)), (0.16, c), (0.42, light(c, hi)), (0.8, c), (1, dark(c, lo + 0.04))]

def logo(x, y, s, turn=0, square="#e11d2a"):
    """SPORTident's mark, simplified to a plain rounded square of its colour — red on the cards,
    white on the Reader BT. `turn` is kept for the callers that lay it on its side; a square does
    not need it."""
    return f'<rect x="{x:.2f}" y="{y:.2f}" width="{s:.2f}" height="{s:.2f}" rx="{s*0.22:.2f}" fill="{square}"/>'

W = 32  # every stick's drawing width

def stick(name, body, tip, *, top=4, bw=25, tip_w=None, collar_to=0.38, see_through=False,
          cap_logo=False, name_low=False, label_text=None, text="#1e1b4b", hole=True, taper=0.025, bend=1.8, ledge=None, drop=0, tip_len=0.16,
          foot_w=None, collar_bow=1.6, one_piece=False, tip_round=False, head_cut=0):
    """One silhouette for every finger stick, tip up as SPORTident photographs them: a narrow
    tip stepping out — steeply, its two bends rounded — to a collar as wide as the body; then the flat body — a white label high on
    it, two long slots and a hole at the foot. `top` sets the length, `bw` the width. Shaded
    across, so tip and body read as rounded."""
    uid = "si-" + name.lower().replace("-", "")
    foot = 94
    L = foot - top
    c = W / 2
    # The tip keeps the proportion to the head it had when the head stood 0.4 proud of the body
    # on each side.
    tw = (tip_w or bw * 0.5) * bw / (bw + 0.8)
    rr = tw / 2 if tip_round else tw * 0.38   # a round tip is a full semicircle
    y1 = top + tip_len * L         # where the tip ends and the step begins
    sl = taper * L
    rc = bend                      # how tall the step's two bends are, when it is not a ledge
    y2 = top + collar_to * L
    r = bw * 0.30
    op = ""
    if see_through:
        # Drawn solid, as the clear plastic looks over a light page — so it stays that grey on a
        # dark one rather than turning dark with it.
        body = mix(body, "#fafafa", 0.58)
    bx = c - bw / 2
    sy0, sy1 = y2 + 0.335 * L, foot - 0.07 * L
    if name_low:
        sy0 = top + 0.6945 * L        # the slots stay put; a shorter head gives the label the room
    sw = bw * 0.105
    slots = "".join(
        f" M{cx - sw/2:.2f} {sy0 + sw/2:.2f} a{sw/2:.2f} {sw/2:.2f} 0 0 1 {sw:.2f} 0 V{sy1 - sw/2:.2f} a{sw/2:.2f} {sw/2:.2f} 0 0 1 -{sw:.2f} 0 Z"
        for cx in (c - bw * 0.27, c + bw * 0.27))
    hole_d = f" M{c} {foot - 0.045 * L:.2f} m-{0.02*L:.2f} 0 a{0.02*L:.2f} {0.02*L:.2f} 0 1 0 {0.04*L:.2f} 0 a{0.02*L:.2f} {0.02*L:.2f} 0 1 0 -{0.04*L:.2f} 0 Z" if hole else ""
    # The body's sides down to the foot. With `foot_w` (a fraction of the width) they run straight
    # down to a little over halfway up from the foot, then curve in to it, the foot's corners rounded.
    if foot_w:
        R, fw = bx + bw, bw * foot_w
        Rf, Lf = c + fw / 2, c - fw / 2
        yt = foot - 0.55 * (foot - y2)
        fr_ = fw * 0.22               # the foot's corners: smallish, so the foot reads fairly flat
        yb = foot - fr_
        # One curve bowed outwards: it leaves the straight side vertically and meets the foot's
        # corner heading in and down; the corner carries on in that direction, so there is no kink.
        dy = yb - yt
        c2x, c2y = Rf + (R - Rf) * 0.35, yb - dy * 0.25
        tx, ty = Rf - c2x, yb - c2y
        n = math.hypot(tx, ty)
        tx, ty = tx / n * fr_ * 0.7, ty / n * fr_ * 0.7
        body_sides = (f"V{yt:.2f} C{R:.2f} {yt + dy * 0.3:.2f} {c2x:.2f} {c2y:.2f} {Rf:.2f} {yb:.2f} "
                      f"C{Rf + tx:.2f} {yb + ty:.2f} {Rf - fr_ * 0.4:.2f} {foot} {Rf - fr_:.2f} {foot} H{Lf + fr_:.2f} "
                      f"C{Lf + fr_ * 0.4:.2f} {foot} {Lf - tx:.2f} {yb + ty:.2f} {Lf:.2f} {yb:.2f} "
                      f"C{2 * c - c2x:.2f} {c2y:.2f} {bx:.2f} {yt + dy * 0.3:.2f} {bx:.2f} {yt:.2f}")
    else:
        body_sides = (f"V{foot - r:.2f} Q{bx + bw} {foot} {bx + bw - r:.2f} {foot} H{bx + r:.2f} Q{bx} {foot} {bx} {foot - r:.2f}")
    # The body starts under the head, but never above the shoulder's outer corners, where it would
    # show past a short collar.
    body_top = y2 - 2 if not ledge else max(y2 - 2, y1 + drop + ledge + 0.2)
    parts = [
      "<defs>" + grad(uid + "-b", round_stops(body, 0.16, 0.16), bx, 0, bx + bw, 0) + grad(uid + "-t", round_stops(tip), bx, 0, bx + bw, 0) + "</defs>",
      f'<path d="M{bx} {body_top:.2f} H{bx + bw} {body_sides} Z{slots}{hole_d}" fill-rule="evenodd" fill="url(#{uid}-b)"{op} {edge("#a1a1aa" if see_through else body)}/>',
    ]
    if not one_piece:
        parts.append(f'<path d="M{bx + 1.5} {y2 + 2.4:.2f} Q{c} {y2 + 5.4:.2f} {bx + bw - 1.5} {y2 + 2.4:.2f}" fill="none" stroke="#ffffff" stroke-opacity="0.45" stroke-width="1.1"/>')
    ly, lh, lw = y2 + 0.105 * L, 0.205 * L, bw * 0.5
    if name_low:
        ly, lw = y2 + 0.055 * L, bw * 0.52  # a clear gap under the head's curve
        lh = sy0 - ly                # down until it meets the two slots
    if not see_through:
        parts.append(f'<rect x="{c - lw/2 + 0.35:.2f}" y="{ly + 0.5:.2f}" width="{lw:.2f}" height="{lh:.2f}" rx="1.2" fill="#000" fill-opacity="0.18"/>')
    if see_through:
        # Clear plastic like the body: only its edge shows. A number, when given, sits at its left.
        parts.append(f'<rect x="{c - lw/2:.2f}" y="{ly:.2f}" width="{lw:.2f}" height="{lh:.2f}" rx="1.2" fill="none" stroke="#d4d4d8" stroke-width="0.5"/>')
    else:
        parts.append(f'<rect x="{c - lw/2:.2f}" y="{ly:.2f}" width="{lw:.2f}" height="{lh:.2f}" rx="1.2" fill="#fff"/>')
    if name_low:
        # The label carries the card's number, when given one, down its middle.
        span = lh * 1.035              # the digits' ink, not their advance, spans the label: end to end
        fs = span / (0.6 * 7)
        NUMBER_AT["SiCard" + name.split("Card")[-1]] = dict(x=c, y=ly + lh / 2, fs=fs, span=span)
    shown = label_text if label_text is not None else name
    if shown:
        parts.append(f'<text transform="translate({c} {ly + lh/2:.2f}) rotate(90)" text-anchor="middle" dominant-baseline="central" {FONT} font-weight="600" font-size="{min(5, (lh - 1.6) / (0.64 * max(len(shown), 1))):.2f}" fill="{text}">{shown}</text>')
    if name_low:
        parts.append(f'<text transform="translate({c} {(sy0 + sy1)/2:.2f}) rotate(90)" text-anchor="middle" dominant-baseline="central" {FONT} font-weight="800" font-size="{min(4.6, (sy1 - sy0 - 1) / (0.68 * len(name))):.2f}" fill="#18181b">{name}</text>')
    # Down the tip's right side, out along the shoulder, down the collar, across its foot and back
    # up the left. A `ledge` is a horizontal step with corners of that radius at both ends;
    # otherwise the step is a curve whose height is `bend`.
    tl, tr, bl, br = c - tw/2, c + tw/2, bx, bx + bw   # the head exactly as wide as the body
    # `head_cut` takes that much off the head under its shoulder and nothing else: the head is
    # drawn that much shorter there and moved down onto the body, which keeps every size.
    head_from = len(parts)
    y2 -= head_cut
    if ledge:
        k = ledge
        yo = y1 + drop             # the ledge's outer end, lower by `drop`: a slight slope
        shoulder = (f"V{y1 - k:.2f} Q{tr:.2f} {y1:.2f} {tr + k:.2f} {y1 + drop * k / (br - tr):.2f} L{br - k:.2f} {yo - drop * k / (br - tr):.2f} Q{br:.2f} {yo:.2f} {br:.2f} {yo + k:.2f} "
                    f"V{y2:.2f} Q{c} {y2 + collar_bow:.2f} {bl:.2f} {y2:.2f} V{yo + k:.2f} Q{bl:.2f} {yo:.2f} {bl + k:.2f} {yo - drop * k / (br - tr):.2f} "
                    f"L{tl - k:.2f} {y1 + drop * k / (tl - bl):.2f} Q{tl:.2f} {y1:.2f} {tl:.2f} {y1 - k:.2f}")
    else:
        shoulder = (f"V{y1 - rc:.2f} C{tr:.2f} {y1 + rc * 0.35:.2f} {br:.2f} {y1 + sl - rc * 0.35:.2f} {br:.2f} {y1 + sl + rc:.2f} "
                    f"V{y2:.2f} Q{c} {y2 + collar_bow:.2f} {bl:.2f} {y2:.2f} V{y1 + sl + rc:.2f} "
                    f"C{bl:.2f} {y1 + sl - rc * 0.35:.2f} {tl:.2f} {y1 + rc * 0.35:.2f} {tl:.2f} {y1 - rc:.2f}")
    parts += [
      f'<path d="M{c - tw/2:.2f} {top + rr:.2f} ' + (f'A{rr:.2f} {rr:.2f} 0 0 1 {c + tw/2:.2f} {top + rr:.2f} ' if tip_round else f'Q{c - tw/2:.2f} {top} {c - tw/2 + rr:.2f} {top} H{c + tw/2 - rr:.2f} Q{c + tw/2:.2f} {top} {c + tw/2:.2f} {top + rr:.2f} ') + f'{shoulder} Z" fill="url(#{uid}-{'b' if one_piece else 't'})" {edge(tip)}/>',
      f'<rect x="{c - tw/2 + 1.7:.2f}" y="{top + (rr * 0.55 if tip_round else 2.2):.2f}" width="1.6" height="{0.115 * L:.2f}" rx="0.8" fill="#ffffff" fill-opacity="0.38"/>',
    ]
    if one_piece:
        # One moulding: no seam between head and body. Paint the body over the head's lower edge.
        parts.append(f'<rect x="{bx + 0.3:.2f}" y="{y2 - 1.2:.2f}" width="{bw - 0.6:.2f}" height="{collar_bow + 2.4:.2f}" fill="url(#{uid}-b)"/>')
    if cap_logo:
        ls = bw * 0.52
        parts.append(logo(c - ls / 2, (y1 + sl + y2) / 2 - ls / 2, ls, turn=90))
    if head_cut:
        parts = parts[:head_from] + [f'<g transform="translate(0 {head_cut:.2f})">'] + parts[head_from:] + ["</g>"]
    return svg(f"0 0 {W} 96", parts)

SIAC_BOX = {}  # the white box's centre and size, where a SIAC's number goes
NUMBER_AT = {}  # per drawing that can carry a card number: where it goes, and its seven-digit size

def siac(body="#f97316"):
    """SIAC, from SPORTident's photo: a narrow domed tip flaring to the body's width, the white
    translucent part running down over the top two fifths with the mark on its side; below it
    the neon body, a step narrower than the head from a little below the white, with its white ladder — two lines across, an outline down the middle, rungs
    either side — and AIR+ at the foot. Sealed: no slot."""
    top, foot, bw = 5, 94, 26
    L, c = foot - top, W / 2
    tw, bx, r = bw * 0.56, c - bw / 2, bw * 0.3
    # A little below the white part the body steps in, one step narrower than the head.
    nw = bw - 0.9
    nx = c - nw / 2
    nr = nw * 0.3
    # The foot: a shallow arc, as if cut from a circle of radius `fr`, its two corners rounded.
    fr, fk = nw * 0.95, 1.8
    half = nw / 2 - fk
    sag = fr - math.sqrt(fr * fr - half * half)
    ye = foot - sag                # where the arc meets the corners
    foot_d = (f"V{ye - fk:.2f} Q{nx + nw:.2f} {ye:.2f} {nx + nw - fk:.2f} {ye + 0.35:.2f} "
              f"A{fr:.2f} {fr:.2f} 0 0 1 {nx + fk:.2f} {ye + 0.35:.2f} Q{nx:.2f} {ye:.2f} {nx:.2f} {ye - fk:.2f}")
    y1, y_flare, y_white = top + 0.17 * L, top + 0.25 * L, top + 0.365 * L
    shift = -0.045 * L             # the head is shorter than it was; what lies below it moves up
    ya, yb = top + 0.44 * L + shift, top + 0.475 * L + shift
    ystep = y_white + 4.2           # where the body steps in
    ya, yb = ya + 1.2, yb + 1.2
    oy0, oy1 = top + 0.51 * L + shift, top + 0.80 * L
    # The white head's lower edge carries the scale's top curve, a little wider than its top line.
    _w_top = (bw - 0.9) - 10.2
    head_r = ((bw - 0.9) * 0.95) / (1 - 0.58)
    head_arc = _w_top + 3.2
    # The tip's crown: broad across the top, turning down into the sides with tighter corners.
    tl, tr, bl, br = c - tw/2, c + tw/2, bx - 0.3, bx + bw + 0.3
    ch = tw * 0.42                 # how far down the sides the crown reaches
    crown = (f"M{tl:.2f} {top + ch:.2f} C{tl:.2f} {top + ch * 0.28:.2f} {tl + tw * 0.2:.2f} {top:.2f} {c:.2f} {top:.2f} "
             f"C{tr - tw * 0.2:.2f} {top:.2f} {tr:.2f} {top + ch * 0.28:.2f} {tr:.2f} {top + ch:.2f}")
    # The shoulder: near horizontal, sloping a little more than the SI-Card10's, rounded at both ends.
    k, drop = 1.5, 3.0
    ys, yo = y1, y1 + drop
    t = drop * k / (br - tr)
    siac_cap = (f"{crown} V{ys - k:.2f} Q{tr:.2f} {ys:.2f} {tr + k:.2f} {ys + t:.2f} L{br - k:.2f} {yo - t:.2f} Q{br:.2f} {yo:.2f} {br:.2f} {yo + k:.2f} "
                f"V{y_white:.2f} H{c + head_arc / 2:.2f} A{head_r:.2f} {head_r:.2f} 0 0 1 {c - head_arc / 2:.2f} {y_white:.2f} H{bl:.2f} V{yo + k:.2f} Q{bl:.2f} {yo:.2f} {bl + k:.2f} {yo - t:.2f} L{tl - k:.2f} {ys + t:.2f} Q{tl:.2f} {ys:.2f} {tl:.2f} {ys - k:.2f} Z")
    # The scale: 16 white lines spread evenly over the coloured part, each an arc of the foot's own
    # circle at the bottom and flatter going up, linearly. The bottom one is the widest; the next four
    # narrow quickly, then less so; the rest keep that width to the top. Thickness grows linearly.
    n_lines, y_lo, y_hi = 16, foot - 3.2, y_white + 4.2
    TOP_FLAT = 0.58               # how much flatter the top line is than the foot
    w_max, w_min = nw - 6.0, nw - 10.2
    marks = []
    line_y = [y_lo - (y_lo - y_hi) * i / (n_lines - 1) for i in range(n_lines)]
    line_y[0] += 1.1                # the bottom one sits a little lower than the spacing says
    for i in range(n_lines):
        y = line_y[i]
        t = i / (n_lines - 1)
        w = w_max - (w_max - w_min) * (1 - (1 - min(i, 4) / 4) ** 2)
        th = 0.85 + (1.25 - 0.85) * t
        h = w / 2
        rr_i = fr / (1 - TOP_FLAT * t)   # flatter towards the top: the curvature falls linearly
        lift = rr_i - math.sqrt(rr_i * rr_i - h * h)
        marks.append(f'<path d="M{c - h:.2f} {y - lift:.2f} A{rr_i:.2f} {rr_i:.2f} 0 0 0 {c + h:.2f} {y - lift:.2f}" fill="none" stroke="#fff" stroke-opacity="0.92" stroke-width="{th:.2f}" stroke-linecap="round"/>')
    rungs = "".join(marks)
    # The middle box, solid white: from just under the 2nd line from the top to just above the 11th.
    # Below it the lines break for the box's width — all but the bottom one, which runs whole.
    box_top, box_bottom = line_y[14] + 1.1, line_y[5] - 1.1
    SIAC_BOX.update(cx=c, cy=(box_top + box_bottom) / 2, h=box_bottom - box_top, w=bw * 0.3)
    NUMBER_AT["Siac"] = dict(x=c, y=(box_top + box_bottom) / 2, fs=(box_bottom - box_top - 1.6) / (0.6 * 7), span=box_bottom - box_top - 1.6)
    ls = bw * 0.5
    # The head: a slightly dirty grey-white, frosted rather than clear.
    cap = [(0, "#c5c2bb"), (0.18, "#e4e2dc"), (0.45, "#efede8"), (0.82, "#e1dfd9"), (1, "#c1beb7")]
    logo_y = (y1 + 3 + y_white) / 2 - ls / 2
    tint_mid = logo_y + ls / 2     # the body's colour shows faintly through the head up to here,
    tint_top = logo_y + ls * 0.2   # fading out just above
    parts = [
      "<defs>" + grad("si-siac-b", round_stops(body, 0.22, 0.14), bx, 0, bx + bw, 0) + grad("si-siac-t", cap, bx, 0, bx + bw, 0)
      + f'<linearGradient id="si-siac-tint" gradientUnits="userSpaceOnUse" x1="0" y1="{y_white + 1:.2f}" x2="0" y2="{tint_top:.2f}"><stop offset="0" stop-color="{body}" stop-opacity="0.42"/><stop offset="{(y_white + 1 - tint_mid) / (y_white + 1 - tint_top):.3f}" stop-color="{body}" stop-opacity="0.22"/><stop offset="1" stop-color="{body}" stop-opacity="0"/></linearGradient>'
      + f'<clipPath id="si-siac-hc"><path d="{siac_cap}"/></clipPath>' + "</defs>",
      f'<path d="M{bx} {y1 + drop:.2f} H{bx + bw} V{ystep - 1.4:.2f} C{bx + bw} {ystep + 0.8:.2f} {nx + nw:.2f} {ystep + 0.8:.2f} {nx + nw:.2f} {ystep + 3.4:.2f} {foot_d} V{ystep + 3.4:.2f} C{nx:.2f} {ystep + 0.8:.2f} {bx} {ystep + 0.8:.2f} {bx} {ystep - 1.4:.2f} Z" fill="url(#si-siac-b)" {edge(body)}/>',
      rungs,
      f'<rect x="{c - bw*0.15:.2f}" y="{box_top:.2f}" width="{bw*0.3:.2f}" height="{box_bottom - box_top:.2f}" rx="0.8" fill="#fff"/>',
      f'<rect x="{c - bw*0.15:.2f}" y="{box_bottom + 0.4:.2f}" width="{bw*0.3:.2f}" height="{line_y[0] - 1.3 - box_bottom - 0.4:.2f}" fill="url(#si-siac-b)"/>',
      f'<text transform="translate({c} {(oy1 + foot - 2)/2:.2f}) rotate(-90)" text-anchor="middle" dominant-baseline="central" {FONT} font-weight="700" font-size="4.3" fill="#fff">AIR+</text>',
      f'<path d="{siac_cap}" fill="url(#si-siac-t)" stroke="#a8a29e" stroke-width="0.7" stroke-linejoin="round"/>',
      f'<rect x="{c - tw/2 + 2:.2f}" y="{top + 4}" width="1.8" height="{0.1 * L:.2f}" rx="0.9" fill="#fff" fill-opacity="0.8"/>',
      f'<rect x="{bx - 1:.2f}" y="{tint_top:.2f}" width="{bw + 2:.2f}" height="{y_white + 2 - tint_top:.2f}" fill="url(#si-siac-tint)" clip-path="url(#si-siac-hc)"/>',
      logo(c - ls / 2, logo_y, ls, turn=90),
    ]
    return svg(f"0 0 {W} 96", parts)

def pcard():
    """SI-pCard, from the photo: a white square with one top corner cut off, a round hole in the
    other, an oblong slot at the middle of the top edge, the mark at the left and the card's number
    beside it."""
    parts = [
      "<defs>" + grad("si-pcard", [(0, "#ffffff"), (1, "#e3e9f0")], 2, 2, 58, 62) + "</defs>",
      f'<path d="M7 2 H43 L58 17 V56 Q58 62 52 62 H8 Q2 62 2 56 V7 Q2 2 7 2 Z '
      f'M11.5 11 m-3.6 0 a3.6 3.6 0 1 0 7.2 0 a3.6 3.6 0 1 0 -7.2 0 Z '
      f'M25 5 H38 a2 2 0 0 1 0 4 H25 a2 2 0 0 1 0 -4 Z" fill-rule="evenodd" fill="url(#si-pcard)" stroke="#9ca3af" stroke-width="0.8" stroke-linejoin="round"/>',
      logo(5.3, 19, 24, square="#e3131f"),
    ]
    # As printed: the mark at the left, a little below the top's hole; the number level, to its
    # right, about a third of the way down it.
    NUMBER_AT["PCard"] = dict(x=45, y=26.5, span=16, turn=0)
    return svg("0 0 60 64", parts)

uid_name = {"si-comcard-up": "ComCardUp", "si-comcard-pro": "ComCardPro",
            "si-comcard-up-r": "ComCardUpRight", "si-comcard-pro-r": "ComCardProRight"}

def comcard(name, bezel, uid, numbers="#18181b", hand="left"):
    """ComCard Up / Pro, traced from SPORTident's drawing: one grey plate — a rounded arm, the deep
    U of the finger slot, a tall tab slanting down to the compass with a ringed hole under it, the
    label between two slots on a block squared off at the bottom — and the compass in a full disc
    of plate, from which the right side and the bottom run straight to a point. The compass: an
    orange ring outermost, a milled grey rim, a wide ticked bezel (yellow on the Up, white on the
    Pro), red lines, a white and orange needle."""
    cx, cy, R = 52.07, 43.13, 27.9            # the disc of plate round the compass
    k = 25.1 / 24.6                           # the compass, a touch larger than first drawn
    tip = (69.47, 73.6)                       # the point under it
    # The two straight edges leave the disc as tangents through the point.
    dx, dy = tip[0] - cx, tip[1] - cy
    d, toward = math.hypot(dx, dy), math.atan2(dy, dx)
    half = math.acos(R / d)
    right = (cx + R * math.cos(toward - half), cy + R * math.sin(toward - half))
    under = (cx + R * math.cos(toward + half), cy + R * math.sin(toward + half))
    block = 61.07                             # the left block's bottom edge
    meet = (cx - math.sqrt(R * R - (block - cy) ** 2), block)
    # The block's bottom flows into the disc: leave the disc a little before they meet and curve
    # onto the bottom edge a little after.
    am = math.atan2(meet[1] - cy, meet[0] - cx) - 0.2
    fillet_from = (cx + R * math.cos(am), cy + R * math.sin(am))
    # Where the tab's slanted edge, run on, reaches the disc.
    (ax, ay), (ex, ey) = (28, 1.6), (37.1, 17.3)
    ux, uy = ex - ax, ey - ay
    fx, fy = ax - cx, ay - cy
    qa, qb, qc = ux * ux + uy * uy, 2 * (fx * ux + fy * uy), fx * fx + fy * fy - R * R
    t = (-qb - math.sqrt(qb * qb - 4 * qa * qc)) / (2 * qa)
    hit = (ax + t * ux, ay + t * uy)
    at = math.atan2(hit[1] - cy, hit[0] - cx) + 0.07       # a little round the disc from it
    tab_end = (cx + R * math.cos(at), cy + R * math.sin(at))
    def toward_tip(p, k):
        """A point `k` along from the tip towards `p`, for rounding it."""
        return (tip[0] + (p[0] - tip[0]) * k, tip[1] + (p[1] - tip[1]) * k)
    t1, t2 = toward_tip(right, 0.06), toward_tip(under, 0.08)
    face = 15.3 * k
    ticks = "".join(
        f'<line x1="{cx + (face + 0.4) * math.cos(a):.2f}" y1="{cy + (face + 0.4) * math.sin(a):.2f}" x2="{cx + (face + (2.4 if i % 3 == 0 else 1.5)) * math.cos(a):.2f}" y2="{cy + (face + (2.4 if i % 3 == 0 else 1.5)) * math.sin(a):.2f}" stroke="{numbers}" stroke-width="0.3"/>'
        for i, a in ((i, i * math.pi / 36) for i in range(72)))
    lines = "".join(f'<line x1="{cx - 30 + k * 6}" y1="{cy + 26}" x2="{cx - 15 + k * 6}" y2="{cy - 26}" stroke="#ef4444" stroke-width="0.55"/>' for k in range(9))
    parts = [
      "<defs>" + grad(uid + "-p", [(0, "#ececef"), (0.5, "#d6d6db"), (1, "#bdbdc5")], 2, 2, 70, 74) + f'<clipPath id="{uid}"><circle cx="{cx}" cy="{cy}" r="{face}"/></clipPath></defs>',
      # Up the left side, over the arm, down into the finger slot and out, over the tab, down its
      # slanted edge to the disc, round the disc to the right tangent, to the point, back along
      # the under tangent to the disc, round to the block, along its bottom to a rounded corner.
      f'<path d="M1.57 51 L1.07 15.2 Q1.07 10.67 5.4 10.67 H8.9 Q10.67 10.67 10.67 12.5 V24.8 A6.4 6.4 0 0 0 23.47 24.8 '
      f'V3.4 Q23.47 0.93 26 0.93 H26.9 Q27.6 0.93 28 1.6 L{ex} {ey} Q{hit[0]:.2f} {hit[1]:.2f} {tab_end[0]:.2f} {tab_end[1]:.2f} '
      f'A{R} {R} 0 0 1 {right[0]:.2f} {right[1]:.2f} L{t1[0]:.2f} {t1[1]:.2f} Q{tip[0]} {tip[1]} {t2[0]:.2f} {t2[1]:.2f} '
      f'L{under[0]:.2f} {under[1]:.2f} A{R} {R} 0 0 1 {fillet_from[0]:.2f} {fillet_from[1]:.2f} Q{meet[0]:.2f} {meet[1]:.2f} {meet[0] - 5:.2f} {block} H11 C6.2 {block} 1.57 55.6 1.57 51 Z" '
      f'fill="url(#{uid}-p)" stroke="#9a9aa2" stroke-width="0.7" stroke-linejoin="round"/>',
      # The red scale down the tab's slanted edge, and the mark at the point.
      f'<path d="M28.6 2.9 L37 17.2 M30.9 7.3 L29.8 7.9 M33.6 11.9 L32.5 12.5 M36.2 16.4 L35.1 17" stroke="#dc2626" stroke-width="0.6"/>',
      f'<path d="M66.7 68.4 L68.7 71.9" stroke="#dc2626" stroke-width="0.8"/>',
      f'<circle cx="30.4" cy="18" r="3.6" fill="#e4e4e7" stroke="#b4b4bb" stroke-width="0.4"/>',
      f'<circle cx="30.4" cy="18" r="2" fill="#fafafa" stroke="#a1a1aa" stroke-width="0.5"/>',
      f'<rect x="8.7" y="36.3" width="2" height="16" rx="1" fill="#fafafa" stroke="#a1a1aa" stroke-width="0.4"/>',
      f'<rect x="23.3" y="36.3" width="2" height="16" rx="1" fill="#fafafa" stroke="#a1a1aa" stroke-width="0.4"/>',
      f'<rect x="12.67" y="40.5" width="8.4" height="15.3" rx="1.2" fill="#fff"/>',
      logo(14.07, 41.4, 5.6),
      f'<circle cx="{cx}" cy="{cy}" r="{24.6 * k:.2f}" fill="none" stroke="#f0805a" stroke-width="0.9"/>',
      f'<circle cx="{cx}" cy="{cy}" r="{23.2 * k:.2f}" fill="#e4e4e7" stroke="#a1a1aa" stroke-width="0.3"/>',
      f'<circle cx="{cx}" cy="{cy}" r="{22.4 * k:.2f}" fill="none" stroke="#a1a1aa" stroke-width="0.9" stroke-dasharray="0.7 0.7"/>',
      f'<circle cx="{cx}" cy="{cy}" r="{21.3 * k:.2f}" fill="{bezel}" stroke="#a1a1aa" stroke-width="0.3"/>',
      ticks,
      f'<circle cx="{cx}" cy="{cy}" r="{face}" fill="#fff"/>',
      f'<g clip-path="url(#{uid})">{lines}</g>',
      f'<circle cx="{cx + 2}" cy="{cy - 7}" r="0.85" fill="#dc2626"/><circle cx="{cx + 5.2}" cy="{cy - 9.8}" r="0.85" fill="#dc2626"/><circle cx="{cx + 5.6}" cy="{cy - 5}" r="0.85" fill="#dc2626"/>',
      f'<g transform="rotate(-6 {cx} {cy})"><rect x="{cx - 14.4}" y="{cy - 1.8}" width="14.4" height="3.6" fill="#fafafa" stroke="#3f3f46" stroke-width="0.35"/>'
      f'<path d="M{cx - 13.6} {cy - 0.7} H{cx - 2.4} M{cx - 13.6} {cy + 0.7} H{cx - 2.4}" stroke="#18181b" stroke-width="0.35"/>'
      f'<rect x="{cx}" y="{cy - 2}" width="15" height="4" fill="#ea580c"/>'
      f'<path d="M{cx + 10.8} {cy - 1.5} L{cx + 14.3} {cy} L{cx + 10.8} {cy + 1.5} Z" fill="#18181b"/></g>',
      f'<circle cx="{cx}" cy="{cy}" r="2" fill="#fff" stroke="#18181b" stroke-width="0.6"/>',
    ]
    if hand == "right":
        # The other hand's card is the plate mirrored, the compass on it as it is: it still reads
        # the right way round.
        ring = next(i for i, p_ in enumerate(parts) if p_.startswith(f'<circle cx="{cx}" cy="{cy}" r="{24.6 * k:.2f}"'))
        parts = ([parts[0], '<g transform="matrix(-1 0 0 1 82 0)">'] + parts[1:ring]
                 + ['</g>', f'<g transform="translate({82 - 2 * cx:.2f} 0)">'] + parts[ring:] + ['</g>'])
    # The number, level, in the empty strip between the finger slot and the label.
    NUMBER_AT[uid_name[uid]] = dict(x=13.6 if hand == "left" else 82 - 13.6, y=33.7, span=20, turn=0)
    return svg("0 0 82 76", parts)

def reader_bt():
    """Reader BT, measured from the photo. The carbon black BSF-9 holder: narrow at the head,
    widening to its full width a third of the way down and on a little to the foot, slanted oval holes at the shoulders, a
    silver nut at each shoulder and each foot. Inside it, nearly as wide, the teardrop station —
    pointed at the head — with its black cord all round the edge, a stud at the tip and two cord
    ends down onto the white card ring; then two studs, the display with its number, the white
    label panel and the si mark. At the foot, two rounded right-angled triangular holes in the holder, the right angle outermost, their
    outer halves showing beside the station's round lower corners."""
    def nut(x, y):
        pts = " ".join(f"{x + 2.4 * math.cos(math.pi / 3 * k):.2f},{y + 2.4 * math.sin(math.pi / 3 * k):.2f}" for k in range(6))
        return (f'<polygon points="{pts}" fill="url(#si-rbt-n)" stroke="#3f3f46" stroke-width="0.4"/>'
                f'<circle cx="{x}" cy="{y}" r="1" fill="#71717a" fill-opacity="0.55"/>')
    def oval(x, y, rx, ry, rot):
        a = math.radians(rot)
        dx, dy = rx * math.cos(a), rx * math.sin(a)
        return f" M{x - dx:.2f} {y - dy:.2f} A{rx} {ry} {rot} 1 0 {x + dx:.2f} {y + dy:.2f} A{rx} {ry} {rot} 1 0 {x - dx:.2f} {y - dy:.2f} Z"
    def tri(pts, r=0.9):
        """A triangular hole with its corners rounded by `r`, as the holder's two at the foot."""
        out = ""
        for i, (x, y) in enumerate(pts):
            px, py = pts[i - 1]
            nx, ny = pts[(i + 1) % 3]
            def toward(ax, ay, d):
                L_ = math.hypot(ax - x, ay - y)
                return x + (ax - x) * d / L_, y + (ay - y) * d / L_
            a, b_ = toward(px, py, r), toward(nx, ny, r)
            out += (f" M{a[0]:.2f} {a[1]:.2f}" if i == 0 else f" L{a[0]:.2f} {a[1]:.2f}") + f" Q{x} {y} {b_[0]:.2f} {b_[1]:.2f}"
        return out + " Z"
    holder = ("M14 1.6 H38 C44 2.6 47.4 9 48.6 16 C49.7 23 50.3 32 50.5 42 L51.5 91 C51.5 99 48.5 103 43 103 H9 "
              "C3.5 103 0.5 99 0.5 91 L1.5 42 C1.7 32 2.3 23 3.4 16 C4.6 9 8 2.6 14 1.6 Z")
    drop = ("M26 3.6 C19 4.6 12.4 12 8.3 20.8 C5 28 3.2 36 2.6 44 C1.6 56 1.6 70 2.2 76 C2.8 91 13.5 101.4 23 101.4 "
            "H29 C38.5 101.4 49.2 91 49.8 76 C50.4 70 50.4 56 49.4 44 C48.8 36 47 28 43.7 20.8 C39.6 12 33 4.6 26 3.6 Z")
    parts = [
      "<defs>"
      + grad("si-rbt-h", [(0, "#3a3a3e"), (0.5, "#1f1f22"), (1, "#141416")], 0, 0, 52, 104)
      + grad("si-rbt-s", [(0, "#2c2c30"), (0.45, "#151517"), (1, "#0b0b0c")], 6, 4, 46, 100)
      + grad("si-rbt-l", [(0, "#ffffff"), (0.55, "#f1f1f3"), (1, "#d9d9de")], 10, 49, 42, 92)
      + grad("si-rbt-r", [(0, "#ffffff"), (1, "#cdd0d6")], 18, 12, 34, 31)
      + grad("si-rbt-n", [(0, "#e4e4e7"), (1, "#8e8e96")], 0, -2, 0, 2).replace('gradientUnits="userSpaceOnUse" x1="0" y1="-2" x2="0" y2="2"', 'x1="0" y1="0" x2="1" y2="1"')
      + "</defs>",
      f'<path d="{holder}{oval(13.4, 8.4, 3.7, 2.3, -38)}{oval(38.6, 8.4, 3.7, 2.3, 38)}{tri(((5.4, 94), (5.4, 100), (13.7, 100)), 2.6)}{tri(((46.6, 94), (46.6, 100), (38.3, 100)), 2.6)}" fill-rule="evenodd" fill="url(#si-rbt-h)" stroke="#a1a1aa80" stroke-width="0.7" stroke-linejoin="round"/>',
      f'<path d="{drop}" fill="url(#si-rbt-s)"/>',
      f'<path d="{drop}" fill="none" stroke="#030304" stroke-width="2.7" stroke-linejoin="round"/>',
      f'<path d="M25 4.4 C18.6 6 12.8 13 9.2 21 C6.2 28 4.4 36 3.8 44 C3.2 52 3.1 60 3.5 68" fill="none" stroke="#7c7c85" stroke-opacity="0.75" stroke-width="0.55" stroke-linecap="round"/>',
      f'<path d="M48.6 60 C48.6 70 48 78 46.6 84" fill="none" stroke="#7c7c85" stroke-opacity="0.45" stroke-width="0.5" stroke-linecap="round"/>',
      f'<circle cx="26" cy="21.3" r="10.5" fill="#060607"/>',
      f'<circle cx="26" cy="21.3" r="9.6" fill="url(#si-rbt-r)"/>',
      f'<circle cx="26" cy="21.3" r="6.6" fill="#1a1a1c"/>',
      f'<circle cx="26" cy="21.3" r="6.6" fill="none" stroke="#000" stroke-opacity="0.5" stroke-width="0.8"/>',
      f'<ellipse cx="24.2" cy="19" rx="3" ry="2.1" fill="#6b6b73" fill-opacity="0.7"/>',
      f'<path d="M15.2 10.9 L20.4 15.5 M36.8 10.9 L31.6 15.5" stroke="#030304" stroke-width="2.7" stroke-linecap="round"/>',
      f'<path d="M15.5 10.4 L20 14.4 M37.4 11.6 L32.9 15.6" stroke="#8a8a93" stroke-opacity="0.8" stroke-width="0.5" stroke-linecap="round"/>',
      f'<circle cx="26" cy="6.5" r="1.6" fill="#030304"/><circle cx="25.6" cy="6.1" r="0.5" fill="#8a8a93"/>',
      f'<circle cx="16.4" cy="30.2" r="1.9" fill="#030304"/><circle cx="16" cy="29.7" r="0.55" fill="#8a8a93"/>',
      f'<circle cx="35.6" cy="30.2" r="1.9" fill="#030304"/><circle cx="35.2" cy="29.7" r="0.55" fill="#8a8a93"/>',
      f'<rect x="9.6" y="33.5" width="32.8" height="12.8" rx="1.8" fill="#040405" stroke="#46464c" stroke-width="0.6"/>',
      f'<rect x="11.2" y="35" width="29.6" height="9.8" rx="1" fill="#3d443d"/>',
      f'<text x="26" y="41.1" text-anchor="middle" {FONT} font-size="3.1" fill="#2a322a">1000012</text>',
      f'<path d="M11.6 35.4 H40.4 L38 37.4 H13.6 Z" fill="#fff" fill-opacity="0.07"/>',
      f'<rect x="9.8" y="48.9" width="32.4" height="42.4" rx="1.9" fill="url(#si-rbt-l)"/>',
      logo(22.1, 93, 7.8, square="#f4f4f5"),
      nut(6.6, 16.4), nut(45.4, 16.4), nut(3.4, 87.2), nut(48.6, 87.2),
    ]
    return svg("0 0 52 104", parts)

# SI-Card8, 9, 10 and 11 are one moulding: 10 and 11 in clear plastic with the mark on the cap,
# 8 and 9 coloured through with a white label. SI-Card6 is the SI-Card8, a little shorter.
SI_CARD_8_TO_11 = dict(bw=24, tip_w=15.5, tip_len=0.166, collar_to=0.358, ledge=1.4, drop=1.5, foot_w=0.88,
                       collar_bow=2.6, name_low=True)

DEVICES = [
  ("ReaderBt", "SPORTident Reader BT", reader_bt()),
  ("Siac", "SIAC", siac()),
  ("SiCard11", "SI-Card11", stick("SI-Card11", "#e5e7eb", "#facc15", **SI_CARD_8_TO_11, see_through=True, cap_logo=True, label_text="SPORTident", text="#52525b")),
  ("SiCard10", "SI-Card10", stick("SI-Card10", "#e5e7eb", "#e02d21", **SI_CARD_8_TO_11, see_through=True, cap_logo=True, label_text="SPORTident", text="#52525b")),
  ("SiCard9", "SI-Card9", stick("SI-Card9", "#d1121f", "#111113", **SI_CARD_8_TO_11)),
  ("SiCard8", "SI-Card8", stick("SI-Card8", "#1d4ed8", "#111113", **SI_CARD_8_TO_11)),
  ("SiCard6", "SI-Card6", stick("SI-Card6", "#c81e1e", "#b99653", **SI_CARD_8_TO_11, top=11)),
  # The other SI-Card6: the head under its shoulder 70% as tall, every other size the same.
  ("SiCard6Short", "SI-Card6, shorter head", stick("SI-Card6Short", "#c81e1e", "#b99653",
                                                   **SI_CARD_8_TO_11, top=11, head_cut=0.3 * (0.358 - 0.166) * (94 - 11))),
  # An SI-Card5 made in the shorter SI-Card6's moulding, exactly as it is.
  ("SiCard5Alt", "SI-Card5, in the shorter SI-Card6's shape", stick("SI-Card5Alt", "#c81e1e", "#b99653",
                                                   **SI_CARD_8_TO_11, top=11, head_cut=0.3 * (0.358 - 0.166) * (94 - 11))),
  ("SiCard5", "SI-Card5", stick("SI-Card5", "#f0522a", "#f0522a", top=22, bw=21, tip_w=13.5, collar_to=0.325, tip_len=0.2744, tip_round=True, ledge=1.85, drop=1.6, hole=False,
                                       name_low=True, one_piece=True)),
  ("PCard", "SI-pCard", pcard()),
  ("ComCardUp", "ComCard Up", comcard("ComCard Up", "#fbbf24", "si-comcard-up")),
  ("ComCardPro", "ComCard Pro", comcard("ComCard Pro", "#f4f4f5", "si-comcard-pro")),
  ("ComCardUpRight", "ComCard Up, right hand", comcard("ComCard Up", "#fbbf24", "si-comcard-up-r", hand="right")),
  ("ComCardProRight", "ComCard Pro, right hand", comcard("ComCard Pro", "#f4f4f5", "si-comcard-pro-r", hand="right")),
]

def jsx(s):
    for a, b in [('class=', 'className='), ('aria-hidden="true"', 'aria-hidden'), ('stroke-width', 'strokeWidth'),
                 ('font-family', 'fontFamily'), ('font-weight', 'fontWeight'), ('font-size', 'fontSize'),
                 ('text-anchor', 'textAnchor'), ('dominant-baseline', 'dominantBaseline'), ('fill-rule', 'fillRule'),
                 ('fill-opacity', 'fillOpacity'), ('clip-path', 'clipPath'), ('stroke-opacity', 'strokeOpacity'),
                 ('stroke-linecap', 'strokeLinecap'), ('stroke-linejoin', 'strokeLinejoin'), ('stroke-dasharray', 'strokeDasharray'), ('stop-color', 'stopColor'), ('stop-opacity', 'stopOpacity')]:
        s = s.replace(a, b)
    return s

tsx = ['/**',
 " * Generated by `scripts/si-devices.py` — change that and rerun it, not this file.",
 " *",
 " * SPORTident hardware as drawings — the Reader BT and every SI card SPORTident lists — beside",
 " * `FeatureCards`' BSM7 and BSM8, in the same size and manner. Drawings, not photographs:",
 " * SPORTident's product photos are theirs; proportions are measured from them. A device's",
 " * colours are its own, so they do not follow the theme. SI-Card11 is drawn as the SI-Card10,",
 " * with no picture to go by.",
 ' */', '']
for name, label, s in DEVICES:
    if name in NUMBER_AT:
        at = NUMBER_AT[name]
        number = (
            "{number != null && number !== \"\" ? (\n"
            f"      <text transform=\"translate({at['x']:.2f} {at['y']:.2f}) rotate({at.get('turn', 90)})\" textAnchor=\"middle\" dominantBaseline=\"central\" "
            f"fontFamily=\"ui-monospace,SFMono-Regular,Menlo,Consolas,monospace\" fontWeight=\"700\" "
            f"fontSize={{{at['span']:.2f} / (0.6 * Math.max(7, String(number).length))}} fill=\"#18181b\">\n"
            "        {number}\n      </text>\n    ) : null}"
        )
        body = jsx(s).replace("</svg>", "\n    " + number + "\n    </svg>")
        where = "in the white box" if name == "Siac" else "down the middle of its label"
        if name == "PCard":
            where, way = "to the right of the mark", "level"
        elif name.startswith("ComCard"):
            where, way = "above the label, under the finger slot", "level"
        else:
            way = "top to bottom"
        tsx += [f'/** {label}, its own number {where} when given one — {way}, as printed, monospace, sized for seven digits. */',
                f'export function {name}({{ number }}: {{ number?: string | number }}) {{', f'  return (\n    {body}\n  );', '}\n']
        continue
    tsx += [f'/** {label}. */', f'export function {name}() {{', f'  return (\n    {jsx(s)}\n  );', '}\n']
tsx.append("/** Every drawing with SPORTident's own product name, for a list or a gallery. */")
tsx.append('export const SI_DEVICES = [')
tsx += [f'  {{ name: {json.dumps(label)}, Picture: {name} }},' for name, label, _ in DEVICES]
tsx.append('] as const;')
open(OUT_TSX, "w").write("\n".join(tsx) + "\n")

def numbered(name, value):
    at = NUMBER_AT[name]
    svg_ = [x for x in DEVICES if x[0] == name][0][2]
    return svg_.replace("</svg>", f'<text transform="translate({at["x"]:.2f} {at["y"]:.2f}) rotate({at.get("turn", 90)})" text-anchor="middle" dominant-baseline="central" font-family="ui-monospace,SFMono-Regular,Menlo,Consolas,monospace" font-weight="700" font-size="{at["span"] / (0.6 * 7):.2f}" fill="#18181b">{value}</text></svg>')
DEVICES_PREVIEW = (DEVICES[:2] + [("SiacN", "SIAC, number 8123456", numbered("Siac", "8123456"))] + DEVICES[2:4]
                   + [("SiCard10N", "SI-Card10, number 2012345", numbered("SiCard10", "2012345"))] + DEVICES[4:6]
                   + [("SiCard8N", "SI-Card8, number 8765432", numbered("SiCard8", "8765432"))] + DEVICES[6:9]
                   + [("SiCard6N", "SI-Card6, number 612345", numbered("SiCard6", "612345")), ("SiCard6ShortN", "SI-Card6, shorter head, number 612345", numbered("SiCard6Short", "612345")), ("SiCard5N", "SI-Card5, number 412345", numbered("SiCard5", "412345")), ("SiCard5AltN", "SI-Card5 in SI-Card6's shape, number 412345", numbered("SiCard5Alt", "412345"))] + [("PCardN", "SI-pCard, number 4829432", numbered("PCard", "4829432"))] + DEVICES[9:]
                   + [("ComCardUpN", "ComCard Up, number 7001234", numbered("ComCardUp", "7001234")),
                      ("ComCardUpRightN", "ComCard Up, right hand, number 7001234", numbered("ComCardUpRight", "7001234"))])
cells = "".join(f'<figure>{s.replace("class=\"h-24 w-auto\"", "")}<figcaption>{label}</figcaption></figure>' for _, label, s in DEVICES_PREVIEW)
(open(OUT_HTML, "w").write(f'''<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>SPORTident drawings — draft</title>
<meta name="claude:search" content="A gallery of simple flat drawings of orienteering timing hardware: a Bluetooth card reader and every SI card family, each captioned with its product name. Shown twice, on a light and on a dark ground, to check the drawings read on both. A draft for review.">
<style>body{{font-family:system-ui,sans-serif;margin:0;padding:24px;background:#fafafa;color:#18181b}}
h1{{font-size:18px;margin:0 0 4px}} p{{margin:0 0 20px;color:#52525b;font-size:14px;max-width:70ch}}
.grid{{display:flex;flex-wrap:wrap;gap:28px;align-items:flex-end}}
figure{{margin:0;display:grid;justify-items:center;gap:6px}} svg{{height:150px;width:auto}}
figcaption{{font-size:12px;font-weight:600}}
.dark{{background:#18181b;color:#fafafa;padding:20px;border-radius:12px;margin-top:24px}}</style></head>
<body><h1>SPORTident drawings — ninth draft</h1>
<p>No text anywhere; the si mark is a plain red rounded square — white on the Reader BT. SI-Card11 has no picture, so it is drawn as the SI-Card10.</p>
<div class="grid">{cells}</div>
<div class="dark"><div class="grid">{cells}</div></div></body></html>''') if OUT_HTML else None)

print("ok", len(DEVICES))
