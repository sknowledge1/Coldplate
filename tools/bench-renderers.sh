#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin="$root/target/release/coldplate"
build="tools/dev cargo build --release -p coldplate-ui --features all-renderers"
all_renderers="winit-skia-opengl winit-skia winit-skia-wgpu winit-femtovg winit-femtovg-wgpu winit-vello winit-software"
usual_scenarios="scroll chart drag live"

usage() {
    cat <<EOF
usage: tools/bench-renderers.sh

Runs Coldplate's frame-time test with each Slint renderer and prints a table.
Each run opens a full-screen window with sample data for a few seconds.
Leave the machine alone while it runs: other load shows up in the numbers.
The results also go to dist/bench-<time>.jsonl.

Build the window with every renderer first:
  $build

These variables override the defaults:
  RENDERERS        $all_renderers
  SCENARIOS        $usual_scenarios
  SECONDS_PER_RUN  5, how long each run measures
  REFRESH          240, the display's refresh rate in Hz
  DASHBOARDS       2, the copies of the sample dashboard on the overview page
EOF
}

case "${1:-}" in
    "") ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
esac

read -r -a renderers <<< "${RENDERERS:-$all_renderers}"
read -r -a scenarios <<< "${SCENARIOS:-$usual_scenarios}"
seconds="${SECONDS_PER_RUN:-5}"
refresh="${REFRESH:-240}"
dashboards="${DASHBOARDS:-2}"

if [ ! -x "$bin" ]; then
    echo "bench-renderers: ${bin#"$root"/} is not there. Build it first:" >&2
    echo "  $build" >&2
    exit 1
fi

mkdir -p "$root/dist"
results="$root/dist/bench-$(date -u +%Y%m%dT%H%M%SZ).jsonl"
said="$(mktemp)"
trap 'rm -f "$said"' EXIT

for renderer in "${renderers[@]}"; do
    for scenario in "${scenarios[@]}"; do
        line="$(SLINT_BACKEND="$renderer" timeout 40 "$bin" --bench "$scenario" \
            --seconds "$seconds" --refresh "$refresh" --dashboards "$dashboards" 2>"$said" | tail -1)" || line=""
        if grep -q -e "unrecognized renderer" -e "Could not load rendering backend" "$said"; then
            echo "bench-renderers: ${bin#"$root"/} has no renderer $renderer and drew with another. If the name is right, build it with every renderer:" >&2
            echo "  $build" >&2
            exit 1
        fi
        if [ -n "$line" ]; then
            printf '%s\n' "$line" >> "$results"
        else
            printf '{"renderer":"%s","scenario":"%s","failed":true}\n' "$renderer" "$scenario" >> "$results"
        fi
    done
done

python3 -I - "$results" "$refresh" <<'EOF'
import json, sys
rows = [json.loads(line) for line in open(sys.argv[1])]
budget = 1000 / float(sys.argv[2])
print(f"refresh interval: {budget:.2f} ms   results: {sys.argv[1]}")
print(f"{'renderer':20} {'scenario':8} {'size':>10} {'fps':>6} {'p50':>6} {'p95':>6} {'p99':>6} {'max':>7} {'late':>5} {'render p99':>10}")
for r in rows:
    if r.get("failed"):
        print(f"{r['renderer']:20} {r['scenario']:8} did not run")
        continue
    i = r["interval_ms"]
    render = "-" if r["render_ms"] is None else f"{r['render_ms']['p99']:.2f}"
    print(f"{r['renderer']:20} {r['scenario']:8} {r['width']}x{r['height']:<5} {r['fps']:6.1f} {i['p50']:6.2f} {i['p95']:6.2f} {i['p99']:6.2f} {i['max']:7.2f} {r['late']:5} {render:>10}")
EOF
