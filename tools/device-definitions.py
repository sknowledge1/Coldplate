import argparse
import json
import re
import sys
from itertools import groupby
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PROTO = ROOT / "crates/coldplate-proto"
OUTPUT = PROTO / "src/generated"
UI = ROOT / "crates/coldplate-ui/src/controller/fan_controls.rs"
EDITORS = ROOT / "crates/coldplate-ui/ui/controller-editors.slint"
REFERENCE = ROOT / "docs/devices/controller-fields.md"
TYPES = {"u8": ("U8", 0, 255), "bit": ("Bit8", 0, 1),
         "u16be": ("U16", 0, 65535), "i16be": ("I16", -32768, 32767)}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def unique(values):
    values = list(values)
    require(len(values) == len(set(values)), f"duplicate in {values}")


def object_from_pairs(pairs):
    unique(k for k, _ in pairs)
    return dict(pairs)


def uint(value, limit=65535):
    return type(value) is int and 0 < value <= limit


def only_keys(obj, names):
    extra = set(obj) - set(names.split())
    require(not extra, f"unknown keys: {sorted(extra)}")


def validate_controller(device):
    fields = device["fields"]
    require(uint(device["settings"]["structure"]), "settings structure")
    require(uint(device["software_sensors"], 255) and device["backup"], "controller")
    unique(f["variant"] for f in fields)
    unique(f["key"] for f in fields)
    unique(f["editor"] for f in fields if "editor" in f)
    taken = {}
    for f in fields:
        key = f["key"]
        only_keys(f, "variant key offset stride count encoding min max decimals unit editor demo mask points input")
        require(uint(f["offset"]) and uint(f["count"], 255), key)
        require(re.fullmatch("[A-Z][a-zA-Z]+", f["variant"]), key)
        require(re.fullmatch(r"(flow|sensor\{\}|fan\{\}(\.curve\{\})?)\.[a-z-]+", key), key)
        fan = key.startswith("fan")
        count = device["fans"] if fan else device["temperature_sensors"] if key.startswith("sensor") else 1
        points = device["curve_points"] if ".curve{}" in key else 1
        require(f["count"] == count and f.get("points", 1) == points, key)
        require(("points" in f) == (".curve{}" in key), key)
        require(uint(count, 255) and uint(points, 255), key)
        require((f["stride"] == 0 if count == 1 else uint(f["stride"])), key)
        encoding = f["encoding"]
        require(encoding in TYPES, f"{key}: unknown encoding")
        require(("mask" in f) == (encoding == "bit"), key)
        if "points" in f:
            require(encoding.endswith("be"), key)
        _, low, high = TYPES[encoding]
        if f["variant"] in ("Mode", "Source"):
            require(fan and encoding == ("u8" if f["variant"] == "Mode" else "u16be"), key)
            require(not {"min", "max", "demo", "decimals", "unit"} & f.keys(), key)
        else:
            require(type(f["min"]) is int and type(f["max"]) is int, key)
            require(low <= f["min"] <= f["max"] <= high, key)
            if encoding == "bit":
                require(fan and (low, high) == (f["min"], f["max"]), key)
            require(f["decimals"] in (0, 1, 2) and isinstance(f["unit"], str), key)
            if "demo" in f:
                require(type(f["demo"]) is int and args(f) in ("", "(fan)"), key)
                require(f["min"] <= f["demo"] <= f["max"], key)
        if "editor" in f:
            require(fan and points == 1 and re.fullmatch("[a-z_]+", f["editor"]), key)
        if "input" in f:
            opts = f["input"]
            only_keys(opts, "min max step decimals")
            require("editor" in f and "min" in f and encoding == "u16be", key)
            require(all(type(v) is int for v in opts.values()), key)
            require(f["min"] <= opts.get("min", f["min"]) < opts.get("max", f["max"]) <= f["max"], key)
            require(0 <= opts.get("decimals", f["decimals"]) <= f["decimals"], key)
            require(uint(opts.get("step", 1)), key)
            require(f["unit"] in ("", "s", "K", "%"), key)
            if device["model"] == "quadro":
                require(opts.keys() <= {"max"} and f["min"] == 0, key)
        mask = f["mask"] if encoding == "bit" else 255
        require(uint(mask, 255) and (encoding != "bit" or mask.bit_count() == 1), key)
        width = 2 if encoding.endswith("be") else 1
        for index in range(count):
            offset = f["offset"] + f["stride"] * index
            for pos in range(offset, offset + points * width):
                require(6 <= pos < device["settings"]["length"] - 2, f"{key} outside payload")
                require(not taken.get(pos, 0) & mask, f"{key} overlaps byte {pos}")
                taken[pos] = taken.get(pos, 0) | mask
    bits = [f for f in fields if f["encoding"] == "bit"]
    require(len({(f["offset"], f["stride"]) for f in bits}) == 1, "setup byte")
    require(device["settings"]["structure"] == device["names"].get("structure", device["settings"]["structure"]), "names structure")


