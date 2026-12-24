<!-- One problem per pull request. The title names the area and the result in at most 72 characters. -->
<!-- Update this description during review. Check it against the final diff before merging. -->
<!-- Write each paragraph and list item on one line. GitHub shows every line break. -->
<!-- Small change? Up to 30 changed lines that leave the window, device writes and compatibility alone. -->
<!-- Then write "Small change." here and keep only Why, What this changes and How it was checked. -->

## Why

<!-- Who runs into the problem, and when? Use "Closes #…" for a full fix and "Related to #…" for context. -->

## What this changes

<!-- Describe the result after merging. Skip the commit history. Which devices and interfaces change? Which are exceptions? -->
<!-- Explain any non-obvious choice. Which alternative did you rule out, and why? -->
<!-- Link prerequisites in merge order and any work left for another issue or pull request. -->

## Interface parity

<!-- If the window is unaffected, replace this list with "No window change." -->
<!-- See docs/12_interface-review.md. Describe the reference in your own words. -->

- Workflow:
- Reference:
- Behaviour:
- Remaining differences:
- Verification:
- Missing evidence:

## Risks and compatibility

<!-- What could regress? Flag breaks in settings, backups, scripts or command output. -->
<!-- Give migration and recovery steps. Can users switch back? Can older versions read the files? -->
<!-- A short answer such as "Docs only" is fine. -->

## Device writes

<!-- Include changes to existing writes. Which devices, values, limits, triggers or timings change? -->
<!-- How do pump protection and restart behaviour change? What happens on failure? -->
<!-- Write "No" if writes are unchanged. -->

## How to verify

<!-- Give the setup and steps or commands a reviewer can repeat. What should they see before and after? -->
<!-- Prefer --demo or a stand-in. Follow CONTRIBUTING.md for real hardware. For docs, say what to compare. -->

## How it was checked

<!-- Give observations and measurements. Omit routine check results. Put long output in <details>. -->
<!-- If no device is involved, replace the list with a sentence giving results and any checks skipped. -->

- On the demo device (`--demo`):
- On real hardware (which device and firmware):
- Not checked, and why:

<!-- If you include screenshots, use --demo. Never show real device data. -->

## Anything else a reviewer should know

<!-- Which file should reviewers read first? Where do you want feedback? -->
<!-- Credit each contributing AI model or tool once. Omit generated footers. -->
<!-- For borrowed code, pictures or text, link the project and commit and name the licence. -->
<!-- Remove this last section if unused. -->
