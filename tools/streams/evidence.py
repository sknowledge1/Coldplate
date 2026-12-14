import argparse
import fcntl
import json
from pathlib import Path

from work import index, require, save


def submit(graph, key, owner, observation, source):
    require(observation.strip() and source.strip(), "include an observation and its source")
    with graph.with_suffix(".queue.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        task = index(json.loads(graph.read_text())["tasks"])[key]
        claim = json.loads(graph.with_suffix(".queue.json").read_text())["claims"][key]
        require(task == claim["task"] and owner == claim["owner"], "claim changed")
        folder = graph.parent / "submissions"
        folder.mkdir(exist_ok=True)
        save(folder / (key + ".json"), dict(task=key, owner=owner, observation=observation,
                                             source=source, title=task["title"]))


def collect(graph, folder):
    tasks = index(graph["tasks"])
    result = {}
    for path in sorted(folder.glob("*.json")):
        row = json.loads(path.read_text())
        key = row["task"]
        require(path.stem == key and tasks[key]["title"] == row["title"], f"stale evidence {path.name}")
        require(row["source"].strip() and row["observation"].strip(), "incomplete submission")
        group = tasks[key].get("family", tasks[key]["stream"])
        result.setdefault(group, []).append(row)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("graph", type=Path)
    parser.add_argument("--submit", nargs=4, metavar=("TASK", "OWNER", "OBSERVATION", "SOURCE"))
    args = parser.parse_args()
    if args.submit:
        submit(args.graph, *args.submit)
    else:
        save(args.graph.parent / "combined-evidence.json",
             collect(json.loads(args.graph.read_text()), args.graph.parent / "submissions"))