def read_devices():
    devices = []
    for path in sorted((PROTO / "definitions").glob("*.json")):
        try:
            d = json.loads(path.read_text(), object_pairs_hook=object_from_pairs)
            only_keys(d, "model name kind full product_id tested reported status settings names save backup "
                         "override_from usb_fix fans temperature_sensors software_sensors curve_points fields")
            require(path.stem == d["model"] and re.fullmatch("[a-z][a-z_0-9]+", path.stem), "model")
            require(uint(d["product_id"]) and isinstance(d["name"], str) and d["name"], "identity")
            require(d["kind"] in ("fan_controller", "cooling_system", "flow_sensor", "rgb_controller",
                                  "pump", "display", "leak_protection", "power_monitor", "fill_level_sensor"),
                    "device kind")
            require(type(d.get("full", False)) is bool, "support")
            require(("tested" in d) == ("reported" in d), "firmware lists")
            for threshold in ("override_from", "usb_fix"):
                if threshold in d:
                    require(uint(d[threshold]), threshold)
            versions = d.get("tested", []) + d.get("reported", [])
            unique(versions)
            require(all(uint(v) for v in versions), "firmware")
            for report in ("status", "settings", "names"):
                if report not in d:
                    continue
                r = d[report]
                only_keys(r, "id length lengths min_length firmware_offset checksum structure")
                require(uint(r["id"], 255), report)
                lengths = r.get("lengths", [r.get("length", r.get("min_length"))])
                require(isinstance(lengths, list) and lengths and all(uint(n) for n in lengths), report)
                unique(lengths)
                if "length" in r:
                    require(r["length"] == max(lengths), report)
                if "firmware_offset" in r:
                    size = r.get("min_length", min(lengths))
                    require(report == "status" and uint(r["firmware_offset"], size - 2), report)
                if "min_length" in r:
                    require(uint(r["min_length"], min(lengths)), report)
                if report != "status" and d["model"] not in ("aquaero", "aquastream_xt"):
                    require(r["checksum"] == "crc16-usb", report)
            if "save" in d:
                if d["model"] == "aquastream_xt":
                    require(d["save"] == "feature-02-05" and d["settings"]["checksum"] == "none", "save")
                else:
                    require(d["save"] in ("feature-02", "output-02") and d["settings"]["checksum"] == "crc16-usb", "save")
            if "fields" in d:
                validate_controller(d)
            devices.append(d)
        except (ValueError, KeyError, TypeError) as error:
            raise ValueError(f"{path.name}: {error}") from error
    unique(d["product_id"] for d in devices)
    for key in ("temperature_sensors", "software_sensors", "curve_points"):
        require(len({d[key] for d in devices if "fields" in d}) == 1, key)
    return sorted(devices, key=lambda d: d["product_id"])


def quoted(s):
    return json.dumps(s, ensure_ascii=False)


def registry(devices):
    lines = [f"pub const KNOWN: [Known; {len(devices)}] = ["]
    for d in devices:
        model = "catalogue::" + d["model"]
        support = "Full" if d.get("full") else "Recognised"
        lines.extend(["    Known {", f"        product_id: {model}::USB_PRODUCT_ID,",
                      f"        name: {model}::NAME,", f'        kind: {d["kind"].upper()},',
                      f"        support: Support::{support},", "        reports: Reports {"])
        for key in ("status", "settings", "names", "save"):
            field = "SAVE_KIND" if key == "save" else key.upper() + "_REPORT_ID"
            value = f"Some({model}::{field})" if key in d else "None"
            lines.append(f"            {key}: {value},")
        lines.extend(["        },", "    },"])
    return "\n".join([*lines, "];", ""])


