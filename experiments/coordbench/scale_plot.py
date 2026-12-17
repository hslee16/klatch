#!/usr/bin/env python3
"""The scaling curve of scenario S7 (#1372) as an SVG: one small panel per metric, team size across, one line per arm.

    python3 experiments/coordbench/scale_plot.py RESULTS_DIR [--out FILE] [--metric NAME]... [--model ID]

The numbers are those of the report's "Scaling curve" table (scale.scaling: the median of the valid runs per arm and size, the
newest metric and fixture hash versions only), and records of different models are never drawn together. A size with no value
is a gap, not a zero. Standard library only; it reads record files and writes one file."""
import argparse
import math
import os
import sys
from xml.sax.saxutils import escape, quoteattr

import fixhash
import metricver
import report
import scale

DEFAULT_METRICS = ("coordination_context_tokens_per_member", "messages_per_agent", "max_coord_result_chars",
                   "hook_digest_bytes_per_member", "units_per_usd", "tickets_per_agent_minute")
# colour and marker follow the arm, not its position, so a missing arm repaints nothing
STYLES = {"B1": ("#257de0", "circle"), "K2": ("#f47230", "square"), "K3": ("#00b894", "diamond"),
          "B1-roles": ("#f2a600", "triangle")}
OTHER_STYLE = ("#666666", "circle")
OFFSETS = {"B1": -9, "K2": -3, "K3": 3, "B1-roles": 9}  # sideways, so equal values of two arms stay visible
INK, MUTED, GRID = "#191919", "#666666", "#e4e4e4"
COLUMNS, PANEL_W, PANEL_H, HEAD_H, FOOT_H = 2, 460, 270, 56, 30
LEFT, RIGHT, TOP, BOTTOM = 64, 24, 52, 40  # the plot area inside a panel


def _text(x, y, s, size=12, fill=INK, anchor="start"):
    return '<text x="%.1f" y="%.1f" font-size="%d" fill="%s" text-anchor="%s">%s</text>' % (x, y, size, fill, anchor, escape(s))


def _marker(shape, x, y, attrs, title=""):
    body = "<title>%s</title>" % escape(title) if title else ""
    if shape == "circle":
        return '<circle cx="%.1f" cy="%.1f" r="5" %s>%s</circle>' % (x, y, attrs, body)
    if shape == "square":
        return '<rect x="%.1f" y="%.1f" width="9" height="9" %s>%s</rect>' % (x - 4.5, y - 4.5, attrs, body)
    offs = ((0, -6), (6, 0), (0, 6), (-6, 0)) if shape == "diamond" else ((0, -6), (6, 5), (-6, 5))
    return '<polygon points="%s" %s>%s</polygon>' % (" ".join("%.1f,%.1f" % (x + dx, y + dy) for dx, dy in offs), attrs, body)


def _step(top):
    """A round tick step giving at most five intervals from 0 to top."""
    raw = top / 4.0
    base = 10 ** math.floor(math.log10(raw))
    return next(m * base for m in (1, 2, 2.5, 5, 10) if m * base >= raw)


def _xmap(sizes):
    span = sizes[-1] - sizes[0]
    inner = PANEL_W - LEFT - RIGHT - 40
    return lambda n: LEFT + 20 + (inner * (n - sizes[0]) / span if span else inner / 2.0)


def _axes(sizes, step, top, ymap):
    out = []
    for i in range(int(round(top / step)) + 1):
        y = ymap(i * step)
        out.append('<line x1="%d" y1="%.1f" x2="%d" y2="%.1f" stroke="%s"/>' % (LEFT, y, PANEL_W - RIGHT, y, GRID))
        out.append(_text(LEFT - 8, y + 4, "%g" % (i * step), 11, MUTED, "end"))
    xmap = _xmap(sizes)
    out += [_text(xmap(n), PANEL_H - BOTTOM + 18, str(n), 11, MUTED, "middle") for n in sizes]
    out.append(_text((LEFT + PANEL_W - RIGHT) / 2.0, PANEL_H - 6, "agents", 11, MUTED, "middle"))
    return out


def _series(metric, arm, row, sizes, xmap, ymap):
    """The line segments (between neighbouring sizes that both have a value) and the markers of one arm."""
    colour, shape = STYLES.get(arm, OTHER_STYLE)
    pts = [None if row["values"][str(n)] is None else (n, row["values"][str(n)]) for n in sizes]
    out = []
    for a, b in zip(pts, pts[1:]):
        if a and b:
            out.append('<polyline data-metric=%s points="%.1f,%.1f %.1f,%.1f" fill="none" stroke="%s" stroke-width="2"/>'
                       % (quoteattr(metric), xmap(a[0]), ymap(a[1]), xmap(b[0]), ymap(b[1]), colour))
    for n, v in filter(None, pts):
        x, y, runs = xmap(n), ymap(v), row["n"][str(n)]
        attrs = ('fill="%s" stroke="#ffffff" stroke-width="1.5" data-metric=%s data-arm=%s data-n="%d" data-value="%r" '
                 'data-x="%.1f" data-y="%.1f"' % (colour, quoteattr(metric), quoteattr(arm), n, v, x, y))
        out.append(_marker(shape, x, y, attrs, "%s, %d agents: %g (median of %d runs)" % (arm, n, v, runs)))
    return out


