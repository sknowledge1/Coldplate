# Reviewing a window change

Start with the [window guidelines](../CONTRIBUTING.md#looks-words-and-keys)
and the [design rules](11_interface-design.md).
Choose a task someone does on that device. Compare it in the Windows
software, on the current main branch and in the proposed change.
Check each device that shares the changed control.

## Before you build

Use the page, a recording you may view or the relevant manual.
If the reference is missing, ask a maintainer for a description.
Say which steps you could not check. Leave unknown details open.
Keep recordings, personal information and real device data private.
Draw your own icons and write your own text.

## Walk through the task

| Check | What to compare |
|---|---|
| Open the page | Navigation, section order, what folds and what starts hidden |
| Choose a value | Type of control, popup or side panel, focus and selection |
| Apply a change | When it takes effect, what remains pending and how saving finishes |
| Leave and return | Cancel, undo, restart and the value that comes back |
| Lose a reading or connection | Missing values, disabled actions and recovery |

For example, choose a temperature source for an OCTO fan curve.
Look at where the choices appear and how an empty source is marked.
Choose a sensor, reopen the picker and check the selection.
Cancel once and make sure the original choice survives.

Use the [demo](../CONTRIBUTING.md#before-you-open-a-pull-request)
or a stand-in. Check light and dark themes, keyboard access and zoom.
Try longer labels, including German. Check scrolled controls.
A maintainer compares [demo snapshots](../tools/verify/README.md) with the
last approved picture. The Windows reference answers a separate question.
Would someone recognise the page and use the same steps?

## In the pull request

Keep the six lines under **Interface parity** in the
[template](../.github/pull_request_template.md). Answer each on its line.
Here is an example for a change under review.

- Workflow: OCTO Fans, choosing a curve source.
- Reference: Observed the source picker on a virtual OCTO.
- Behaviour: The right panel shows a tile per sensor and marks an empty source.
- Remaining differences: The icons and theme colours follow KDE.
- Verification: Tried selection and cancellation in both demo themes.
- Missing evidence: The manual does not show what happens after a disconnect.

Use “None” where appropriate. If you cannot see the reference, say so
under **Reference** and name the comparison a maintainer needs to make.
For a change that leaves the window alone, replace the list with
“No window change.” Run the [description check](../CONTRIBUTING.md#before-you-open-a-pull-request).

## Independent review

Check the final diff and repeat the task. Check new and changed parts
against the [design rules](11_interface-design.md). A maintainer checks any
reference unavailable to the contributor. Review the actual page even
when the author reports no window change but the diff suggests one.

Record a match, a justified difference or a gap already present on main.
Name the safeguard, Linux requirement or added feature behind an exception.
Keep an existing gap open. Return a new unexplained difference for correction.
If evidence is missing, name the observation needed. A contributor can
hand this to a maintainer. Resolve the comparison before merging.
Keep screenshots private and describe the result in words.
Apply the [merge rules](../CONTRIBUTING.md#what-blocks-a-merge) to faults.
Record simulation and physical results separately.
