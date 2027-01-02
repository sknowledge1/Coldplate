import importlib.util
import json
import re
import runpy
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest.mock import MagicMock, Mock, patch

import demo
import fuzz
import proof
import translations


class Demo(unittest.TestCase):
    def test_cancel_must_preserve_the_selection(self):
        win = Mock()
        win.wait.return_value.states = []
        with self.assertRaisesRegex(AssertionError, "Sensor 2"):
            demo.curve(win, "en")


class Files(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)


class Translations(Files):
    def setUp(self):
        super().setUp()
        self.po = "lang/de/LC_MESSAGES/coldplate-ui.po"
        self.page = "crates/coldplate-ui/ui/automation/example.slint"
        self.write(translations.EXTRACT, (proof.ROOT / translations.EXTRACT).read_text())
        self.write("crates/coldplate-engine/src/web/page.js", "")
        self.write(self.page, '@tr("Warning {0}!")')
        self.write("lang/LINGUAS", "de\n")
        self.write(translations.DESKTOP, "Comment=Fans\nComment[de]=Lüfter\nExec=coldplate\n")
        self.write(translations.STORE, '<component><description><p>Fan</p><p xml:lang="de">Lüfter</p>'
                   '</description><url>https://example.org</url></component>')
        self.original = ('msgid ""\nmsgstr ""\n"Language: de\\n"\n"Plural-Forms: nplurals=2; plural=n!=1;\\n"\n'
                         '\n#: ' + self.page + '\nmsgid "Warning {0}!"\nmsgstr "Alarm {0}!"\n')
        self.write(self.po, self.original)
        self.git("init", "-q")
        self.base = self.commit()

    def git(self, *args):
        return translations.git(self.root, "-c", "core.hooksPath=/dev/null", "-c", "user.name=Fixture",
                                "-c", "user.email=test@example.invalid", *args).strip()

    def commit(self, message="Fixture"):
        self.git("add", ".")
        self.git("commit", "--no-gpg-sign", "-qm", message)
        return self.git("rev-parse", "HEAD")

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def plan(self):
        return translations.inspect(self.root, self.base)

    def test_correction_and_metadata(self):
        self.write(self.po, self.original.replace("Alarm", "Warnung"))
        translations.check(self.root, self.plan())
        self.assertIn("--complete", list(translations.commands(self.plan(), self.base))[-1])
        for name in (translations.STORE, translations.DESKTOP):
            self.write(name, (self.root / name).read_text().replace("Lüfter", "Ventilator"))
        commands = list(translations.commands(self.plan(), self.base))
        self.assertEqual([command[1] for command in commands[-2:]], ["desktop-file-validate", "appstreamcli"])
        self.write(self.po, self.original)
        self.assertEqual(list(translations.commands(self.plan(), self.base)), commands[-2:])

    def test_mixed_or_structural_change(self):
        for name, old, new in [(translations.DESKTOP, "Exec=coldplate", "Exec=other"),
                               (translations.STORE, ".org", ".net"), (translations.STORE, "Fan", "Pump"),
                               (self.po, "n!=1", "n>1"), (self.po, "automation/", "moved/"),
                               (translations.EXTRACT, "import re", "import re  "), (self.page, "Warning", "Stop")]:
            with self.subTest(name=name, new=new):
                self.write(self.po, self.original.replace("Alarm", "Warnung"))
                before = (self.root / name).read_text()
                self.write(name, before.replace(old, new))
                self.assertIsNone(translations.focus(self.root, self.base))
                self.write(name, before)

    def test_store_command_can_wrap_but_cannot_change(self):
        command = "flatpak run --command=coldplatectl io.github.sknowledge1.Coldplate telemetry off"
        store = (self.root / translations.STORE).read_text().replace("Lüfter", "Befehl: " + command)
        wrapped = store.replace("Befehl:", "Aufruf:").replace(" telemetry", "\n telemetry")
        self.assertEqual(translations.metadata(translations.STORE, store, wrapped, ["de"]), ["de"])
        with self.assertRaises(ValueError):
            translations.metadata(translations.STORE, store, wrapped.replace("off", "on"), ["de"])

    def test_optional_output_count_keeps_the_fallback_value(self):
        api = runpy.run_path(str(self.root / translations.EXTRACT))
        key = ("", "Output {0} falls back to {1}.")
        found = {key: dict(many="Outputs {0} fall back to {1}.", files={self.page}, notes=["{n} outputs"])}
        text = self.original.split("\n\n")[0] + '\n\nmsgid "' + key[1] + '"\nmsgid_plural "' + found[key]["many"] + '"\n'
        text += 'msgstr[0] "Ausgang {0}: {1}."\nmsgstr[1] "Ausgänge {0}: {1}."\n'
        old = api["render"](found, api["Catalogue"].read("de", text))
        for form, bad in [("{n} Ausgänge {0}: {1}.", False), ("{n} Ausgänge {0}.", True),
                          ("Ausgänge {0}: {1} {1}.", True)]:
            new = old.replace("Ausgänge {0}: {1}.", form)
            self.assertEqual(bool(translations.catalogue(api, found, "de", old, new)["wrong"]), bad)

    def test_new_gap_or_lost_placeholder_blocks(self):
        for replacement in ("Warnung!", ""):
            self.write(self.po, self.original.replace("Alarm {0}!", replacement))
            with self.assertRaises(ValueError):
                translations.check(self.root, self.plan())

    def test_correction_can_leave_a_later_gap_but_not_fill_it_before_its_cutoff(self):
        cutoff = self.base
        self.write(self.page, '@tr("Warning {0}!")\n@tr("Water")')
        self.base = self.commit()
        self.write(self.po, self.original.replace("Alarm", "Warnung"))
        self.commit("Translation-Cutoff: " + cutoff)
        plan = self.plan()
        self.assertNotIn("--complete", list(translations.commands(plan, self.base))[-1])
        translations.check(self.root, plan, self.base)
        self.write(self.po, (self.root / self.po).read_text() + '\n#: ' + self.page + '\nmsgid "Water"\nmsgstr "Wasser"\n')
        with self.assertRaisesRegex(ValueError, "preserve later"):
            translations.check(self.root, self.plan(), self.base)


