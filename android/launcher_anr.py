#!/usr/bin/env python3
"""Recognize exactly the disposable Android Pixel Launcher ANR overlay.

Not a generic dialog dismissal or browser-error bypass. No UI action here.
"""
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path


def close_point(xml: bytes) -> tuple[int, int] | None:
    if len(xml) > 1024 * 1024:
        return None
    try:
        tree = ET.fromstring(xml)
    except ET.ParseError:
        return None
    if tree.tag != "hierarchy":
        return None
    nodes = list(tree.iter("node"))
    if not nodes or any(n.get("package") != "android" for n in nodes):
        return None
    titles = [n for n in nodes if n.get("resource-id") == "android:id/alertTitle"]
    if len(titles) != 1 or titles[0].get("text") != "Pixel Launcher isn't responding":
        return None
    buttons = [n for n in nodes if n.get("resource-id") == "android:id/aerr_close"]
    if len(buttons) != 1:
        return None
    b = buttons[0]
    if (b.get("class"), b.get("text"), b.get("enabled"), b.get("clickable")) != (
        "android.widget.Button", "Close app", "true", "true"
    ):
        return None
    m = re.fullmatch(r"\[(\d{1,5}),(\d{1,5})\]\[(\d{1,5}),(\d{1,5})\]", b.get("bounds", ""))
    if m is None:
        return None
    x1, y1, x2, y2 = map(int, m.groups())
    if not (x1 < x2 <= 10000 and y1 < y2 <= 10000):
        return None
    return (x1 + x2) // 2, (y1 + y2) // 2


def browser_receipt(xml: bytes, address: str) -> bool:
    if len(xml) > 1024 * 1024:
        return False
    try:
        tree = ET.fromstring(xml)
    except ET.ParseError:
        return False
    nodes = list(tree.iter("node"))
    return (tree.tag == "hierarchy" and bool(nodes)
            and all(n.get("package") == "tech.spacecorps.browser" for n in nodes)
            and any(value.startswith("Rust rendered " + address + " · ")
                    and " commands" in value
                    for n in nodes for value in (n.get("text", ""), n.get("content-desc", ""))))


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--receipt":
        path = Path(sys.argv[2])
        sys.exit(0 if path.stat().st_size <= 1024 * 1024
                 and browser_receipt(path.read_bytes(), sys.argv[3]) else 1)
    path = Path(sys.argv[1])
    if path.stat().st_size <= 1024 * 1024 and (point := close_point(path.read_bytes())) is not None:
        print(*point)
