import io
import re
import runpy
import subprocess
import sys
import tarfile
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path

APP = "packaging/io.github.sknowledge1.Coldplate"
DESKTOP = APP + ".desktop"
STORE = APP + ".metainfo.xml"
PO = re.compile(r"lang/([a-zA-Z][a-zA-Z0-9_@-]*)/LC_MESSAGES/coldplate-ui\.po")
LANG = "{http://www.w3.org/XML/1998/namespace}lang"
FIELDS = {"component/summary", "component/description/p",
          "component/screenshots/screenshot/caption", "component/releases/release/description/p"}
EXTRACT = "tools/extract-texts.py"


def git(root, *args):
    return subprocess.check_output(["git", "--no-replace-objects", *args], cwd=root,
                                   stderr=subprocess.PIPE).decode()


def require(ok, message):
    if not ok:
        raise ValueError(message)


def desktop(text, languages):
    fixed, strings = [], {}
    key = None
    for line in text.split("\n"):
        field = re.fullmatch(r"(GenericName|Comment|Keywords)\[([^]]+)\]=(.+)", line)
        if field:
            name, code, value = field.groups()
            require(name == key and code in languages and (name, code) not in strings
                    and value.strip(), "unexpected desktop translation")
            strings[name, code] = value
        else:
            fixed.append(line)
            key = line.partition("=")[0]
    return fixed, strings


def store(text, languages):
    require("<!" not in text and text.count("<?") == int(text.startswith("<?xml ")), "unexpected XML")
    root = ET.fromstring(text)
    strings = {}

    def walk(node, path, address):
        source = None
        index = 0
        for child in list(node):
            field = path + "/" + child.tag
            if LANG in child.attrib and field in FIELDS:
                code = child.attrib[LANG]
                key = address, index, code
                require(code in languages and source == field and key not in strings
                        and len(child.attrib) == 1 and not len(child) and (child.text or "").strip()
                        and not (child.tail or "").strip(), "unexpected store translation")
                strings[key] = child.text
                previous = node[index - 1]
                require(not (previous.tail or "").strip(), "unexpected mixed content")
                previous.tail = child.tail
                node.remove(child)
            else:
                index += 1
                source = field if not child.attrib and not len(child) and (child.text or "").strip() else None
                walk(child, field, (*address, index))
    walk(root, root.tag, ())
    return (text.split("<component", 1)[0], ET.tostring(root)), strings


def metadata(path, old, new, languages):
    parse = desktop if path == DESKTOP else store
    fixed, before = parse(old, languages)
    same, after = parse(new, languages)
    require(fixed == same and before.keys() <= after.keys() and before != after, "other metadata changed")

    def protected(text):
        pattern = r"(?:https?|ftp)://\S+|\b(?:flatpak run|coldplatectl)\b.*|--[\w-]+(?:=\S+)?"
        return re.findall(pattern, " ".join(text.split()))

    for key, value in after.items():
        require(protected(value) == protected(before.get(key, "")), "link or command changed")
    return sorted({key[-1] for key in after if after[key] != before.get(key)})


def matches(required, actual, optional):
    return required <= actual and all(name in optional and name not in required and count == 1
                                      for name, count in (actual - required).items())


def catalogue(api, found, code, old, new):
    read = api["Catalogue"].read
    before, after = read(code, old), read(code, new)
    require(before.header == after.header and after.field("Language") == code, "language headers changed")
    canonical = api["render"](found, after)
    synced = canonical == new
    if not synced:
        require(before.entries.keys() == after.entries.keys(), "partial catalogue refresh")
        blocks = old.rstrip("\n").split("\n\n")
        require(len(blocks) == len(before.entries) + 1, "ambiguous base catalogue")
        rendered = canonical.rstrip("\n").split("\n\n")
        ordered = sorted(found, key=lambda k: (k[1], k[0]))
        expected = dict(zip(ordered, rendered[1:], strict=True))
        blocks[0] = rendered[0]
        for i, key in enumerate(before.entries, 1):
            if before.entries[key] != after.entries[key]:
                blocks[i] = expected[key]
        require("\n\n".join(blocks) + "\n" == new, "source or reference changed")

    def flags(row):
        return [flag for flag in row.get("flags", []) if flag != "fuzzy"]

    gaps, wrong = [], []
    for key, entry in after.entries.items():
        previous = before.entries.get(key, {})
        require(flags(entry) == flags(previous), "catalogue flags changed")
        if entry == previous:
            continue
        require(key in found and entry["many"] == found[key]["many"], "source changed")
        forms = list(entry["forms"].values())
        if "fuzzy" in entry["flags"] or not forms or not all(v.strip() for v in forms):
            gaps.append(key[1])
            continue
        places = api["places"]
        optional = places(" ".join(found[key]["notes"]))
        for form in forms:
            actual = places(form)
            sources = [key[1], entry["many"] or key[1]]
            if not any(matches(places(source), actual, optional) for source in sources):
                wrong.append(key[1])
                break
    complete = synced and api["translated"](found, after) == len(found)
    return dict(complete=complete, gaps=gaps, wrong=wrong, synced=synced)


def relevant(name):
    return name in (STORE, DESKTOP, EXTRACT, "lang/LINGUAS") or bool(PO.fullmatch(name))


