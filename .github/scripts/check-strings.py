#!/usr/bin/env python3
"""Checks that the panels' strings and their translation catalogs match.

Each plugin's QML looks its strings up in its own plugin/i18n/en.json;
common/qml/ looks them up in common/qml/link-i18n/en.json. A key the QML
asks for that the catalog lacks shows on screen as the key itself, such as
STATUS.STOPPED; a key nothing asks for is left over from a change.

Keys built at runtime, such as strings.t("feel." + flow.feel), can't be
checked one by one: every key with that prefix counts as used.

Run from anywhere: python3 .github/scripts/check-strings.py
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# strings.t("key") and strings.tn("key", n)
LITERAL = re.compile(r'\bstrings\.tn?\(\s*"([^"]+)"\s*[,)]')
# strings.t("prefix." + something)
PREFIX = re.compile(r'\bstrings\.tn?\(\s*"([^"]+)"\s*\+')


def check(name, qml_files, catalog_path):
    """Returns the problems found, one line each."""
    try:
        catalog = json.loads(catalog_path.read_text())
    except (OSError, json.JSONDecodeError) as e:
        return [f"{catalog_path.relative_to(ROOT)}: can't read it: {e}"]

    used, prefixes = {}, set()
    for path in qml_files:
        for n, line in enumerate(path.read_text().splitlines(), 1):
            for key in LITERAL.findall(line):
                used.setdefault(key, f"{path.relative_to(ROOT)}:{n}")
            prefixes.update(PREFIX.findall(line))

    problems = []
    for key, where in sorted(used.items()):
        if key not in catalog:
            problems.append(f"{where}: '{key}' isn't in {catalog_path.relative_to(ROOT)}")
    for key in sorted(catalog):
        if key not in used and not any(key.startswith(p) for p in prefixes):
            problems.append(f"{catalog_path.relative_to(ROOT)}: '{key}' isn't used by {name}")
    return problems


def main():
    problems = []
    for plugin in sorted(p.parent for p in ROOT.glob("*/plugin")):
        files = sorted((plugin / "plugin").glob("*.qml"))
        problems += check(plugin.name, files, plugin / "plugin/i18n/en.json")
    shared = ROOT / "common/qml"
    problems += check("common/qml", sorted(shared.glob("*.qml")), shared / "link-i18n/en.json")

    for p in problems:
        print(p)
    if problems:
        print(f"{len(problems)} problem(s)", file=sys.stderr)
        return 1
    print("every string the QML asks for is in its catalog, and every catalog string is used")
    return 0


if __name__ == "__main__":
    sys.exit(main())
