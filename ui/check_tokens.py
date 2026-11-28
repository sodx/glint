#!/usr/bin/env python3
"""Proves the window's CSS uses only design tokens.

    python3 ui/check_tokens.py            # exit 1 and a list of offenders if anything is raw

The token blocks at the top of ui/index.html's stylesheet (every `:root` rule) are the one place
where raw values live. Everywhere else, in the stylesheet and in style="" attributes written by
the page's markup and script, these must come from a token:

- font sizes (font-size and the font shorthand), letter-spacing and font-weight
- padding, margin and gap (a 4 px grid: --sp-*; 0, auto, -1px for border overlap, and lengths
  relative to the window or the box, like 16vh or 100%, pass)
- border-radius (--r-*)
- box-shadow (--e-*, --halo-*, --ring-*, --hairline, --gap-bg; none passes)
- colours: no hex, rgb(), hsl(), oklch() or named colours outside the tokens
- durations in transition and animation (--d-*), and easings (--ease-*)

DESIGN.md describes the tokens. Run by `cargo test -p glint-server` (tests/ui_tokens.rs).
"""
import re
import sys
from pathlib import Path

HTML = Path(__file__).with_name("index.html")
NAMED = r"\b(?:white|black|red|green|blue|gray|grey|orange|purple|yellow|pink|silver|navy|teal)\b"
RAW_COLOR = re.compile(r"#[0-9a-fA-F]{3,8}\b|\b(?:rgba?|hsla?|oklch|oklab|lab|lch)\(|" + NAMED)
LENGTH = re.compile(r"(?<![\w-])-?\d*\.?\d+(?:px|rem|em|%|vh|vw|ch)?(?![\w-])")
TIME = re.compile(r"(?<![\w-])\d*\.?\d+m?s\b")
BEZIER = re.compile(r"cubic-bezier\(|\b(?:ease|ease-in|ease-out|ease-in-out)\b")


def strip_vars(v):
    """The value with var(...) and calc() over tokens removed; what is left must be keywords."""
    prev = None
    while prev != v:
        prev = v
        v = re.sub(r"var\(--[\w-]+(?:,[^()]*)?\)", " ", v)
    return v


def check_decl(prop, value):
    prop, v = prop.strip().lower(), value.strip()
    if prop.startswith("--"):
        return None  # a local custom property (like --qa-w or --depth) is not a styling value
    bare = strip_vars(v)
    if RAW_COLOR.search(re.sub(r"url\([^)]*\)", "", bare)) and prop not in ("font-feature-settings", "font-variation-settings"):
        return "raw colour"
    if prop in ("font-size", "letter-spacing", "font-weight"):
        if re.search(r"\d", bare) and bare.strip() not in ("0",):
            return "raw " + prop
    if prop == "font":
        # Only the size (before an optional /line-height) must be a token; weight too if given.
        size = re.sub(r"/[^\s]+", "", bare)
        if re.search(r"(?<![\w-])\d*\.?\d+(px|rem|em|%)", size) or re.search(r"(?<![\w-])[1-9]00\b", size):
            return "raw font size or weight"
    if re.fullmatch(r"(padding|margin|gap|row-gap|column-gap)(-[a-z-]+)?", prop):
        left = re.sub(r"calc\(([^()]|\([^()]*\))*\)", lambda m: "" if not LENGTH.search(strip_vars(m.group(0)).replace("calc(", "").replace("-1 *", "").replace("/ 2", "").replace("* 2", "")) else m.group(0), bare)
        for tok in LENGTH.findall(left):
            if tok not in ("0", "-1px") and not re.search(r"(%|vh|vw|ch)$", tok):
                return f"raw {prop} {tok}"
    if prop.startswith("border-radius") or prop.endswith("-radius"):
        for tok in LENGTH.findall(bare):
            if tok != "0":
                return f"raw radius {tok}"
    if prop == "box-shadow" and bare.strip() not in ("", "none") and LENGTH.search(bare):
        return "raw shadow"
    if prop.startswith("transition") or prop.startswith("animation"):
        if TIME.search(bare):
            return "raw duration"
        if BEZIER.search(bare):
            return "raw easing"
    return None


def main():
    src = HTML.read_text()
    css = src[src.index("<style>") + 7 : src.index("</style>")]
    line0 = src[: src.index("<style>")].count("\n") + 1
    css = re.sub(r"/\*.*?\*/", lambda m: "\n" * m.group(0).count("\n"), css, flags=re.S)
    bad = []
    # Rules: selector { declarations } (media and keyframes wrappers fall through naturally).
    for m in re.finditer(r"([^{}]+)\{([^{}]*)\}", css):
        sel = m.group(1).strip()
        if re.fullmatch(r"(:root(\[[^\]]*\])?\s*,?\s*)+", sel):
            continue  # the token blocks
        for d in m.group(2).split(";"):
            if ":" not in d:
                continue
            prop, value = d.split(":", 1)
            why = check_decl(prop, value)
            if why:
                line = line0 + css[: m.start(2)].count("\n") + m.group(2)[: m.group(2).index(d)].count("\n")
                bad.append(f"ui/index.html:{line}: {why}: {sel[-60:]} {{ {d.strip()} }}")
    # style="" in markup and in the script's templates
    for m in re.finditer(r'style="([^"]*)"', src):
        if m.start() > src.index("<style>") and m.start() < src.index("</style>"):
            continue
        for d in m.group(1).split(";"):
            if ":" not in d or "${" in d.split(":", 1)[0]:
                continue
            prop, value = d.split(":", 1)
            why = check_decl(prop, value)
            if why:
                bad.append(f"ui/index.html:{src[: m.start()].count(chr(10)) + 1}: {why} in style attribute: {d.strip()}")
    # the script setting styles by hand
    for m in re.finditer(r"\.style\.(?!setProperty\(\"--)[a-zA-Z]+\s*=", src):
        bad.append(f"ui/index.html:{src[: m.start()].count(chr(10)) + 1}: script sets a style directly: {m.group(0)}")
    if bad:
        print("\n".join(bad))
        print(f"{len(bad)} value(s) bypass the design tokens; see DESIGN.md.")
        return 1
    print("ui/index.html: every size, space, radius, shadow, colour and duration comes from a token.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
