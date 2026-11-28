"""Writes the language, framework and file-type marks into ui/index.html's icon sprite.

The paths come from ui/tech-icons.json (Simple Icons, CC0; each mark is a trademark of its owner
and only names what Glint works with). Run it after changing that file:

    /opt/homebrew/bin/python3 ui/tech_icons.py
"""
import json
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parent.parent
INDEX = ROOT / "ui" / "index.html"
data = json.loads((ROOT / "ui" / "tech-icons.json").read_text())
symbols = "\n".join(
    f'  <symbol id="t-{k}" viewBox="0 0 24 24"><path d="{d}"/></symbol>' for k, d in sorted(data["icons"].items())
)
block = f"  <!-- tech:start (ui/tech_icons.py, {data['source']}) -->\n{symbols}\n  <!-- tech:end -->"
html = INDEX.read_text()
if "<!-- tech:start" in html:
    html = re.sub(r"  <!-- tech:start.*?<!-- tech:end -->", lambda _: block, html, flags=re.S)
else:
    at = html.index('  <symbol id="i-spark"')
    end = html.index("\n", at) + 1
    html = html[:end] + block + "\n" + html[end:]
INDEX.write_text(html)
print(f"{len(data['icons'])} marks written")