def catalogue(devices):
    lines = []
    for d in devices:
        lines.extend([f'pub mod {d["model"]} {{',
                      f'    pub const USB_PRODUCT_ID: u16 = 0x{d["product_id"]:04x};',
                      f'    pub const NAME: &str = {quoted(d["name"])};'])
        if "tested" in d:
            lines.extend(["    pub const FIRMWARE: crate::versions::Known = crate::versions::Known {",
                          f'        tested: &{d["tested"]},',
                          f'        reported: &{d["reported"]},', "    };"])
        for name in ("status", "settings", "names"):
            if name not in d:
                continue
            r = d[name]
            prefix = name.upper() + "_REPORT"
            lines.append(f'    pub const {prefix}_ID: u8 = {r["id"]};')
            for key, suffix in (("length", "LEN"), ("min_length", "MIN_LEN")):
                if key in r:
                    lines.append(f"    pub const {prefix}_{suffix}: usize = {r[key]};")
            if "lengths" in r:
                sizes = r["lengths"]
                lines.append(f"    pub const {prefix}_LENS: [usize; {len(sizes)}] = {sizes};")
            if "firmware_offset" in r:
                lines.append(f'    pub const STATUS_FIRMWARE_OFFSET: usize = {r["firmware_offset"]};')
        if "fields" in d:
            lines.append(f'    pub const BACKUP_FORMAT: &str = {quoted(d["backup"])};')
            lines.append(f'    pub const STRUCTURE_VERSION: u16 = {d["settings"]["structure"]};')
            lines.append(f'    pub const FANS: usize = {d["fans"]};')
        for key in ("override_from", "usb_fix"):
            if key in d:
                lines.append(f"    pub const {key.upper()}: u16 = {d[key]};")
        if "save" in d:
            kind = d["save"].split("-")[0].capitalize()
            lines.append(f"    pub const SAVE_KIND: crate::hid_descriptor::ReportKind = crate::hid_descriptor::ReportKind::{kind};")
            if d["save"] == "feature-02-05":
                lines.append("    pub const SECONDARY_REPORT: [u8; 4] = [2, 5, 0, 0];")
            else:
                lines.append("    pub const SAVE_REPORT: [u8; 11] = [2, 0, 0, 0, 2, 0, 0, 0, 0, 0x34, 0xc6];")
        lines.append("}")
    controller = next(d for d in devices if "fields" in d)
    for key in ("temperature_sensors", "software_sensors", "curve_points"):
        lines.append(f"pub const {key.upper()}: usize = {controller[key]};")
    return "\n".join(lines) + "\n"


def args(f):
    if "points" in f:
        return "(fan, point)"
    if f["key"].startswith("fan"):
        return "(fan)"
    if f["key"].startswith("sensor"):
        return "(sensor)"
    return ""


def layout(f):
    offset = str(f["offset"])
    if f["stride"]:
        index = "fan" if "fan" in args(f) else "sensor"
        offset += f' + {f["stride"]} * {index}.index()'
    if "points" in f:
        offset += " + 2 * point.index()"
    if f["encoding"] == "bit":
        return f'Layout::Bit8 {{ offset: setup(fan), mask: {f["mask"]} }}'
    return f'Layout::{TYPES[f["encoding"]][0]}({offset})'


def kind(f):
    if f["encoding"] == "bit":
        return "Kind::Switch"
    if f["variant"] in ("Mode", "Source"):
        return "Kind::" + f["variant"]
    return (f'Kind::Number {{ decimals: {f["decimals"]}, unit: {quoted(f["unit"])}, '
            f'min: {f["min"]}, max: {f["max"]} }}')


def parse_arm(f):
    parts = []
    values = []
    for item in f["key"].split("."):
        if item.endswith("{}"):
            index = item[:-2]
            rust = {"sensor": "TemperatureSensor", "fan": "Fan", "curve": "CurvePoint"}[index]
            parts.append(index)
            values.append(f'{rust}::from_number(numbered({index}, "{index}")?)?')
        else:
            parts.append(quoted(item))
    suffix = "(" + ", ".join(values) + ")" if values else ""
    return f'            [{", ".join(parts)}] => Some(Self::{f["variant"]}{suffix}),'


