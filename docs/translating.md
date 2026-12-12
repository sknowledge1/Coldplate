# Translating Coldplate

Coldplate is written in English; every text it shows can be translated.
A feature brings English texts only. Every other language follows in
[one pass before a release](#the-translation-pass).

## How it works

| Part | How |
|---|---|
| Marking | a text is written in English where it is used, inside a mark: `@tr("...")` in the window's `.slint` files, `tr("...")` and its relatives in Rust |
| Lookup | by the English text; there are no keys |
| Catalogues | gettext, one per language: `lang/<code>/LC_MESSAGES/coldplate-ui.po`, with `lang/coldplate-ui.pot` as the template. `tools/extract-texts.py` keeps the template in step with the source, and before a release the catalogues in step with the template |
| Build | the catalogues are built into the programs. A text without a translation, or with one marked `fuzzy`, is shown in English |
| Choosing | under Settings: "Follow the system" or a language under its own name. It applies at once and is kept in `ui.json` |
| [Standalone collector](../collect_devices/README.md) | Its window uses the system language and the translations available in the same catalogues. The extraction tool only scans the main workspace. |
| The service | gets the language from the window, keeps it in `engine.toml` and writes its own texts in it |
| "Follow the system" | reads `LC_ALL`, then `LC_MESSAGES`, then `LANG`; a language without a catalogue gives English |
| The web page | `crates/coldplate-engine/src/web/page.js` marks texts with `tr("...")`, `trf("...", value)` and `trc("context", "...")`, each one string in double quotes. The service and the extraction tool read the file for them, so the page shares the catalogues. Use a text the window already has where one fits |
| Home Assistant's API | marks nothing. Codes, kinds, units and IDs travel as they are, and the integration translates them. Names travel as the owner typed them |

The code is the crate `coldplate-i18n`:

```rust
use coldplate_ipc::i18n::{tr, trf};      // in coldplate-engine and coldplate-ui
use crate::i18n::{tr, trf};              // in coldplate-ipc itself
use coldplate_i18n::{tr, trf};           // in coldplate-proto, coldplate-device, coldplatectl
```

## Marking texts in the window's files

| What | Before | After |
|---|---|---|
| A text | `text: "Fan curve";` | `text: @tr("Fan curve");` |
| A text with values | `text: "Fan " + (index + 1);` | `text: @tr("Fan {}", index + 1);` |
| The same, places named | `"\{done} of \{all}"` | `@tr("{0} of {1}", done, all)` |
| A text that depends on a count | `count == 1 ? "1 value" : count + " values"` | `@tr("{n} value" \| "{n} values" % count)` |
| One English wording, two meanings | `"Off"` | `@tr("fan" => "Off")` |

- `{}` takes the values in turn; `{0}`, `{1}` name them by place, so a
  translation can reorder them. `{n}` is the count.
- A literal brace is doubled in every `@tr` text: `{{`, `}}`.
- `@tr` takes a text written out in full. Something worked out inside the
  quotes (`"\{value} rpm"`) goes in as a value:
  `@tr("{} rpm at most", value)`.
- Use a context (`"fan" => ...`) only where one English wording needs two
  translations. The context is part of the lookup, so the text with and
  without it are two entries.
- A text that comes from Rust through a property or a model is translated
  in Rust. The window's own texts follow a language change by themselves.

## Marking texts in Rust

| What | Form |
|---|---|
| A text | `tr("Units")` gives a `String` |
| A text with values | `trf("Move \u{201c}{0}\u{201d} up", &[&name])` |
| A text that depends on a count | `trn("{n} value", "{n} values", count, &[])` |
| One English wording, two meanings | `trc("fan", "Off")` |
| Where a `&'static str` is wanted | `tr_static("Copper")` |
| The same with two meanings | `trc_static("graph", "Output")` |
| Where no function can be called | `tr_later("Play a sound")`, and `tr(...)` where it is shown |

The first argument is always the text, written out as one string. A
backslash continuing it on the next line is fine. `concat!`, `format!` and
constants are not, as the extraction tool cannot see them. Where a `&str`
was passed, pass `&tr("Units")`.

### A text with values

`format!` becomes `trf`, with numbered places and the values as
`&[&a, &b]`. Anything that can be shown with `{}` can go in.

```rust
format!("every {} s · {count}", log.interval)              // before
trf("every {0} s · {1}", &[&log.interval, &count])         // after
```

- Places are `{0}`, `{1}`, ... Names (`{count}`) and formats (`{:.1}`) do
  not work: pass `&format!("{value:.1}")` instead.
- A literal brace is doubled: `{{`, `}}`. In a `tr` text, which takes no
  values, braces are just braces.
- A place with no value is left as written, so a wrong translation shows
  instead of crashing.

### A text that depends on a count

```rust
match count { 1 => "1 value".to_string(), count => format!("{count} values") }   // before
trn("{n} value", "{n} values", count, &[])                                       // after
```

The first text is the English for one, the second for any other count;
`{n}` is the count. A language with more forms gets the one its catalogue's
`Plural-Forms` rule gives. Further values go into `{0}`, `{1}` as with
`trf`.

### Texts built from parts

A sentence is one text with places for what varies, never built from
pieces: other languages order words differently.

```rust
format!("{} is {}", name, if on { "on" } else { "off" })     // cannot be translated
if on { trf("{0} is on", &[&name]) } else { trf("{0} is off", &[&name]) }
```

A list of names joined with `", "` is fine, and so is a value followed by
its unit.

### Match arms and other places that want `&'static str`

`tr_static` returns the translation without a new allocation, so a function
returning `&'static str` can stay as it is:

```rust
pub fn name(self) -> &'static str {
    match self {
        Self::Copper => tr_static("Copper"),
        Self::Black => tr_static("Black"),
    }
}
```

The result is in the current language. Call it where the text is shown;
never keep it in a `static`, `const`, `LazyLock` or file. Check the callers
first. Where the result is compared, searched, saved or used as a key,
leave the function alone and translate where the text is shown.

### Const tables

A `const` or `static` cannot call a lookup. `tr_later` only marks the text
for collection; translate it where it is shown:

```rust
pub const KINDS: [&'static str; 3] = [
    tr_later("None"),
    tr_later("Play a sound"),
    tr_later("Notification"),
];

picker_row("kind", &tr("Action"), &KINDS.map(tr_static), kind)   // where it is shown
```

### Error messages

A message for the user is marked like any other text, also in an error's
`Display`. The service translates its own messages; the window shows them
as they arrive.

```rust
Self::NotABackup => f.write_str(&tr("this file is not a device backup")),
Self::WrongLength { expected, found } => f.write_str(&trf(
    "expected a settings report of {0} bytes, found {1}",
    &[expected, found],
)),
```

### Texts written into the window once, and the language at start

What Rust writes into the window does not follow a language change by
itself. `refresh_texts` in `crates/coldplate-ui/src/controller/language.rs`
runs every `refresh_...` function again. A text set only at start-up has to
be set again from there.

`coldplated` takes the language from its configuration, the window from its
settings, `coldplatectl` from the system. A new program does the same
before writing anything: `i18n::set_language(i18n::system_language())`.

## What is not marked

| What | Examples, and why |
|---|---|
| Identifiers and keys | setting row keys (`"temperature"`), setting names (`fan1.power`), value IDs (`octo/fan3/speed`), names in JSON, TOML and on the command line |
| File names, folders, file formats and endings | `CSV`, `.json` |
| Units and symbols | `rpm`, `°C`, `l/h`, `%`, `V` |
| Names the user gave, and names devices carry | `OCTO`, `D5 NEXT` |
| The name Coldplate, program names, version numbers | |
| Parts of a line a program reads | the time at the start of an event log line, data log columns, what is published or exported for other programs |
| Standard error output and `coldplatectl probe` diagnostics | These stay in English. Keep raw diagnostics private. |
| [Device reports](../collect_devices/README.md) | The report stays in English. Its JSON field names are fixed. |
| Command-line help (`--help`) | fixed at build time |
| Texts in tests | |

## Traps

| Trap | Rule |
|---|---|
| A text that code looks at | where code compares (`reason == "none is connected"`), searches or takes apart a text another part made, translation breaks it. Leave it alone, or compare something that is not a text |
| Texts that are kept | a default name for a new thing ("New log") is translated when the thing is made and is the user's from then on. A text read back and compared later is not translated |
| English stays as it is | with English set, every text is exactly what it was before marking, down to the quotation marks. Tests run in English |
| The same English text is one entry | if two uses need different translations, give one a context |
| A text with no room to grow | only English is on screen while a feature is made. Leave a label room for half as much again, as the KDE guidelines ask |
| Numbers keep their decimal point | in every language, in the window and in Rust alike, and number fields read them that way. A time of day is written in digits (`15:04`) |
| A date is a text | day and month names are entries of their own. So is the text that assembles a date (`{0}, {1} {2}, {3} {4}`), whose places a translation orders as the language writes dates. It offers the time of day in both the 12-hour and the 24-hour clock; its note says which place is which. The 12-hour time uses `{0} AM` and `{0} PM`. Abbreviated months carry a context, because `May` is both |

## Notes for the translators

A comment starting `i18n:` on the line right above the mark (`tr(`, `@tr(`)
is passed on with the text, in both kinds of file. Say what a place stands
for, or what a short word refers to.

```rust
// i18n: {0} is the name of a log, {1} how many values it holds
let said = trf("{0} · {1}", &[&name, &count]);
```

## Keeping the template in step

```sh
tools/extract-texts.py                  # after adding, changing or removing a text
tools/extract-texts.py --check          # changes nothing; fails if the above would
tools/extract-texts.py --check --lint   # also checks the translations' form, as CI does
```

The tool reads every `@tr(...)` in `crates/coldplate-ui/ui/*.slint`. It
also reads every call of `tr`, `trf`, `trn`, `trc`, `tr_static`,
`trc_static` and `tr_later` in `crates/*/src/**/*.rs`, test modules left
out. It writes the template, sorted, with the files each text is used in.

A feature changes `lang/coldplate-ui.pot` and nothing else under `lang/`.
Until the next pass a new text shows in English. If two branches changed
the template, keep both sides' entries and run the tool again. It needs
only Python 3.

## The translation pass

It is made once before a release, for every language, with an AI
assistant.

```sh
tools/extract-texts.py --sync
tools/extract-texts.py --sync --lint
tools/extract-texts.py --long all
tools/extract-texts.py --check --sync --lint --complete all
```

| Step | What |
|---|---|
| `--sync` | every catalogue gets the template's texts: new ones empty, unused ones removed, translations kept. A reworded text keeps its old translation as a guess, marked `fuzzy`, with the old wording in `#\|` lines |
| Translate | fill in each empty `msgstr`. Check each guess against the new wording, then remove its `#, fuzzy` line. Follow `lang/<code>/glossary.md`. Change no other translation: it may be a speaker's correction |
| `--lint` | fails where a translation differs from its English in places, line breaks, spaces at its ends or closing punctuation. A full stop closing an abbreviation passes. So does a place the entry's note offers |
| `--long all` | lists one-line translations over half as wide again as the English, and by more than ten letters. Look at their pages and shorten what is cut off |
| `--complete all` | fails while a language has a text without a translation |
| The desktop entry and the listing | `packaging/*.desktop` and `packaging/*.metainfo.xml` carry their own translations; bring them in step by hand |

## Correcting a translation

The translations may be wrong or clumsy in places. Corrections from
people who speak the language are welcome.

A German speaker checked the whole German catalogue in December 2026.
Texts a later pass adds stay unchecked until a speaker reads them.

1. Change the `msgstr` in `lang/<code>/LC_MESSAGES/coldplate-ui.po`, in a
   text editor or any gettext editor.
2. Open a pull request. Building is not needed; CI checks the form.

A correction stays: the pass fills in only empty and guessed entries. A
better word for a recurring term goes into the language's glossary too.

| In a translation | Rule |
|---|---|
| Places (`{0}`, `{1}`, `{}`, `{n}`) and doubled braces | keep them; their order is free |
| Units, the name Coldplate, what stands in a place | not translated |
| An empty `msgstr` | not translated yet; shows the English |
| `#, fuzzy` above an entry | a guess to be checked: the English shows until the line is removed |
| Lines starting `# ` | notes for the next translator; the tool keeps them |

## Adding a language

```sh
tools/extract-texts.py --new fr Français
```

writes `lang/fr/LC_MESSAGES/coldplate-ui.po` with every text untranslated.
The code is the folder name and is matched against the system locale: `de`,
or `pt_BR` for one country's variant. The name is what the language calls
itself, as listed in Settings. Both go in the header (`Language`,
`X-Language-Name`).

| Language | Code |
|---|---|
| Chinese, Simplified | `zh_CN`; also given to every Chinese locale not listed below |
| Chinese, Traditional | `zh_TW`; also given to `zh_HK` and `zh_MO` |
| Chinese and Japanese | the bundled Noto Sans lacks these scripts, so a font of the system draws them. Its letterforms follow the system locale, not the language chosen in Settings |

Then:

1. Check the header's `Plural-Forms`. The tool knows the rule of a few
   languages and writes English's for the rest.
2. Write `lang/<code>/glossary.md` on the pattern of
   [`lang/de/glossary.md`](../lang/de/glossary.md).
3. Make the [translation pass](#the-translation-pass) for it and build.
   The build finds the file; nothing else changes.

## Looking at a language

```sh
tools/dev cargo build
target/debug/coldplate --demo --language de --page settings \
    --snapshot /tmp/settings-de.png --size 1600x1000
```

`--language <code>` overrides the setting without changing it or the
service. Without it the demo follows the system:
`LC_ALL=de_DE.UTF-8 target/debug/coldplate --demo ...` shows "Follow the
system".

Tests run in English. The language is process-wide and tests run in
parallel, so a test that needs another language confines it to its thread:

```rust
let _own = i18n::confine_to_thread();   // until it is dropped
i18n::set_language("de");
```

To check a catalogue's text without setting anything:
`i18n::catalogue("de").unwrap().get("Language")`.
