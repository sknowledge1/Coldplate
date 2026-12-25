import fcntl
import importlib.util
import json
import os
import re
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import MagicMock, Mock, patch

import acceleration
import demo
import fuzz
import lab
import proof
import vram


class Demo(unittest.TestCase):
    def test_repeat_a_window_edit(self):
        win = Mock()
        demo.drive(win, ["click combo box|Source (1)", "key Escape", "shot after", "quit", "click again"])
        label = win.wait.call_args.args[0]
        self.assertTrue(re.fullmatch(label, "Source (1)"))
        self.assertFalse(re.fullmatch(label, "Source 1"))
        where = win.wait.call_args.kwargs["where"]
        self.assertFalse(where(Mock(role="label")))
        self.assertTrue(where(Mock(role="combo box")))
        win.click_node.assert_called_once_with(win.wait.return_value)
        win.key.assert_called_once_with("Escape")
        win.dump.assert_called_once_with("after")

    def test_keep_shots_inside_the_run(self):
        win = Mock()
        with self.assertRaises(ValueError):
            demo.drive(win, ["shot ../run"])
        win.dump.assert_not_called()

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

    def test_protocol(self):
        api = lab.catalogue()
        self.assertEqual(api["Request"]["read-quadro-settings"]["fields"], {"serial": "String", "query": "u32"})
        self.assertIn("allow-low", api["Request"]["apply-quadro-settings"]["fields"])
        self.assertIn("quadro-settings", api["Event"])
        self.assertEqual(lab.compare(b"ab", b"acx")["changes"],
                         [{"offset": 1, "from": 98, "to": 99}, {"offset": 2, "from": None, "to": 120}])

    def test_budgets(self):
        self.assertLessEqual(max(time for tier, time in fuzz.BUDGET.items() if tier != "manual"), 240)
        self.assertEqual(fuzz.affected(["docs/example.md"]), (set(), set()))
        self.assertEqual(fuzz.affected(["crates/coldplate-ui/src/pages/model.rs"]), ({"page"}, {"page"}))
        self.assertIn("request", fuzz.affected(["crates/coldplate-ipc/src/messages/service.rs"])[1])
        self.assertEqual(set(fuzz.TARGETS), fuzz.affected(["crates/coldplate-proto/src/octo.rs"])[1])

    def test_replay_and_persistence(self):
        folder = self.root / "fuzz/request/failures"
        folder.mkdir(parents=True)
        (folder / "crash").write_bytes(b"trigger")
        calls = []
        options = []

        def run(command, **kwargs):
            calls.append(command)
            options.append(kwargs["env"].get("ASAN_OPTIONS"))
            return subprocess.CompletedProcess(command, 0)

        clean = {k: v for k, v in os.environ.items() if k != "ASAN_OPTIONS"}
        with patch.dict(os.environ, clean, clear=True), patch.object(proof, "key", return_value="stable"), patch.object(subprocess, "run", side_effect=run):
            for _ in range(2):
                self.assertEqual(fuzz.campaign("request", 15, self.root, "machine", False), 0)
            self.assertEqual(fuzz.campaign("request", 15, self.root, "machine", True, True), 0)
        self.assertEqual([cmd[-1] for cmd in calls],
                         ["-runs=1", "-max_total_time=15", "-runs=1", "-runs=1", "-max_total_time=15"])
        self.assertEqual(options, ["quarantine_size_mb=32"] * 3 + [None] * 2)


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
        self.assertEqual(len(visual.review(self.base, self.new, self.out, ["page"], backend="cpu")), 2)
        with self.assertRaises(ValueError):
            visual.review(self.base, self.new, self.base, ["page"], backend="cpu")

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
        self.assertFalse(visual.review(self.base, self.new, self.out, ["page"], backend="cpu"))
        self.image.putpixel((60, 40), (255, 0, 0))
        self.image.save(self.new / "page-dark.png")
        self.assertEqual(visual.review(self.base, self.new, self.out, ["page"], backend="cpu"), ["page-dark"])
        self.assertTrue((self.out / "page-dark.png").exists())
        self.assertEqual(len(visual.review(self.base, self.new, self.out, ["page"], True, "cpu")), 2)

    def test_incomplete_reference_with_unchanged_pixels(self):
        import visual
        controls = [["button", "Read Again", 5, 5, 22, 20], ["combo box", "Data source", 40, 5, 45, 20]]
        path = self.base / "page-light.png"
        path.with_suffix(".json").write_text(json.dumps(controls[:1]))
        (self.new / "page-light.json").write_text(json.dumps(controls))
        self.assertEqual(visual.review(self.base, self.new, self.out, ["page"], backend="cpu"), ["page-light"])
        result = visual.load(self.out / "review.json")["page-light"]
        self.assertEqual(result["regions"], [])
        self.assertEqual(result["issues"], ["added control ('combo box', 'Data source', 1)"])

    def test_controls(self):
        import visual
        path = self.base / "page-dark.png"
        controls = [["button", "A", 5, 5, 22, 20], ["button", "B", 40, 5, 45, 20]]
        current = [["button", "A", 14, 0, 20, 25], ["button", "C", 25, 15, 70, 25]]
        label = dict(box=[2, 3, 30, 10], text="label", measured_width=40, measured_height=10)
        result = visual.compare(path, path, self.out, controls, current, [label])
        for risk in ("overlap", "outside viewport", "alignment", "missing control", "clipped text"):
            self.assertIn(risk, str(result["issues"]))
        (self.base / "page-light.expect.json").write_text(json.dumps({"scroll_to": ["last"]}))
        self.assertEqual(visual.review(self.base, self.new, self.out, ["page"], backend="cpu"), ["page-light"])

    def test_label_interior_only(self):
        import visual
        box = [2, 3, 30, 10]
        nodes = [["label", "words", *box]]
        labels = [{"box": box, "text": "words", "measured_width": 27, "measured_height": 9}]
        source = self.base / "page-dark.png"
        target = self.new / source.name
        marked = self.root / "marked.png"
        self.image.putpixel((3, 4), (255, 0, 0))
        self.image.save(target)
        self.assertEqual(visual.compare(source, target, marked, nodes, nodes, labels)["issues"], [])
        self.image.putpixel((2, 3), (255, 0, 0))
        self.image.save(target)
        self.assertEqual(visual.compare(source, target, marked, nodes, nodes, labels)["regions"], [(0, 0, 24, 24)])

    def test_default_tries_gpu_and_preserves_cpu_results(self):
        import visual
        with patch.dict(os.environ, COLDPLATE_GPU="1"), patch.object(
            acceleration, "admission", side_effect=RuntimeError("busy")
        ) as admission, patch.object(proof, "home", return_value=None):
            for pages in (["page"], visual.PAGES):
                self.assertEqual(visual.review(self.base, self.new, self.out, pages),
                                 visual.review(self.base, self.new, self.out, pages, backend="cpu"))
            self.assertEqual(admission.call_count, 2)

    def test_rgb_transparency_on_gpu_path(self):
        import visual
        first = self.base / "page-dark.png"
        last = self.new / first.name
        self.image.save(last, transparency=(5, 0, 0))
        diff = visual.Diff(acceleration.Session("cpu"))
        with patch.object(diff, "ready", return_value=True):
            for before, after in ((first, last), (last, first)):
                result = visual.compare(before, after, self.root / "marked.png", diff=diff)
                self.assertEqual(result["regions"], [(0, 0, 24, 24)])

    def test_auto_disabled_and_failed_output(self):
        import visual
        self.image.putpixel((60, 40), (255, 0, 0))
        self.image.save(self.new / "page-dark.png")
        with patch.dict(os.environ, COLDPLATE_GPU="0"):
            pending = visual.review(self.base, self.new, self.out, ["page"], backend="auto")
        self.assertEqual(pending, ["page-dark"])
        with patch("PIL.Image.Image.save", side_effect=OSError("write failed")):
            with self.assertRaisesRegex(OSError, "write failed"):
                visual.review(self.base, self.new, self.out, ["page"], backend="cpu")

    def test_busy_gpu_is_shared(self):
        for row, allowed in (("8192, 94", True), ("1024, 40", False), ("8192, 96", False)):
            with patch.object(acceleration.subprocess, "check_output", return_value="Some GPU, " + row):
                if allowed:
                    self.assertEqual(acceleration.admission(), b"Some GPU")
                else:
                    with self.assertRaises(RuntimeError):
                        acceleration.admission()

    def test_checks_share_the_lock(self):
        folder = self.root / "tests/customer_uses/gpu"
        folder.mkdir(parents=True)
        with patch.object(proof, "home", return_value=self.root / "tests/customer_uses"), patch.object(
            acceleration.Session, "check", lambda session: setattr(session, "name", b"GPU")
        ), patch.object(acceleration, "Card"), (folder / "gpu.lock").open("a") as other:
            with acceleration.Session("gpu"), acceleration.Session("gpu"):
                with self.assertRaises(BlockingIOError):
                    fcntl.flock(other, fcntl.LOCK_EX | fcntl.LOCK_NB)
            fcntl.flock(other, fcntl.LOCK_EX | fcntl.LOCK_NB)
            with acceleration.Session("auto") as session:
                self.assertIsNone(session.card)

    def test_gpu_failure_falls_back(self):
        import visual
        session = acceleration.Session("auto")
        session.card = object()
        diff = visual.Diff(session)
        changed = self.image.convert("RGBA")
        changed.putpixel((89, 59), (255, 255, 255, 0))
        with patch.object(session, "check", side_effect=RuntimeError("offline")):
            self.assertEqual(diff.scan(self.image.convert("RGBA"), changed), ([(72, 48, 90, 60)], False))
        self.assertIsNone(session.card)
        self.assertEqual((diff.gpu_frames, diff.cpu_frames), (0, 1))

    @unittest.skipUnless(os.getenv("COLDPLATE_TEST_GPU") == "1", "Requires a GPU")
    def test_real_tiles(self):
        import visual
        from PIL import Image
        with acceleration.Session("gpu") as session:
            diff = visual.Diff(session)
            for size in [(1, 1), (23, 24), (24, 24), (25, 49), (173, 101), (3, 2)]:
                a = Image.new("RGBA", size, (0, 0, 0, 0))
                self.assertEqual(diff.scan(a, a), ([], True))
                b = a.copy()
                for point in [(0, 0), (size[0]-1, size[1]-1), (size[0]//2, size[1]//2)]:
                    for color in [(0, 0, 0, 1), (0, 0, 1, 0), (1, 2, 3, 255)]:
                        b.putpixel(point, color)
                        self.assertEqual(diff.scan(a, b), visual.cpu_scan(a, b))
            self.assertEqual(diff.cpu_frames, 0)


class Restores(Files):
    def setUp(self):
        super().setUp()
        self.source = self.root / "artifact"
        self.target = self.root / "copy"
        self.source.write_bytes(b"test\x00data")
        self.source.chmod(0o700)

    def test_stop_and_changed_epoch(self):
        campaign = self.root / "tools/streams/campaign"
        campaign.mkdir(parents=True)
        path = campaign / "state.json"
        path.write_text(json.dumps({"status": "running", "epoch": 1}))
        session = acceleration.Session("auto")
        session.home = self.root / "tests"
        with patch.dict(os.environ, COLDPLATE_GPU="1"), patch.object(acceleration.time, "monotonic", return_value=1):
            session.last = 1
            session.check()
            stop = campaign / "STOP"
            stop.touch()
            with self.assertRaisesRegex(RuntimeError, "stopped"):
                session.check()
            stop.unlink()
            path.write_text(json.dumps({"status": "running", "epoch": 200}))
            with self.assertRaisesRegex(RuntimeError, "changed"):
                session.check()

    def test_disabled_and_existing(self):
        with patch.dict(os.environ, COLDPLATE_GPU="0"):
            with acceleration.Session("auto") as session:
                snapshot = vram.Snapshot(session, self.source)
                self.assertEqual(snapshot.restore(self.target), "disk")
                self.assertEqual(self.source.read_bytes(), self.target.read_bytes())
                self.assertEqual(self.target.stat().st_mode & 0o777, 0o700)
                self.target.write_bytes(b"keep")
                with self.assertRaises(FileExistsError):
                    snapshot.restore(self.target)
                self.assertEqual(self.target.read_bytes(), b"keep")
            with self.assertRaisesRegex(RuntimeError, "GPU disabled"), acceleration.Session("gpu"):
                self.fail("GPU should not start")

    def test_stale_source_and_wrong_digest(self):
        with acceleration.Session("cpu") as session:
            snapshot = vram.Snapshot(session, self.source)
            snapshot.digest = "bad"
            with self.assertRaisesRegex(RuntimeError, "SHA-256"):
                snapshot.restore(self.target)
            self.source.write_bytes(b"new")
            with self.assertRaisesRegex(RuntimeError, "changed"):
                snapshot.restore(self.target)
            self.assertEqual(list(self.root.iterdir()), [self.source])

    def test_damaged_device_buffer(self):
        session = acceleration.Session("auto")
        snapshot = vram.Snapshot(session, self.source)
        session.card = object()
        with patch.object(snapshot, "write_gpu", side_effect=lambda f: f.write(bytes(snapshot.size))):
            self.assertEqual(snapshot.restore(self.target), "disk")
        self.assertIn("SHA-256", session.reason)
        self.assertEqual(self.target.read_bytes(), self.source.read_bytes())

    def test_bounded_and_no_links(self):
        with acceleration.Session("cpu") as session:
            self.target.symlink_to(self.source)
            with self.assertRaises(OSError):
                vram.Snapshot(session, self.target)
            with patch.object(vram, "LIMIT", 4), self.assertRaises(ValueError):
                vram.Snapshot(session, self.source)

    @unittest.skipUnless(os.getenv("COLDPLATE_TEST_GPU") == "1", "Requires a GPU")
    def test_real_restore_after_source_removed(self):
        data = self.source.read_bytes()
        with acceleration.Session("gpu") as session, patch.object(vram, "CHUNK", 4):
            snapshot = vram.Snapshot(session, self.source)
            self.source.unlink()
            for target in [self.target, self.root / "second"]:
                self.assertEqual(snapshot.restore(target), "VRAM")
                self.assertEqual(target.read_bytes(), data)


if __name__ == "__main__":
    unittest.main()
