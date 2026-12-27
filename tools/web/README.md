# Working on the web page

These tools run the [web page](../../crates/coldplate-engine/src/web/page.js)
against `coldplate --demo` in a sandbox of its own. They never reach a
real device or the service that runs on this computer.
They need bubblewrap, Xvfb and Chrome or Chromium. A Flatpak of Chrome
works too.

Build the window once with `tools/dev cargo build -p coldplate-ui`.
The page itself needs no build. `serve.py`, `look.py` and `check.py`
read its script, styles and markup from the source files.

| Command | What it does |
|---|---|
| `python3 -B tools/web/serve.py` | Prints an address on this computer with the password in it. Edit the page and reload the browser. `--devices` chooses what is connected. |
| `python3 -B tools/web/look.py` | Takes pictures of every view and names what is wider than the screen. `--sizes`, `--themes`, `--views`, `--devices` and `--language` choose what to take. |
| `python3 -B tools/web/check.py` | Uses the page by touch, mouse and keyboard and asks the demo devices what arrived. It takes about a minute. `--lines` runs a part. |
| `python3 -B tools/web/measure.py` | Measures loading on a slow phone, the time to an answer, the live stream and the processor time at both ends. `--program` measures another build. |

`measure.py` measures the page inside the build. Rebuild after an edit
and compare builds of the same kind.

The simulated devices come in sets: `octo`, `all`, `quadros`, `aquaero`,
`pumps`, `readings` and `none`.

After a change, run `look.py --sizes phone,small,bars,side,tablet,laptop,desk`,
once more with `--devices all,quadros,aquaero,pumps,readings,none`,
and `check.py`. Look at the pictures too. The tools drive Chrome only.
Try Firefox and a phone by hand.

## Fonts

The page's two fonts are the window's Noto Sans, cut down to Latin
letters. Make them again when the files in `crates/coldplate-ui/ui/fonts`
change. This needs fonttools and brotli. Letters left out are drawn in the
browser's own font.

```sh
for weight in Regular SemiBold; do
  pyftsubset "crates/coldplate-ui/ui/fonts/NotoSans-$weight.ttf" \
    --unicodes=20-7E,A0-17F,218-21B,2010-2015,2018-201E,2020-2022,2026,2030,2032-2033,2039-203A,20AC,2190-2193,2212,2248,2260,2264-2265 \
    --layout-features='*' --no-hinting --flavor=woff2 \
    --output-file="crates/coldplate-engine/src/web/NotoSans-$weight.woff2"
done
```
