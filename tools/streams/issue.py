import argparse
import json
import re

REQUESTS = {
    "report": "Could you run the [device collector](https://github.com/sknowledge1/Coldplate/issues/68) once? "
              "It makes a virtual copy of your devices that we can test with.\n\n"
              "It asks before each step and shows you every file before it sends anything. On Linux it can test a "
              "device if you agree. Such a test changes settings and puts them back. A copy without tests helps too. "
              "Never run a firmware update or a factory reset for us.",
    "screenshot": "Could you type the relevant labels and units here? Keep screenshots private. "
                  "Only use an agreed private channel for a cropped, redacted picture. "
                  "Please leave cooling and settings unchanged. Remove serial numbers and personal or account details.",
}
TASKS = {
    "report": "Help run the Coldplate Device Collector from https://github.com/sknowledge1/Coldplate/issues/68 once. "
              "Only the contributor answers its questions and says yes: to the tests, to a pump that stops, to GitHub "
              "and to the pull request. Change no setting, wiring or driver yourself. Never run a firmware update or "
              "a factory reset. Let a running test finish.",
    "screenshot": "Help collect only the requested read-only information. Leave cooling and all settings unchanged. "
                  "Never post screenshots.",
}
PROMPT = """<details>
<summary>Instructions for an AI assistant</summary>

{} Keep serial numbers, account information and personal details out. If a VM has a device attached, detach it before shutdown or sleep. Show the contributor the result and wait for their agreement before posting anything.
</details>"""


def prepare(action, number, revision=None, verified=False):
    if number < 1:
        raise ValueError("expected an existing device issue")
    if action in REQUESTS:
        text = ("We still need a reference for the device discussed here. " + REQUESTS[action] +
                " Detach devices before a VM shuts down or sleeps.\n\n" + PROMPT.format(TASKS[action]))
    else:
        if action not in ("update", "confirm", "close") or not re.fullmatch("[0-9a-f]{40}", revision or ""):
            raise ValueError("cite the merged change")
        if action != "update" and not verified:
            raise ValueError("verify the reported behaviour and check remaining requests first")
        text = {"update": "A related change has merged.",
                "confirm": "Thanks for the evidence. We verified the reported behaviour with the fix.",
                "close": "We verified the fix and checked that all requests here are resolved."}[action]
        text += f" See [the change](https://github.com/sknowledge1/Coldplate/commit/{revision})."
    return {"issue": number, "body": text, "close": action == "close"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=[*REQUESTS, "update", "confirm", "close"])
    parser.add_argument("number", type=int)
    parser.add_argument("--revision")
    parser.add_argument("--verified", action="store_true")
    args = parser.parse_args()
    print(json.dumps(prepare(args.action, args.number, args.revision, args.verified), indent=2))
