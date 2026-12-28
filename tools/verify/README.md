# Local verification

Run these tools from a linked checkout with Python 3.11 or later. Keep reports, inputs and
screenshots private. `visual.py --capture` and `demo.py` need the maintainer's private test
harness. Everyone else can use `coldplate --demo --snapshot FILE`.

[`check-changed.py`](../check-changed.py) reuses passes for unchanged inputs. Use `--fresh` after
changes outside them, `--full` for everything. Shared results live in
`internal_use/tests/verification` of the main checkout.

## Fuzz parsers

Install nightly Rust and cargo-fuzz in the development container.
`python3 -B tools/verify/fuzz.py pr --list` previews the selection. Use `--storage` with a private
directory outside the checkout for a standalone clone. Saved failures run first.

Start a manual run (30 minutes per target) only when the maintainer asks for one. Pull requests,
nightly checks and releases never need it:

```sh
python3 -B tools/verify/fuzz.py manual --target backup --seconds 3600
```

## Review the window

```sh
python3 -B tools/verify/visual.py "$candidate" --capture target/debug/coldplate --jobs 2
python3 -B tools/verify/visual.py "$candidate" --base "$approved" --output "$review"
```

This needs Pillow, Xvfb, xdotool, AT-SPI and a fresh directory. Keep the executable name
`coldplate`. `--page 3-fans` takes one page, `--with-german` adds `de/`. Controls must match
across themes. Look into added and missing ones even if the picture is unchanged, and scroll below
the first view. Without libfaketime (`COLDPLATE_FAKETIME_LIB`), check dates and read times by hand.
The capture freezes the demo, so check live changes with `--demo`.

## Drive one window

A private display, home and bus, without access to USB:

```sh
COLDPLATE_CARGO_LIVE=0 tools/dev cargo build --locked --offline -p coldplate-ui -p coldplate-engine
python3 -B tools/verify/demo.py --curve --theme dark --language de
```

`--curve` chooses a curve's source. `--pump` types a number for a pump, clicks a switch and checks
that both apply without a question. Try both themes and languages. A demo run cannot approve a
picture or prove a device write.

`python3 -B tools/verify/demo.py --page fans --fan 8` takes one line at a time until `quit`.
`--size 1600x2200` shows a long page whole. `--service` runs two simulated farbwerk 360s with the
real service, and `sim/timeline.jsonl` shows each write. `--live` needs a build without
`COLDPLATE_CARGO_LIVE=0` and proves nothing.

```text
list Curve
click radio button|Curve controller
wait combo box|Controller source
click combo box|Controller source
shot choices
key Escape
quit
```

## Work on the web page

The tools run [the page](../../crates/coldplate-engine/src/web/page.js) against
`coldplate --demo` in a sandbox, with bubblewrap, Xvfb and Chrome or Chromium. Build once with
`tools/dev cargo build -p coldplate-ui`. All but `measure.py` read the page from its source.

- `python3 -B tools/web/serve.py` prints an address. Edit and reload.
- `python3 -B tools/web/look.py` takes pictures of every view and names what is too wide.
- `python3 -B tools/web/check.py` uses the page and asks the demo devices what arrived.
- `python3 -B tools/web/measure.py` measures loading, the live stream and processor time.

After a change, run `look.py --sizes phone,small,bars,side,tablet,laptop,desk`, once more with
`--devices all,quadros,aquaero,pumps,readings,none`, and `check.py`. Look at the pictures. Try
Firefox and a phone by hand.

The page's fonts are the window's Noto Sans, cut down with fonttools and brotli:

```sh
for weight in Regular SemiBold; do
  pyftsubset "crates/coldplate-ui/ui/fonts/NotoSans-$weight.ttf" \
    --unicodes=20-7E,A0-17F,218-21B,2010-2015,2018-201E,2020-2022,2026,2030,2032-2033,2039-203A,20AC,2190-2193,2212,2248,2260,2264-2265 \
    --layout-features='*' --no-hinting --flavor=woff2 \
    --output-file="crates/coldplate-engine/src/web/NotoSans-$weight.woff2"
done
```

## How checks reach GitHub

A maintainer checks the proposed merge against the current base, records an independent review and
publishes the **Check** result for that revision. A missing result holds the merge. A first review
comes before the checks, and the reviewer approves only after reading their results. A changed head
or base needs a fresh comparison. A change tested on top of the ones ahead keeps its results for up
to 24 hours if the real merge has the same files and diff. The Check summary names the tested
revision.

CodeQL (daily; GitHub's default setup must stay off), Clean build (weekly) and
[Reproduce](../../docs/08_releasing.md#how-the-packages-are-built) run in the background. No merge
waits for them. Dependabot opens one pull request for the crates and one for the actions each month.
