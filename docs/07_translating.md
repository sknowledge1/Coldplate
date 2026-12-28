# Translating Coldplate

Write new interface text in English and [mark it](#marking-texts). A feature
changes nothing under `lang/`. Update translations in
[one pass before release](#the-translation-pass).

## Correcting a translation

Edit `msgstr` in `lang/<code>/LC_MESSAGES/coldplate-ui.po` and open a pull
request. No build is needed. Put recurring terms in the language's glossary.
Check the wording in context. Automated checks catch formatting errors only.

- Keep units, names and doubled braces (`{{`, `}}`). Keep each placeholder as
  often as in the English. Numbered ones (`{0}`, `{1}`) can change order. `{}`
  takes the values in turn and cannot. Both plural forms keep `{n}`.
- Words in braces that the user types (`{value}`, `{name}`) stay as they are.
- Keep line breaks, outer and double spaces and final punctuation. They lay
  the text out.
- Empty and `fuzzy` entries display English. Check a guess against the new
  text before removing its `#, fuzzy` marker. Use `# ` for a translator's note.

## Marking texts

Use a complete sentence with placeholders. Give identical English texts
different contexts only when they need different translations. Put
`// i18n:` directly above the call to explain a short label or a placeholder.
Allow labels to grow by half.

| Meaning | Slint | Rust |
|---|---|---|
| Label | `@tr("Units")` | `tr("Units")` |
| Values | `@tr("{0} of {1}", done, all)` | `trf("{0} of {1}", &[&done, &all])` |
| Count | `@tr("{n} value" \| "{n} values" % count)` | `trn("{n} value", "{n} values", count, &[])` |
| Context | `@tr("fan" => "Off")` | `trc("fan", "Off")` |

Use string literals. Slint also accepts `{}` in order. With Rust's
`trf` and `trn`, number the values from zero. Format numbers before
passing them in. Double literal braces in Slint and formatted Rust texts.
Use `{n}` for the count. Keep the decimal point in all languages.

| Where | Rule |
|---|---|
| Rust | Import from `coldplate_ipc::i18n` in the engine and window, `crate::i18n` inside IPC and `coldplate_i18n` elsewhere. Mark user-facing errors too, also those of `coldplatectl`. |
| Static strings | Use `tr_static` or `trc_static` at display time. Mark constant entries with `tr_later`, then look them up when shown. Never cache a translation as a key. |
| Window | Slint updates automatically. Refresh Rust properties and models from [`refresh_texts`](../crates/coldplate-ui/src/controller/language.rs) when the language changes. The service receives the window's choice. |
| [Web page](../crates/coldplate-engine/src/web/page.js) | Use `tr`, `trf` or `trc` with double-quoted literals. The page shares the catalogues. |
| [Device collector](https://github.com/sknowledge1/Coldplate_collector) | It has its own catalogues. Coldplate passes its language with `--language`. |
| Untranslated | IDs, keys, file formats, user and device names, units, API fields, machine-readable output, command help, fixed text the service prints to its journal, probe diagnostics, device reports and test data. |

## Checking texts

`tools/extract-texts.py --check --lint` reads every marked text and compares
the translations with it. The usual checks run it. For a translation program
that needs a template, run `tools/extract-texts.py --template > coldplate-ui.pot`.
Leave that file out of commits.

## The translation pass

Use an AI assistant for all languages before release.

1. Run `tools/extract-texts.py --sync`. Follow each glossary.
   Fill empty entries and review fuzzy guesses. Preserve other translations,
   including speakers' corrections, except where one breaks the glossary.
2. Run `tools/extract-texts.py --sync --lint` and `tools/extract-texts.py --long`.
   Check long labels on their pages and shorten clipped text.
3. Update the translations in `packaging/*.desktop` and `packaging/*.metainfo.xml` by hand.
4. Finish with `tools/extract-texts.py --check --sync --lint --complete`.

## Adding a language

Run `tools/extract-texts.py --new fr Français` with the locale code and
native name. It also adds the code to `lang/LINGUAS`, which tells a build
that a language was added. Check `Language`, `X-Language-Name` and `Plural-Forms`.
Unknown plural rules default to English. Add a glossary like the
[German one](../lang/de/glossary.md), complete the pass and rebuild.

Use `pt_BR` for a regional variant. Chinese defaults to `zh_CN`.
Hong Kong and Macao use `zh_TW`. Chinese and Japanese glyphs depend
on system fonts and locale.

## Looking at a language

`--language` overrides the choice for one run. System selection checks
`LC_ALL`, `LC_MESSAGES` and `LANG` in order.

```sh
tools/dev cargo build
target/debug/coldplate --demo --language de --page settings
```
