import re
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
        for body in (SHORT, OLD):
            self.assertEqual(problems(body), [])
            for heading in ("## Why", "## What", "## Device writes", "## Checked", "## How it was checked"):
                for answer in ("", "TBD", "No window change.", "🤖 Generated with a tool"):
                    left = re.sub(rf"(?<={heading}\n).*?(?=\n## |\Z)", answer, body, flags=re.S)
                    if left != body:
                        self.assertIn("Fill in", " ".join(problems(left)), (heading, answer))

    def test_the_checks_list_is_completed(self):
        checks = [line for line in lint["TEMPLATE"].read_text().splitlines() if line.startswith(("- On", "- Not"))]
        self.assertEqual(len(checks), 3)
        for body in (SHORT, OLD):
            start = body[:body.rindex("Read it.")]
            self.assertEqual(problems(start + "\n".join(line + " None" for line in checks)), [])
            self.assertTrue(problems(start + "\n".join([checks[0] + " Works", *checks[1:]])))
            self.assertTrue(problems(start + "\n".join(checks)))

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