class Checks(Files):
    def test_success_failure_interruption(self):
        calls = []

        def check(status):
            calls.append(status)
            return status

        def run(status, fresh=False):
            return proof.cached(self.root, ["run"], lambda: "hash", lambda: check(status), fresh)

        self.assertEqual(run(0), 0)
        self.assertEqual(run(3), 0)
        self.assertEqual(run(3, True), 3)
        self.assertEqual(run(0), 0)
        with self.assertRaises(KeyboardInterrupt):
            proof.cached(self.root, ["run"], lambda: "hash", lambda: self.interrupt(), True)
        self.assertEqual(run(0), 0)
        self.assertEqual(calls, [0, 3, 0, 0])
        stats = proof.metrics(self.root)
        self.assertEqual((stats["failures"], stats["unfinished"], stats["reused"]), (1, 1, 1))

    def interrupt(self):
        raise KeyboardInterrupt

    def test_mutation(self):
        changing = iter(["one", "one", "two"])
        with self.assertRaises(RuntimeError):
            proof.cached(self.root, ["test"], lambda: next(changing), lambda: 0)

    def test_source_closure(self):
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        crates = {name: "crates/" + name for name in ("shared", "window", "service")}
        uses = {"shared": set(), "window": {"shared"}, "service": {"shared"}}
        for folder in crates.values():
            (self.root / folder).mkdir(parents=True)
            (self.root / folder / "file").write_text("original")
        command = ["tools/dev", "cargo", "test", "-p", "window"]
        with patch.object(proof, "ROOT", self.root):
            first = proof.key(command, crates, uses, "machine")
            (self.root / "crates/service/file").write_text("unrelated")
            self.assertEqual(first, proof.key(command, crates, uses, "machine"))
            self.assertNotEqual(first, proof.key(command, crates, uses, "updated"))
            self.assertNotEqual(first, proof.key([*command, "--features", "bench"], crates, uses, "machine"))
            (self.root / "crates/shared/file").write_text("related")
            self.assertNotEqual(first, proof.key(command, crates, uses, "machine"))

    def test_service_tests_notice_window_files_they_read(self):
        folders, uses = runpy.run_path(str(proof.ROOT / "tools/check-changed.py"))["crates"]()
        command = ["tools/dev", "cargo", "test", "-p", "coldplate-engine"]
        read = set(proof.sources(proof.ROOT, command, folders, uses))
        window = {name for name in read if name.startswith("crates/coldplate-ui/")}
        self.assertEqual(window, {"crates/coldplate-ui/" + name for name in
                                  ("Cargo.toml", "src/firmware.rs", "ui/icons.slint")})

    def test_affected_parsers(self):
        self.assertEqual(fuzz.affected(["docs/example.md"]), (set(), set()))

        def seconds(*files):
            selected, critical = fuzz.affected(files)
            return {target: fuzz.budget("pr", target, critical) for target in selected}

        shared = {"reports": 240, "backup": 240, "page": 60}
        drawing = "crates/coldplate-ui/src/pages/model.rs"
        self.assertEqual(seconds(drawing), {"page": 240})
        self.assertEqual(seconds("fuzz/fuzz_targets/backup.rs"), {"backup": 60})
        for path in ("fuzz/Cargo.lock", "Cargo.lock", "Cargo.toml", "rust-toolchain.toml"):
            self.assertEqual(seconds(path), dict.fromkeys(shared, 60), path)
        changed = runpy.run_path(str(fuzz.ROOT / "tools/check-changed.py"))
        folders, uses = changed["crates"]()
        covered = {folders[name] for name in changed["fuzz_reaches"](uses)}
        self.assertLessEqual({f"crates/coldplate-{name}" for name in ("proto", "ipc", "i18n")}, covered)
        for folder in sorted(covered):
            self.assertEqual(seconds(f"{folder}/src/lib.rs"), shared, folder)
            self.assertEqual(seconds(f"{folder}/src/lib.rs", drawing), {**shared, "page": 240}, folder)

    def test_socket_messages_reach_no_parser(self):
        folder = fuzz.ROOT / fuzz.SOCKET
        names = [path.relative_to(fuzz.ROOT).as_posix() for path in folder.rglob("*") if path.is_file()]
        self.assertTrue(names)
        self.assertEqual(fuzz.affected(names), (set(), set()))
        self.assertEqual(fuzz.affected([*names, "crates/coldplate-ipc/build.rs"])[0], set(fuzz.TARGETS))
        # Safety: Whatever else lands in this folder could be read by a parser and needs the random data again.
        for name in names:
            for line in (fuzz.ROOT / name).read_text().splitlines():
                self.assertRegex(line, r"^(pub const [A-Z0-9_]+_SINCE: u32 = \d+;|enum (Request|Event) \{| {4}.*|\}|)$", name)

    def test_a_new_version_reaches_every_place_and_no_history(self):
        tool = runpy.run_path(str(proof.ROOT / "tools/set-version.py"))
        files = tool["planned"]("99.1.2")
        for name, (before, after) in files.items():
            changed = [now for was, now in zip(before.split("\n"), after.split("\n"), strict=True) if was != now]
            self.assertTrue(changed and all("99.1.2" in line for line in changed), name)
            self.assertLessEqual(set(re.findall(rf"(?:Coldplate-|/v){tool['NUMBER']}", after)), {"Coldplate-99.1.2", "/v99.1.2"})
        crates = {tomllib.loads(path.read_text())["package"]["name"] for path in proof.ROOT.glob("crates/*/Cargo.toml")}
        locked = {row["name"]: row["version"] for row in tomllib.loads(files["Cargo.lock"][1])["package"]}
        self.assertEqual({locked[name] for name in crates}, {"99.1.2"})
        self.assertEqual({name for name, version in locked.items() if version == "99.1.2"}, crates)
        old = tomllib.loads(files["Cargo.toml"][0])["workspace"]["package"]["version"]
        history = f"An upgrade from {old} or earlier. Since {old}, the pump of {old} differs."
        place = tool["PLACES"]["docs/01_user-guide.md"].replace("{old}", re.escape(old))
        self.assertIsNone(re.search(place, history))
        for wrong in (old, "1.2", "next"):
            with self.assertRaises(SystemExit):
                tool["planned"](wrong)

    def test_saved_failures_run_first(self):
        saved = self.root / "fuzz/backup/failures/crash"
        saved.parent.mkdir(parents=True)
        saved.write_bytes(b"trigger")
        with patch.object(proof, "key", return_value="stable"), patch.object(
            subprocess, "run", return_value=Mock(returncode=0)
        ) as run:
            self.assertEqual(fuzz.campaign("backup", 15, self.root, "machine", False), 0)
        first, last = (call.args[0] for call in run.call_args_list)
        self.assertEqual(first[-3:], [str(saved), "--", "-runs=1"])
        self.assertEqual(last[-1], "-max_total_time=15")


