#!/usr/bin/env python3
"""Runs qmllint on the bar panels, against the installed Omarchy shell.

Each panel is laid out as bin/install lays it out, its own plugin/ files
beside common/qml's, and the shell's modules are made importable as qs.*,
so qmllint sees the imports the panel will run with. Any warning fails.

missing-property is off: the shell declares Style's groups (Style.font,
Style.spacing) as plain QtObject, so qmllint can't see their members and
would flag every use.

Not run in CI, which has no Omarchy shell: mise run check:qml and the
pre-push hook run it. Without qmllint or the shell it says so and passes.

Run from anywhere: python3 .github/scripts/lint-qml.py
"""

import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PLUGINS = ["airflow", "halo", "pulse"]
QMLLINT = Path("/usr/lib/qt6/bin/qmllint")
SHELL = Path("/usr/share/omarchy/shell")


def stage(into):
    """Lays each panel out as bin/install does; returns staged file -> repo file."""
    (into / "imports").mkdir()
    (into / "imports" / "qs").symlink_to(SHELL)
    origin = {}
    for plugin in PLUGINS:
        panel = into / plugin
        shutil.copytree(ROOT / plugin / "plugin", panel)
        for path in sorted((ROOT / "common" / "qml").glob("*.qml")):
            shutil.copy(path, panel)
        for path in panel.glob("*.qml"):
            own = ROOT / plugin / "plugin" / path.name
            origin[path] = own if own.exists() else ROOT / "common" / "qml" / path.name
    return origin


def lint(into, origin):
    """Returns the warnings, one line each, against the files in the repo."""
    report = into / "lint.json"
    # qmllint's text output can come out empty even when it fails, so
    # read its JSON report instead.
    run = subprocess.run(
        [QMLLINT, "-I", into / "imports", "--json", report,
         "--missing-property", "disable", "--unused-imports", "warning",
         *sorted(origin)],
        capture_output=True,
        text=True,
    )
    if not report.exists():
        return [f"qmllint wrote no report (exit {run.returncode}): {run.stderr.strip()}"]
    problems = []
    for file in json.loads(report.read_text())["files"]:
        path = origin[Path(file["filename"])].relative_to(ROOT)
        for w in file.get("warnings", []):
            message = w["message"].splitlines()[0]
            line = f"{path}:{w.get('line', 0)}:{w.get('column', 0)}: {message} [{w.get('id', w['type'])}]"
            # common/qml is linted once per plugin: report it once.
            if line not in problems:
                problems.append(line)
    return problems


def main():
    if not QMLLINT.exists() or not SHELL.is_dir():
        print(f"skipped: needs qmllint ({QMLLINT}) and the Omarchy shell ({SHELL})")
        return 0
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        problems = lint(tmp, stage(tmp))
    for line in problems:
        print(line)
    if problems:
        return 1
    print("qml ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