def inspect(root, base):
    rows = git(root, "diff", "--raw", "--no-renames", "-z", base, "--").split("\0")[:-1]
    paths = rows[1::2]
    if not paths or not all(p in (DESKTOP, STORE) or PO.fullmatch(p) for p in paths):
        return None
    require(all(r.startswith(":100644 100644 ") and r.endswith(" M") for r in rows[::2])
            and not git(root, "ls-files", "--others", "--exclude-standard", "-z"), "unexpected files")
    languages = git(root, "show", base + ":lang/LINGUAS").splitlines()
    plan = dict(catalogues={}, metadata={})
    api = None
    found = None
    for path in paths:
        old = git(root, "show", base + ":" + path)
        new = (root / path).read_bytes().decode()
        if match := PO.fullmatch(path):
            code = match[1]
            require(code in languages, "new language")
            if api is None:
                api = runpy.run_path(str(root / EXTRACT))
            try:
                if found is None:
                    found = api["collect"]()
                plan["catalogues"][code] = catalogue(api, found, code, old, new)
            except api["Problem"] as error:
                raise ValueError(str(error)) from error
        else:
            plan["metadata"][path] = metadata(path, old, new, languages)
    if revision := cutoff(root, base):
        plan["cutoff"] = revision
    return plan


def focus(root, base):
    if not (root / "lang/LINGUAS").is_file():
        return None
    try:
        return inspect(root, base)
    except (KeyError, OSError, ValueError, subprocess.CalledProcessError, ET.ParseError) as error:
        print("Full checks:", error, file=sys.stderr)
        return None


def commands(plan, base):
    if plan["catalogues"] or plan.get("cutoff"):
        yield [sys.executable, "-B", "tools/verify/translations.py", "check", base]
    if plan["catalogues"]:
        flags = ["--check", "--lint", "--long"]
        if all(item["complete"] for item in plan["catalogues"].values()):
            flags = ["--check", "--sync", "--lint", "--complete", "--long"]
        yield [sys.executable, "-B", EXTRACT, *flags]
    if DESKTOP in plan["metadata"]:
        yield ["tools/dev", "desktop-file-validate", DESKTOP]
    if STORE in plan["metadata"]:
        yield ["tools/dev", "appstreamcli", "validate", "--no-net", STORE]


def cutoff(root, base):
    messages = git(root, "log", "--format=%B", base+"..HEAD")
    claims = re.findall(r"(?im)^Translation-Cutoff:[ \t]*(.*)$", messages)
    if not claims:
        return None
    return claims[0] if len(set(claims)) == 1 and claims[0] else "invalid"


def dated(root, base, plan, revision):
    require(re.fullmatch("[0-9a-f]{40}", revision), "name one cutoff commit")
    git(root, "merge-base", "--is-ancestor", revision, base)
    api = runpy.run_path(str(root / EXTRACT))
    current = api["collect"]()
    with tempfile.TemporaryDirectory() as folder:
        archive = subprocess.check_output(["git", "--no-replace-objects", "archive", revision, "crates"], cwd=root)
        with tarfile.open(fileobj=io.BytesIO(archive)) as source:
            for entry in source:
                if entry.isfile() and entry.name.endswith((".rs", ".slint", ".js")):
                    source.extract(entry, folder, filter="data")
        then = api["collect"](Path(folder))
    for code in plan["catalogues"]:
        path = f"lang/{code}/LC_MESSAGES/coldplate-ui.po"
        read = api["Catalogue"].read
        old, prior = [read(code, git(root, "show", ref+":"+path)).entries for ref in (revision, base)]
        new = read(code, (root/path).read_text()).entries
        for key in prior.keys() | new.keys():
            if key not in then or old.get(key) != prior.get(key):
                require(new.get(key) == prior.get(key), f"preserve later text {key}")
        for key in then.keys() & current.keys():
            if current[key]["many"] != then[key]["many"]:
                require(new.get(key) == prior.get(key), f"preserve changed plural {key}")
                continue
            entry = new.get(key)
            require(entry and "fuzzy" not in entry["flags"] and all(entry["forms"].values()),
                    f"untranslated at the cutoff: {key}")
    languages = git(root, "show", base+":lang/LINGUAS").splitlines()
    for path in plan["metadata"]:
        parse = desktop if path == DESKTOP else store
        fixed, old = parse(git(root, "show", revision+":"+path), languages)
        same, prior = parse(git(root, "show", base+":"+path), languages)
        require(fixed == same, "store sources moved since cutoff, separate store corrections")
        _, new = parse((root/path).read_text(), languages)
        for key in prior:
            if old.get(key) != prior[key]:
                require(new.get(key) == prior[key], "preserve later store translation")


def check(root, plan, base=None):
    if plan.get("cutoff"):
        dated(root, base, plan, plan["cutoff"])
    if not plan["catalogues"]:
        return
    api = runpy.run_path(str(root / EXTRACT))
    found = api["collect"]()
    nested = api["Texts"]()
    ui = root / "crates/coldplate-ui/ui"
    for path in sorted(ui.rglob("*.slint")):
        if path.parent != ui:
            api["read_slint"](path.relative_to(root).as_posix(), path.read_text(), nested)
    for key, entry in nested.found.items():
        require(key in found and entry["files"] <= found[key]["files"]
                and entry["many"] == found[key]["many"], f"extractor missed {entry['files']}")
    for code, details in plan["catalogues"].items():
        require(not details["gaps"], f"{code} missing translations: {details['gaps'][:5]}")
        require(not details["wrong"], f"{code} changed places in braces: {details['wrong'][:5]}")
        path = root / f"lang/{code}/LC_MESSAGES/coldplate-ui.po"
        cat = api["Catalogue"].read(code, path.read_text())
        errors = api["lint"](code, cat, found)
        require(not errors, str(errors[:5]))


if __name__ == "__main__":
    action, base = sys.argv[1:]
    root = Path.cwd()
    plan = inspect(root, base)
    require(action == "check" and plan, "translation scope changed")
    check(root, plan, base)