@unittest.skipUnless(importlib.util.find_spec("PIL"), "Install Pillow to check snapshots")
class Screens(Files):
    def setUp(self):
        super().setUp()
        from PIL import Image
        self.base = self.root / "base"
        self.out = self.root / "review"
        self.new = self.root / "new"
        self.base.mkdir()
        self.new.mkdir()
        self.image = Image.new("RGB", (90, 60), "white")
        self.image.putpixel((1, 1), (0, 0, 0))
        for theme in ("light", "dark"):
            for folder in (self.new, self.base):
                self.image.putpixel((1, 1), (5 if theme == "dark" else 0, 0, 0))
                self.image.save(folder / f"page-{theme}.png")

    def test_capture(self):
        import visual
        rows = [["frame", "Coldplate", 0, 0, 1400, 920], ["list item", "LEAKSHIELD", 39, 20, 55, 22],
                ["label", "QUADRO · Fans", 347, 0, 820, 39]]
        self.assertTrue(visual.ready(rows, "QUADRO"))
        self.assertFalse(visual.ready(rows, "D5 NEXT"))
        rows.append(["label", "Waiting for the Coldplate service.", 2, 1, 2, 4])
        self.assertFalse(visual.ready(rows))
        rows[-1][1] = "Die Einstellungen des QUADRO werden gelesen …"
        self.assertFalse(visual.ready(rows, "QUADRO"))
        self.image.save(self.new / "page-light.png")
        self.assertEqual(len(visual.review(self.base, self.new, self.out, ["page"])), 2)
        with self.assertRaises(ValueError):
            visual.review(self.base, self.new, self.base, ["page"])

    def capture_sensors(self, trees):
        import visual
        from PIL import Image
        path = self.new / "sensors-light.png"
        frame = Image.new("RGB", (1400, 920), "white")
        frame.paste("black", (350, 60, 600, 120))
        atspi = Mock()
        atspi.read_tree.side_effect = [
            [Mock(key=row, role=row[0], visible_in=Mock(return_value=row[0] != "error")) for row in rows]
            for rows in trees
        ]
        def draw(xdisplay):
            frame.putpixel((475, 654), (atspi.read_tree.call_count, 0, 0))
            return frame

        with (patch.object(visual.subprocess, "Popen") as run,
              patch.object(visual.ImageGrab, "grab", side_effect=draw),
              patch.object(visual, "time") as clock):
            run.return_value.poll.return_value = None
            clock.monotonic.side_effect = range(100)
            visual.snapshot(Path("coldplate"), path, [], MagicMock(), atspi)
        with Image.open(path) as picture:
            self.assertEqual(picture.getpixel((475, 654))[0], len(trees))
        return visual.load(path.with_suffix(".json"))

    def test_sensors_settle_before_capture(self):
        sidebar = [["frame", "Coldplate", 0, 0, 1400, 920], ["list item", "LEAKSHIELD", 39, 20, 55, 22]]
        sensors = [*sidebar, ["entry", "Name", 534, 469, 264, 27], ["slider", "Offset", 658, 511, 711, 22]]
        partial = [*sidebar, ["error", "unavailable"]]
        self.assertEqual(self.capture_sensors([sidebar, sidebar, partial, sensors, sensors, sensors]), sensors)
        self.assertEqual(self.capture_sensors([sidebar] * 3), sidebar)
        readings = [[*sensors, ["label", value, 581, 413, 69, 28]] for value in ("33.7", "33.8", "33.9")]
        self.assertEqual(self.capture_sensors(readings), readings[-1])

    def test_unsettled_window_fails(self):
        sidebar = [["frame", "Coldplate", 0, 0, 1400, 920], ["list item", "LEAKSHIELD", 39, 20, 55, 22]]
        trees = [[*sidebar, ["entry", "Name", x, 469, 264, 27]] for x in range(400, 460)]
        with self.assertRaisesRegex(RuntimeError, "did not finish loading"):
            self.capture_sensors(trees)
        for suffix in ("png", "json"):
            self.assertFalse((self.new / f"sensors-light.{suffix}").exists())

    def test_pixels(self):
        import visual
        self.assertFalse(visual.review(self.base, self.new, self.out, ["page"]))
        self.image.putpixel((60, 40), (255, 0, 0))
        self.image.save(self.new / "page-dark.png")
        self.assertEqual(visual.review(self.base, self.new, self.out, ["page"]), ["page-dark"])
        self.assertTrue((self.out / "page-dark.png").exists())

    def test_incomplete_reference_with_unchanged_pixels(self):
        import visual
        controls = [["button", "Read Again", 5, 5, 22, 20], ["combo box", "Data source", 40, 5, 45, 20]]
        path = self.base / "page-light.png"
        path.with_suffix(".json").write_text(json.dumps(controls[:1]))
        (self.new / "page-light.json").write_text(json.dumps(controls))
        self.assertEqual(visual.review(self.base, self.new, self.out, ["page"]), ["page-light"])
        result = visual.load(self.out / "review.json")["page-light"]
        self.assertEqual(result["regions"], [])
        self.assertEqual(result["issues"], ["added control ('combo box', 'Data source', 1)"])

    def test_controls(self):
        import visual
        path = self.base / "page-dark.png"
        controls = [["button", "A", 5, 5, 22, 20], ["button", "B", 40, 5, 45, 20]]
        current = [["button", "A", 14, 0, 20, 25], ["button", "C", 25, 15, 70, 25]]
        result = visual.compare(path, path, self.out, controls, current)
        for risk in ("overlap", "outside viewport", "alignment", "missing control"):
            self.assertIn(risk, str(result["issues"]))

    def test_failed_output(self):
        import visual
        self.image.putpixel((60, 40), (255, 0, 0))
        self.image.save(self.new / "page-dark.png")
        with patch("PIL.Image.Image.save", side_effect=OSError("write failed")):
            with self.assertRaisesRegex(OSError, "write failed"):
                visual.review(self.base, self.new, self.out, ["page"])


if __name__ == "__main__":
    unittest.main()
