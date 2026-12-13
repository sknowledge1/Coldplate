#!/usr/bin/env python3
import argparse
import json
from pathlib import Path

ROOT = "coldplate-appimage"


def main():
    parser = argparse.ArgumentParser(
        description="Merges the CycloneDX SBOMs of the programs in the AppImage into one, "
        "with the Ubuntu packages whose libraries it carries.",
        epilog="tools/build-appimage.sh runs it in the build container.",
    )
    parser.add_argument("output", type=Path, help="the merged SBOM to write")
    parser.add_argument("sboms", nargs="+", type=Path, metavar="SBOM", help="the SBOM of one program")
    parser.add_argument(
        "--deb",
        action="append",
        default=[],
        metavar="PACKAGE=VERSION",
        help="an Ubuntu package the AppImage carries a library of; may be given more than once",
    )
    arguments = parser.parse_args()

    boms = [json.loads(path.read_text("utf-8")) for path in arguments.sboms]
    programs = [bom["metadata"]["component"] for bom in boms]
    components = {program["bom-ref"]: program for program in programs}
    dependencies = {ROOT: {program["bom-ref"] for program in programs}}
    for bom in boms:
        for component in bom.get("components", []):
            components.setdefault(component["bom-ref"], component)
        for entry in bom.get("dependencies", []):
            dependencies.setdefault(entry["ref"], set()).update(entry.get("dependsOn", []))
    for deb in arguments.deb:
        package, version = deb.split("=", 1)
        purl = f"pkg:deb/ubuntu/{package}@{version}?arch=amd64&distro=ubuntu-22.04"
        components[purl] = {"type": "library", "bom-ref": purl, "name": package, "version": version, "purl": purl}
        dependencies[ROOT].add(purl)

    merged = {
        "bomFormat": "CycloneDX",
        "specVersion": boms[0]["specVersion"],
        "version": 1,
        "metadata": {
            "timestamp": boms[0]["metadata"]["timestamp"],
            "tools": boms[0]["metadata"]["tools"],
            "component": {
                "type": "application",
                "bom-ref": ROOT,
                "name": "Coldplate AppImage",
                "version": programs[0]["version"],
                "licenses": programs[0].get("licenses", []),
                "externalReferences": programs[0].get("externalReferences", []),
            },
        },
        "components": sorted(components.values(), key=lambda component: component["bom-ref"]),
        "dependencies": [
            {"ref": ref, "dependsOn": sorted(used)} for ref, used in sorted(dependencies.items())
        ],
    }
    arguments.output.write_text(json.dumps(merged, indent=2, ensure_ascii=False) + "\n", "utf-8")


if __name__ == "__main__":
    main()
