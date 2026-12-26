import runpy
import unittest
from pathlib import Path

lint = runpy.run_path(str(Path(__file__).with_name("lint-pr.py")))
COMPARED = """- Reference: The virtual OCTO's fan page
- Remaining differences: None
- Missing evidence: The page after a disconnect"""
SMALL = "Small change.\n## Why\nA typo.\n## What this changes\nThe label.\n## How it was checked\nRead it."


def problems(answer, summary="The label."):
    headings = [line for line in lint["TEMPLATE"].read_text().splitlines() if line.startswith("## ")]
    filled = "\n".join(heading + "\nChecked." for heading in headings)
    changes = "## What this changes\n"
    return list(lint["warnings"](filled.replace(changes + "Checked.", f"{changes}{summary}\n\n{answer}")))


class PullRequest(unittest.TestCase):
    def test_a_window_change_is_compared(self):
        for answer in (COMPARED, "No window change."):
            self.assertEqual(problems(answer), [])
            self.assertTrue(problems(answer, ""), answer)
        for answer in ("", "<!-- No window change. -->", "~~~\n" + COMPARED + "\n~~~", COMPARED + "\nNo window change.",
                       COMPARED.replace("None", "TBD"), COMPARED.partition("- Missing")[0], "No window change.\n![demo](a.png)"):
            self.assertTrue(problems(answer), answer)

    def test_a_small_change_needs_three_sections(self):
        self.assertEqual(list(lint["warnings"](SMALL)), [])
        for body in (SMALL.replace("Small change.", ""), SMALL.replace("Read it.", ""), SMALL.replace("A typo.", "TBD")):
            self.assertTrue(list(lint["warnings"](body)), body)

    def test_a_paragraph_or_list_item_stays_on_one_line(self):
        for text in ("One sentence\ngoes on.", "- One item\n  goes on.", "1. One step\ngoes on.", "Since\n#670 it\ngoes on."):
            self.assertTrue(lint["wrapped"](text), text)
            self.assertTrue(list(lint["warnings"](SMALL.replace("A typo.", text))), text)
        for text in ("## Why\nA typo.", "Steps:\n1. Open it.\n2. Close it.", "- One\n  - Two\n\nDone.",
                     "```sh\nfirst\nsecond\n```", "<!-- One\ntwo -->", "| A | B |\n|---|---|\n| 1 | 2 |",
                     "<details>\n<summary>Log</summary>\n\nText.\n\n</details>", "First  \nsecond",
                     "[one]: https://example.org/1\n[two]: https://example.org/2"):
            self.assertFalse(lint["wrapped"](text), text)


if __name__ == "__main__":
    unittest.main()