def controller(d):
    fields = d["fields"]
    bits = [f for f in fields if f["encoding"] == "bit"]
    first = bits[0]
    lines = [f'pub(super) const KNOWN_SETUP_BITS: u8 = {sum(f["mask"] for f in bits)};',
             "pub(super) fn setup(fan: Fan) -> usize {",
             f'    {first["offset"]} + {first["stride"]} * fan.index()', "}", "",
             "macro_rules! controller_fields {",
             "    (layout { $($layout:tt)* } kind { $($kind:tt)* } display($out:ident) { $($display:tt)* }) => {",
             "        impl Setting {"]
    for name, fn, access, ty in [("layout", layout, "pub(crate)", "Layout"), ("kind", kind, "pub", "Kind")]:
        lines.extend([f"            {access} fn {name}(self) -> {ty} {{", "                match self {"])
        for f in fields:
            suffix = "(..)" if name == "kind" and args(f) else args(f)
            lines.append(f'                    Self::{f["variant"]}{suffix} => {fn(f)},')
        lines.extend(["                    $($" + name + ")*", "                }", "            }"])
    lines.extend(["        }", "        impl fmt::Display for Setting {",
                  "            fn fmt(&self, $out: &mut fmt::Formatter<'_>) -> fmt::Result {",
                  "                match *self {"])
    for f in fields:
        key = quoted(f["key"])
        suffix = args(f)
        if suffix:
            values = ", ".join(v + ".number()" for v in suffix[1:-1].split(", "))
            expr = f"write!($out, {key}, {values})"
        else:
            expr = f"$out.write_str({key})"
        lines.append(f'                    Self::{f["variant"]}{suffix} => {expr},')
    lines.extend(["                    $($display)*", "                }", "            }",
                  "        }", "    };", "}", "", "impl Setting {",
                  "    fn controller_key(parts: &[&str]) -> Option<Self> {",
                  "        match parts {", *map(parse_arm, fields), "            _ => None,",
                  "        }", "    }", "", "    fn controller_fields() -> Vec<Self> {",
                  "        let mut fields = Vec::new();"])
    for (arg, _), group in groupby(fields, lambda f: (args(f).split(",")[0].rstrip(")"), f["stride"])):
        indent = "        "
        if arg:
            index = arg[1:]
            rust = "Fan" if index == "fan" else "TemperatureSensor"
            lines.append(f"{indent}for {index} in {rust}::all() {{")
            indent += "    "
        for f in group:
            variant = "Self::" + f["variant"] + args(f)
            if "points" in f:
                lines.append(f"{indent}fields.extend(CurvePoint::all().map(|point| {variant}));")
            else:
                lines.append(f"{indent}fields.push({variant});")
        if arg:
            lines.append("        }")
    lines.extend(["        fields", "    }", "",
                  "    pub fn controller_output(self) -> Option<Fan> {", "        match self {"])
    for f in fields:
        if "fan" in args(f):
            pattern = args(f).replace("point", "_")
            lines.append(f'            Self::{f["variant"]}{pattern} => Some(fan),')
    lines.extend(["            _ => None,", "        }", "    }", "",
                  "    pub fn demo_defaults() -> Vec<(Self, i32)> {",
                  "        let mut defaults = Vec::new();"])
    for f in fields:
        if not args(f) and "demo" in f:
            lines.append(f'        defaults.push((Self::{f["variant"]}, {f["demo"]}));')
    lines.append("        for fan in Fan::all() {")
    for f in fields:
        if "demo" in f and args(f):
            lines.append(f'            defaults.push((Self::{f["variant"]}(fan), {f["demo"]}));')
    lines.extend(["        }", "        defaults", "    }", "}"])
    return "\n".join(lines) + "\n"


def editors(controllers):
    lines = [
        "export struct InputSpec {",
        "    key: string, unit: string, low: int, high: int,",
        "    scale: int, decimals: int, step: int,",
        "}", "", "export global Editors {",
    ]
    for d in controllers:
        for f in d["fields"]:
            if "input" not in f:
                continue
            name = d["model"] + "-" + f["editor"].replace("_", "-")
            key = f["key"].removeprefix("fan{}.")
            opts = f["input"]
            scale = 10 ** f["decimals"]
            low, high = opts.get("min", f["min"]), opts.get("max", f["max"])
            lines.extend([
                f'    out property <InputSpec> {name}: {{',
                f'        key: "{key}", unit: "{f["unit"]}", low: {low}, high: {high},',
                f'        scale: {scale}, decimals: {opts.get("decimals", f["decimals"])}, step: {opts.get("step", scale)},',
                '    };',
            ])
    return "\n".join(lines + ["}", ""])


