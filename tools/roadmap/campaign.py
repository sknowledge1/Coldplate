import argparse
import json
import os
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

import builds
from allocation import POLICY, scope, work
from controller import Campaign
from nightly import pending
from storage import directory, git, live, persist, read, require

CONTROLS = ("pause", "stop", "resume", "start", "redirect")
WORKER = ("check", "focus", "checkpoint", "end")
TRANSITIONS = {
    "lend": [], "focus": ["note"], "bind": ["path"], "checkpoint": ["note"], "publish": ["pr"], "review": ["reviewer", "note"],
    "handoff": [], "preflight": [], "merged": ["sha"], "observe": ["reviewer", "note"],
    "block": ["note"], "fail": ["note"], "reopen": ["note"], "join": ["lead"],
    "amend": ["owner", "path", "note"],
}


def parse():
    cli = argparse.ArgumentParser(description="Control and recover approved roadmap assignments.")
    sub = cli.add_subparsers(dest="action", required=True)
    for name in ("status", "report", "begin", "propose", *CONTROLS):
        command = sub.add_parser(name)
        if name == "redirect":
            command.add_argument("mode", choices=POLICY["modes"])
    for name in ("dispatch", "end", "check", *TRANSITIONS):
        command = sub.add_parser(name)
        command.add_argument("token")
        if name == "reopen":
            command.add_argument("--likely", metavar="REASON", help="why the recheck in AGENTS.md found a user likely to see it")
        if name in TRANSITIONS:
            command.add_argument("task")
            for field in TRANSITIONS[name]:
                command.add_argument(field, type=int if field == "pr" else str)
        if name in ("check", "end"):
            command.add_argument("task", nargs="?")
    prune = sub.add_parser("prune", help="list the build output of closed assignments")
    prune.add_argument("--apply", action="store_true", help="remove it")
    return cli.parse_args()


def activation(campaign):
    main = campaign.root.parents[2]
    require(Path(__file__).resolve().is_relative_to(main / "tools/roadmap"), "run the merged coordinator")
    require(git(main, "branch", "--show-current") == "main" and git(main, "rev-parse", "HEAD") ==
            git(main, "rev-parse", "origin/main") and not git(main, "status", "--porcelain"),
            "sync the main checkout first")
    proof = read(campaign.folder / "activation.json")
    for key in ("coordinator", "verification", "scheduler"):
        sha = proof[key]
        require(len(sha) == 40 and all(c in "0123456789abcdef" for c in sha)
                and git(main, "merge-base", sha, "HEAD") == sha, f"unmerged {key}")
    for file in ("tools/verify/visual.py", "tools/verify/proof.py", "tools/streams/ledger.py"):
        require((main / file).is_file(), f"missing {file}")


def released(campaign, result, now):
    removed = builds.release(campaign.root, campaign.state, now)
    return dict(result, builds=removed) if removed else result


def run(campaign, args):
    result = execute(campaign, args)
    if args.action not in ("status", "report", "propose", "prune"):
        from report import refresh
        refresh(campaign.root)
    return result


def execute(campaign, args):
    action = args.action
    if action in ("start", "resume", "begin", "dispatch"):
        activation(campaign)
    if action in CONTROLS:
        return campaign.control(action, int(time.time()), getattr(args, "mode", None))
    if action == "prune" and not args.apply:
        return builds.report(campaign.root, read(campaign.statefile), int(time.time()), False)
    slots = work.capacity() if action == "dispatch" else 0
    response = json.load(sys.stdin) if action == "handoff" else None
    with campaign.locked():
        now = int(time.time())
        state = campaign.state
        if action == "report":
            from report import render
            if campaign.flag.exists():
                state = dict(state, status="stopped")
            render(campaign.root, state, datetime.fromtimestamp(now, timezone.utc))
            return {"dashboard": str(campaign.folder / "index.html")}
        if action == "status":
            return dict(status="stopped" if campaign.flag.exists() else state["status"], mode=state["mode"],
                        epoch=state["epoch"], until=(state["lease"] or {}).get("until"),
                        workers={owner: lease["until"] for owner, lease in live(state, now).items()},
                        nightly=pending(campaign.folder, now), pending=campaign.inspect(now), suspended=list(state.get("waiting", {})))
        if action == "propose":
            return scope(work.index(read(campaign.root / "backlog.json")["tasks"]))
        if action == "prune":
            return builds.report(campaign.root, state, now, True)
        if action == "begin":
            return released(campaign, campaign.begin(now), now)
        task = args.task if action in WORKER else None
        lease = campaign.check(args.token, now, task)
        worker = lease is not state["lease"]
        if action == "end" and not task:
            state["lease"] = None
            campaign.log(now, "end")
            persist(campaign.statefile, state)
            return {"status": state["status"]}
        campaign.load()
        if action == "check":
            for member in campaign.members(args.task) if args.task else ():
                campaign.claim(member)
            result = {"nightly": pending(campaign.folder, now)}
        elif action == "end":
            result = campaign.release(task, now)
        elif action == "lend":
            result = campaign.lend(args.task, now)
        elif action == "preflight":
            result = campaign.preflight(args.task)
        elif action == "handoff":
            result = campaign.handoff(args.task, response)
        elif action == "dispatch":
            result = campaign.dispatch(now, slots)
        elif action == "join":
            result = campaign.join(args.task, args.lead, now)
        elif action == "amend":
            result = campaign.amend(args.task, args.owner, args.path, args.note, now)
        elif action == "reopen":
            result = campaign.reopen(args.task, now, args.note, args.likely)
        else:
            result = campaign.change(args.task, action, now, worker=worker, **{k: getattr(args, k) for k in TRANSITIONS[action]})
        if not (worker and action == "end"):
            campaign.renew(args.token, int(time.time()), task)
        if action == "check":
            result["until"] = lease["until"]
        campaign.commit()
        if action in ("merged", "fail", "block"):
            result = released(campaign, result, now)
        return result


if __name__ == "__main__":
    os.umask(0o077)
    try:
        root = directory(Path(__file__).resolve().parent)
        print(json.dumps(run(Campaign(root), parse()), indent=2))
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
        sys.exit(f"campaign: {error}")
