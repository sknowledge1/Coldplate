import argparse
import json
import re

REQUESTS = {
    "report": "Could you share a read-only device report? Choose Help → Create Device Report and check the preview.",
    "screenshot": "Could you type the relevant labels and units here? Keep screenshots private. "
                  "Only use an agreed private channel for a cropped, redacted picture.",
}
PROMPT = """<details>
<summary>Instructions for an AI assistant</summary>

Help collect only the requested read-only information. Leave cooling and all settings unchanged. Keep serial numbers, account information and personal details out. If a VM has a device attached, detach it before shutdown or sleep. Never post screenshots. Show the contributor the result and wait for their agreement before posting anything.
</details>"""


def prepare(action, number, revision=None, verified=False):
    if number < 1:
        raise ValueError("expected an existing device issue")
    if action in REQUESTS:
        text = ("We still need a reference for the device discussed here. " + REQUESTS[action] +
                " Please leave cooling and settings unchanged. Remove serial numbers and personal or account details. "
                "Detach devices before a VM shuts down or sleeps.\n\n" + PROMPT)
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
