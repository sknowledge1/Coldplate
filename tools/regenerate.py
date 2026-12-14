import argparse
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DERIVED = (
    "crates/coldplate-proto/src/generated/",
    "crates/coldplate-ui/src/controller/fan_controls.rs",
    "crates/coldplate-ui/ui/controller-editors.slint",
    "docs/devices/controller-fields.md",
    "TESTED.md",
    "lang/coldplate-ui.pot",
)


def derived(path):
    return any(path.startswith(name) if name.endswith("/") else name == path for name in DERIVED)


def main():
    parser = argparse.ArgumentParser(description="Rebuild the shared files from this checkout.")
    parser.add_argument("--check", action="store_true")
    options = ["--check"] if parser.parse_args().check else []
    for tool in ("device-definitions", "extract-texts"):
        subprocess.run([sys.executable, f"tools/{tool}.py", *options], cwd=ROOT, check=True)


if __name__ == "__main__":
    main()