def _panel(metric, curve):
    sizes = curve["sizes"]
    rows = {arm: next(r for r in e["rows"] if r["metric"] == metric) for arm, e in curve["arms"].items()}
    values = [v for r in rows.values() for v in r["values"].values() if v is not None]
    out = [_text(12, 18, metric, 13)]
    missing = [a for a, r in rows.items() if all(v is None for v in r["values"].values())]
    if missing:
        out.append(_text(12, 34, ", ".join("%s: no data" % a for a in missing), 11, MUTED))
    if not values:
        return out
    peak = max(values) or 1.0
    step = _step(peak)
    top = step * math.ceil(peak / step - 1e-9)
    ymap = lambda v: PANEL_H - BOTTOM - (PANEL_H - BOTTOM - TOP) * v / top
    out += _axes(sizes, step, top, ymap)
    for arm, row in rows.items():
        xmap = lambda n, dx=OFFSETS.get(arm, 0): _xmap(sizes)(n) + dx
        out += _series(metric, arm, row, sizes, xmap, ymap)
    return out


def _legend(arms):
    out, x = [], 12
    for arm in arms:
        colour, shape = STYLES.get(arm, OTHER_STYLE)
        out.append(_marker(shape, x + 6, 40, 'fill="%s"' % colour))
        out.append(_text(x + 18, 44, arm))
        x += 42 + 8 * len(arm)
    return out


def render(curve, metrics=DEFAULT_METRICS, title="Scaling curve"):
    """The SVG text for a scale.scaling() result: a panel per metric."""
    width = COLUMNS * PANEL_W
    height = HEAD_H + FOOT_H + PANEL_H * ((len(metrics) + COLUMNS - 1) // COLUMNS)
    out = ['<svg xmlns="http://www.w3.org/2000/svg" width="%d" height="%d" viewBox="0 0 %d %d" font-family="sans-serif">'
           % (width, height, width, height), '<rect width="100%" height="100%" fill="#ffffff"/>', _text(12, 22, title, 16)]
    out += _legend(curve["arms"])
    for i, metric in enumerate(metrics):
        out.append('<g transform="translate(%d,%d)">' % (PANEL_W * (i % COLUMNS), HEAD_H + PANEL_H * (i // COLUMNS)))
        out += _panel(metric, curve)
        out.append("</g>")
    out.append(_text(12, height - 10, "Median of the valid runs per arm and size. The values as a table: the report's "
                     "Scaling curve section.", 11, MUTED))
    return "\n".join(out + ["</svg>", ""])


def _parse(argv):
    p = argparse.ArgumentParser(description="plot the S7 scaling curve from run records")
    p.add_argument("results_dir")
    p.add_argument("--out", help="the SVG file (default RESULTS_DIR/scaling.svg)")
    p.add_argument("--metric", action="append", choices=[m for m, _ in scale.METRICS], metavar="NAME",
                   help="a metric of the scaling table (repeatable; default: %s)" % ", ".join(DEFAULT_METRICS))
    p.add_argument("--model", help="the model to plot, when the records hold more than one")
    return p.parse_args(argv)


def _scale_records(records, model):
    """(records of one model, its name), or ValueError saying why nothing can be drawn."""
    by = report.split_by_model([r for r in records if scale.derive(r) is not None])
    if not by:
        raise ValueError("no scale runs in the results directory")
    if model is None and len(by) > 1:
        raise ValueError("records of more than one model are never pooled; pick one with --model: %s" % ", ".join(by))
    name = model or next(iter(by))
    if name not in by:
        raise ValueError("no scale runs of model %s; the records have: %s" % (name, ", ".join(by)))
    return by[name], name


def main(argv=None):
    try:
        a = _parse(argv)
    except SystemExit as e:
        return e.code
    records, problems = report.load_results(a.results_dir)
    for pr in problems:
        print("warning: %s" % pr, file=sys.stderr)
    try:
        records, model = _scale_records(records, a.model)
        curve = scale.scaling(fixhash.newest_only(metricver.newest_only(records)))
        if curve is None:
            raise ValueError("no scale runs that are valid and of a scenario named <name>-n<N>")
    except ValueError as e:
        print("scale_plot.py: %s" % e, file=sys.stderr)
        return 2
    out = a.out or os.path.join(a.results_dir, "scaling.svg")
    with open(out, "w", encoding="utf-8") as f:
        f.write(render(curve, tuple(a.metric or DEFAULT_METRICS), "Scaling curve, model %s" % model))
    print("wrote %s" % out)
    return 0


if __name__ == "__main__":
    sys.exit(main())