def bindings(controllers):
    lines = ["use super::FanConfig;", ""]
    for d in controllers:
        model = d["model"]
        lines += [f"use coldplate_proto::{model};",
                  f"pub(super) fn {model}(settings: &{model}::Settings, fan: {model}::Fan) -> FanConfig {{",
                  f"    use {model}::Setting;", "    FanConfig {"]
        for f in d["fields"]:
            if "editor" in f:
                expr = f'settings.get(Setting::{f["variant"]}(fan))'
                if f["encoding"] == "bit":
                    expr += " != 0"
                if model == "octo" and f["variant"] == "Mode":
                    expr = "i32::from(settings.mode(fan))"
                lines.append(f'        {f["editor"]}: {expr},')
        lines.extend(["        ..Default::default()", "    }", "}", ""])
    return "\n".join(lines)


def reference(devices):
    lines = ["# Device definitions", "", "Run `python3 tools/regenerate.py` to rebuild this page.",
             "The source is in [definitions](../../crates/coldplate-proto/definitions).",
             "A dash means the definition has no entry. It grants no write access.",
             "[Recording coverage](https://github.com/sknowledge1/virtual_devices/blob/main/docs/coverage.md)",
             "lists the firmware of each recorded model.", "",
             "| Device | USB product | Status | Settings | Names | Save |",
             "|---|---|---|---|---|---|"]
    for d in devices:
        values = [d["name"], f'`{d["product_id"]:04x}`']
        for key in ("status", "settings", "names"):
            if key not in d:
                values.append("—")
                continue
            r = d[key]
            sizes = "/".join(map(str, r.get("lengths", [r.get("length", "")])))
            if "min_length" in r:
                sizes = (sizes + " " if sizes else "") + f'(min {r["min_length"]})'
            values.append(f'{r["id"]} · {sizes}')
        values.append(d.get("save", "—"))
        lines.append("| " + " | ".join(values) + " |")
    lines.extend(["", "Report cells give the decimal ID and byte count, including the ID.",
                  "Use `--check` to detect overlapping fields and stale generated files.", "",
                  "For OCTO and QUADRO, each field names its Rust variant and settings key.",
                  "The optional `editor` selects a fan control in the window.",
                  "An `input` generates a number editor. It can set a narrower range,",
                  "a step size or fewer decimal places. The report scale stays the same.",
                  "The optional `demo` gives its starting value in the simulation.",
                  "Source selection, follower rules, recovery and pump protection stay in Rust.", "",
                  "The limits below use raw values. Divide by ten for each decimal place.",
                  "Offsets start at the report ID. Steps are bytes per input or output.",
                  "Keys count from one. Each curve point takes another two bytes.",
                  "The [OCTO](octo-protocol.md) and [QUADRO](quadro-protocol.md) guides cover modes and sources."])
    for d in devices:
        if "fields" not in d:
            continue
        lines.extend(["", f'## {d["name"]}', "",
                      f'{d["fans"]} fans, {d["temperature_sensors"]} temperature inputs and {d["software_sensors"]} software sensors.',
                      f'Settings use structure {d["settings"]["structure"]} and CRC-16/USB.',
                      "", "| Key | Byte | Step | Type | Limits | Places | Unit |",
                      "|---|---:|---:|---|---|---:|---|"])
        for f in d["fields"]:
            enc = f["encoding"] + (" " + str(f["mask"]) if "mask" in f else "")
            limits = f'{f["min"]}…{f["max"]}' if "min" in f else f["variant"]
            lines.append(f'| `{f["key"]}` | {f["offset"]} | {f["stride"]} | {enc} | {limits} | {f.get("decimals", "—")} | {f.get("unit") or "—"} |')
        overrides = [f for f in d["fields"] if f.get("input")]
        if overrides:
            lines.extend(["", "These number editors override the defaults. Limits and increments use raw values.", "",
                          "| Key | Limits | Increment | Display places |", "|---|---|---:|---:|"])
            for f in overrides:
                opts = f["input"]
                limits = f'{opts.get("min", f["min"])}…{opts.get("max", f["max"])}'
                step = opts.get("step", 10 ** f["decimals"])
                lines.append(f'| `{f["key"]}` | {limits} | {step} | {opts.get("decimals", f["decimals"])} |')
    return "\n".join(lines) + "\n"


