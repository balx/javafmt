#!/usr/bin/env python3
"""Writes docs/bench.svg from the benchmark table in README.md (numbers below must match it)."""
import sys

ROWS = [  # (label, google-java-format ms, javafmt ms)
    ("1 file (957 lines)", 860, 17.3),
    ("216 files", 5190, 447),
    ("All of guava (3,258 files)", 23400, 5360),
]
W, LAB, BAR_X, BAR_W = 800, 230, 240, 380
FONT = "-apple-system,Segoe UI,Helvetica,Arial,sans-serif"
MONO = "ui-monospace,SFMono-Regular,Menlo,monospace"


def fmt(ms):
    return f"{ms / 1000:.2f} s" if ms >= 1000 else f"{ms:g} ms"


def ratio(r):
    return f"{r:.0f}x" if r >= 10 else f"{r:.1f}x"


def bar(v, ref, color, text, y):
    w = max(3, BAR_W * v / ref)
    return (f'<rect x="{BAR_X}" y="{y}" width="{w:.1f}" height="22" rx="4" fill="{color}"/>'
            f'<text x="{BAR_X + w + 8:.1f}" y="{y + 16}" class="v">{text}</text>')


parts, y = [], 70
for label, gjf, ours in ROWS:
    parts.append(f'<text x="{LAB}" y="{y + 16}" class="l" text-anchor="end">{label}</text>')
    parts.append(bar(gjf, gjf, "#9ca3af", fmt(gjf), y))
    parts.append(bar(ours, gjf, "#f59e0b", f"{fmt(ours)}  ({ratio(gjf / ours)} faster)", y + 28))
    y += 78
h = y + 30
sys.stdout.write(f'''<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{h}" viewBox="0 0 {W} {h}">
<style>.t{{font:600 18px {FONT};fill:#111827}}.s{{font:13px {FONT};fill:#6b7280}}.l{{font:14px {FONT};fill:#374151}}.v{{font:13px {MONO};fill:#374151}}@media (prefers-color-scheme:dark){{.t{{fill:#f9fafb}}.l,.v{{fill:#d1d5db}}.s{{fill:#9ca3af}}}}</style>
<text x="20" y="30" class="t">javafmt vs google-java-format 2.0.0 - byte-identical output</text>
<text x="20" y="50" class="s">Formatting guava, wall time, GitHub runner ubuntu-latest (lower is better)</text>
<rect x="{BAR_X}" y="{h - 26}" width="12" height="12" rx="2" fill="#9ca3af"/><text x="{BAR_X + 18}" y="{h - 16}" class="l">google-java-format</text>
<rect x="{BAR_X + 170}" y="{h - 26}" width="12" height="12" rx="2" fill="#f59e0b"/><text x="{BAR_X + 188}" y="{h - 16}" class="l">javafmt</text>
{"".join(parts)}
</svg>
''')
