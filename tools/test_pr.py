import runpy
import unittest
from pathlib import Path

lint = runpy.run_path(str(Path(__file__).with_name("lint-pr.py")))
comparison = """- Workflow: OCTO fan settings
- Reference: Maintainer comparison requested
- Behaviour: The source picker opens on the right.
- Remaining differences: KDE colours
- Verification: Demo, both themes
- Missing evidence: The reference screen is unavailable."""


def problems(answer):
    sections = [line for line in lint["TEMPLATE"].read_text().splitlines() if line.startswith("## ")]
    body = "\n".join(section + "\n" + (answer if section == "## Interface parity" else "Checked.") for section in sections)
    return list(lint["warnings"](body))


class PullRequest(unittest.TestCase):
    def test_documentation_and_an_unavailable_reference(self):
        self.assertEqual(problems("No window change."), [])
        self.assertEqual(problems(comparison), [])

    def test_a_small_change_needs_three_sections(self):
        body = "Small change.\n\n## Why\nA typo.\n\n## What this changes\nThe label.\n\n## How it was checked\nRead it."
        self.assertEqual(list(lint["warnings"](body)), [])
        self.assertTrue(list(lint["warnings"](body.replace("Small change.", ""))))
        self.assertTrue(list(lint["warnings"](body.replace("Read it.", ""))))
        self.assertEqual(lint["interface"](lint["visible_lines"](body)), {"unaffected": True})
        self.assertTrue(list(lint["warnings"](body + "\n\n## Interface parity\n" + comparison)))

    def test_the_small_change_line_counts_only_above_the_first_section(self):
        sections = "\n\n## Why\nA typo.\n\n## What this changes\nThe label.\n\n## How it was checked\nRead it."
        for body in ("<!-- Small change. -->" + sections, "<!--\nSmall change.\n-->" + sections,
                     "```\nSmall change.\n```" + sections, "    Small change." + sections,
                     "\tSmall change." + sections, sections + "\n\nSmall change."):
            with self.subTest(body=body):
                self.assertTrue(list(lint["warnings"](body)))

    def test_an_unanswered_comparison(self):
        for answer in ("", "<!-- No window change. -->", "Done", "~~~\n" + comparison + "\n~~~",
                       comparison.replace("KDE colours", "TBD"), comparison + "\nNo window change."):
            with self.subTest(answer=answer):
                self.assertTrue(problems(answer))

    def test_a_line_break_inside_a_paragraph_or_list_item(self):
        for text in ("One sentence\ngoes on.", "- One item\n  goes on.", "1. One step\ngoes on."):
            with self.subTest(text=text):
                self.assertTrue(lint["wrapped"](text))
        for text in ("## Why\nA typo.", "Steps:\n1. Open it.\n2. Close it.", "- One\n  - Two\n\nDone.",
                     "```sh\nfirst\nsecond\n```", "<!-- One\ntwo -->", "| A | B |\n|---|---|\n| 1 | 2 |",
                     "<details>\n<summary>Log</summary>\n\nText.\n\n</details>", "First  \nsecond"):
            with self.subTest(text=text):
                self.assertFalse(lint["wrapped"](text))


if __name__ == "__main__":
    unittest.main()
