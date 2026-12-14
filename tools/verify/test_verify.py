import importlib.util
import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import fuzz
import lab
import proof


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
        self.assertEqual(fuzz.affected(["docs/example.md"]), (set(), set()))
        self.assertEqual(fuzz.affected(["crates/coldplate-ui/src/pages/model.rs"]), ({"page"}, {"page"}))
        self.assertIn("request", fuzz.affected(["crates/coldplate-ipc/src/messages/service.rs"])[1])
        self.assertEqual(set(fuzz.TARGETS), fuzz.affected(["crates/coldplate-proto/src/octo.rs"])[1])

    def test_replay_and_persistence(self):
        folder = self.root / "fuzz/request/failures"
        folder.mkdir(parents=True)
        (folder / "crash").write_bytes(b"trigger")
        calls = []

        def run(command, **kwargs):
            calls.append(command)
            return subprocess.CompletedProcess(command, 0)

        with patch.object(proof, "key", return_value="stable"), patch.object(subprocess, "run", side_effect=run):
            for _ in range(2):
                self.assertEqual(fuzz.campaign("request", 15, self.root, "machine", False), 0)
        self.assertEqual([cmd[-1] for cmd in calls], ["-runs=1", "-max_total_time=15", "-runs=1"])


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
        self.image.save(self.new / "page-light.png")
        self.assertEqual(len(visual.review(self.base, self.new, self.out, ["page"])), 2)
        with self.assertRaises(ValueError):
            visual.review(self.base, self.new, self.base, ["page"])

    def test_pixels(self):
        import visual
        self.assertFalse(visual.review(self.base, self.new, self.out, ["page"]))
        self.image.putpixel((60, 40), (255, 0, 0))
        self.image.save(self.new / "page-dark.png")
        self.assertEqual(visual.review(self.base, self.new, self.out, ["page"]), ["page-dark"])
        self.assertTrue((self.out / "page-dark.png").exists())
        self.assertEqual(len(visual.review(self.base, self.new, self.out, ["page"], True)), 2)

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
        self.assertEqual(visual.review(self.base, self.new, self.out, ["page"]), ["page-light"])


if __name__ == "__main__":
    unittest.main()
