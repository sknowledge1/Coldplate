import runpy
import unittest
from pathlib import Path

lint = runpy.run_path(str(Path(__file__).with_name("lint-pr.py")))
COMPARED = """- Reference: The virtual OCTO's fan page
- Remaining differences: None
- Missing evidence: The page after a disconnect"""
SHORT = "## Why\nA typo.\n## What\nThe label.\n## Device writes\nNo\n## Window comparison\nNo window change.\n## Checked\nRead it."
OLD = """## Why
A typo.
## What this changes
The label.

No window change.
## Risks and compatibility
None.
## Device writes
No
## How to verify
Read it.
## How it was checked
Read it."""


def problems(body):
    return list(lint["warnings"](body))


class PullRequest(unittest.TestCase):
    def test_a_window_change_is_compared(self):
        for answer in (COMPARED, "No window change."):
            self.assertEqual(problems(SHORT.replace("No window change.", answer)), [])
        for answer in ("", "<!-- No window change. -->", "~~~\n" + COMPARED + "\n~~~", COMPARED + "\nNo window change.",
                       COMPARED.replace("None", "TBD"), COMPARED.partition("- Missing")[0], "No window change.\n![demo](a.png)"):
            self.assertTrue(problems(SHORT.replace("No window change.", answer)), answer)

    def test_every_section_is_answered(self):
        self.assertEqual(problems(OLD), [])
        self.assertTrue(problems(lint["TEMPLATE"].read_text()))
        for answer in ("A typo.", "The label.", "No\n", "Read it."):
            for blank in ("", "TBD\n", "- On real hardware:\n"):
                self.assertTrue(problems(SHORT.replace(answer, blank)), (answer, blank))

    def test_a_paragraph_or_list_item_stays_on_one_line(self):
        for text in ("One sentence\ngoes on.", "- One item\n  goes on.", "1. One step\ngoes on.", "Since\n#670 it\ngoes on."):
            self.assertTrue(lint["wrapped"](text), text)
            self.assertTrue(problems(SHORT.replace("A typo.", text)), text)
        for text in ("## Why\nA typo.", "Steps:\n1. Open it.\n2. Close it.", "- One\n  - Two\n\nDone.",
                     "```sh\nfirst\nsecond\n```", "<!-- One\ntwo -->", "| A | B |\n|---|---|\n| 1 | 2 |",
                     "<details>\n<summary>Log</summary>\n\nText.\n\n</details>", "First  \nsecond",
                     "[one]: https://example.org/1\n[two]: https://example.org/2"):
            self.assertFalse(lint["wrapped"](text), text)


if __name__ == "__main__":
    unittest.main()