def test_validation(devices):
    for d in devices:
        if "fields" not in d:
            continue
        fields = {f["variant"]: f for f in d["fields"]}
        flow = fields["FlowPulsesPerLitre"]
        other = fields["FlowCorrection"]
        curve = fields["CurvePower"]
        for field, change in [
            (fields["FactorP"], {"input": {"max": 70000}}),
            (fields["Hysteresis"], {"input": {"step": 0}}),
            (flow, {"min": -1}),
            (flow, {"offset": 1}),
            (flow, {"offset": d["settings"]["length"] - 2}),
            (flow, {"offset": other["offset"]}),
            (flow, {"key": other["key"]}),
            (flow, {"demo": flow["max"] + 1}),
            (flow, {"unsupported": "u16be"}),
            (curve, {"count": d["fans"] + 1}),
            (curve, {"points": d["curve_points"] + 1}),
            (curve, {"stride": 1}),
        ]:
            altered = [f | change if f is field else f for f in d["fields"]]
            try:
                validate_controller(d | {"fields": altered})
            except ValueError:
                continue
            raise ValueError(f'{d["model"]}: accepted invalid field {change}')


def tested():
    root = ROOT / "docs/devices/support"
    devices, checks = [], []
    for path in sorted(root.glob("*.json")):
        item = json.loads(path.read_text(), object_pairs_hook=object_from_pairs)
        only_keys(item, "device order coverage hardware complete checks" if path.stem != "shared" else "checks")
        if path.stem != "shared":
            versions = item["hardware"]
            require(isinstance(versions, list) and all(uint(v) for v in versions), path)
            unique(versions)
            require(uint(item["order"]) and item["coverage"] in ("No", "In progress", "Yes"), path)
            require(type(item.get("complete", False)) is bool, path)
            require(not item.get("complete") or (versions and item["coverage"] == "Yes"), path)
            devices.append(item)
        for check in item.get("checks", []):
            only_keys(check, "part result")
            checks.append((check["part"], check["result"]))
    unique(item["device"] for item in devices)
    unique(item["order"] for item in devices)
    unique(part for part, _ in checks)
    require(devices and checks, "missing support evidence")
    rows = []
    for item in sorted(devices, key=lambda row: row["order"]):
        result = "No"
        if item["hardware"]:
            result = "Yes" if item.get("complete") else "In progress"
            result += " (" + ", ".join(map(str, item["hardware"])) + ")"
        rows.append((item["device"], item["coverage"], result))

    def table(records):
        for row in records:
            require(all(isinstance(cell, str) and cell.strip() and "|" not in cell
                        and "\n" not in cell for cell in row), row)
        return "\n".join("| " + " | ".join(row) + " |" for row in records)

    return (root / "tested.md.in").read_text().format(support=table(rows), checks=table(checks))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    devices = read_devices()
    if args.check:
        test_validation(devices)
    controllers = [d for d in devices if "fields" in d]
    outputs = {ROOT / "TESTED.md": tested(),
               OUTPUT / "catalogue.rs": catalogue(devices), OUTPUT / "registry.rs": registry(devices),
               UI: bindings(controllers),
               EDITORS: editors(controllers), REFERENCE: reference(devices)}
    for d in controllers:
        outputs[OUTPUT / (d["model"] + ".rs")] = controller(d)
    failed = False
    for path in sorted(set(OUTPUT.glob("*.rs")) - outputs.keys()):
        print(f"Remove obsolete output {path.relative_to(ROOT)}", file=sys.stderr)
        failed = True
    for path, content in outputs.items():
        if path.is_file() and path.read_text() == content:
            continue
        if args.check:
            print(f"{path.relative_to(ROOT)} is stale. Run python3 tools/regenerate.py", file=sys.stderr)
            failed = True
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content)
    return int(failed)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except ValueError as error:
        sys.exit(str(error))
