# Translating Coldplate

Write new interface text in English and [mark it](#marking-texts). A feature
changes nothing under `lang/`: translations follow in
[one pass before release](#the-translation-pass).

## Correcting a translation

Edit `msgstr` in `lang/<code>/LC_MESSAGES/coldplate-ui.po` and open a pull request.
No build is needed. Checks catch formatting errors only.

- Keep units, names, doubled braces (`{{`, `}}`), line breaks, outer and double
  spaces and final punctuation.
- Keep each placeholder as often as in the English. `{0}` and `{1}` can change
  order, `{}` cannot. Both plural forms keep `{n}`. Words the user types
  (`{value}`, `{name}`) stay.
- Empty and `fuzzy` entries display English. Check a guess before removing its
  `#, fuzzy` marker. `# ` starts a translator's note.

## Marking texts

Use whole sentences, string literals and placeholders. Put `// i18n:` directly above
the call to explain a short label. Allow labels to grow by half.

| Meaning | Slint | Rust |
|---|---|---|
| Label | `@tr("Units")` | `tr("Units")` |
| Values | `@tr("{0} of {1}", done, all)` | `trf("{0} of {1}", &[&done, &all])` |
| Count | `@tr("{n} value" \| "{n} values" % count)` | `trn("{n} value", "{n} values", count, &[])` |
| Context | `@tr("fan" => "Off")` | `trc("fan", "Off")` |

Format numbers first and keep the decimal point. Double literal braces.

- **Rust:** import from `coldplate_ipc::i18n` in engine and window, `crate::i18n` in
  IPC, `coldplate_i18n` elsewhere. Mark user-facing errors too.
- **Static strings:** `tr_later` for constants, `tr_static` or `trc_static` when
  shown. Never use a translation as a key.
- **Window:** refresh Rust models in
  [`refresh_texts`](../crates/coldplate-ui/src/controller/language.rs).
- **Web page:** `tr`, `trf` or `trc` with double-quoted literals.
- **Untranslated:** IDs, keys, formats, names, units, machine-readable output, command
  help, journal and probe texts, device reports, test data.

## The translation pass

Use an AI assistant for all languages before release.

1. Run `tools/extract-texts.py --sync`. Follow each glossary. Fill empty entries and
   review fuzzy ones. Keep speakers' corrections unless one breaks the glossary.
2. Run `tools/extract-texts.py --sync --lint` and `--long`. Check long labels on
   their pages.
3. Update `packaging/*.desktop` and `packaging/*.metainfo.xml` by hand.
4. Finish with `tools/extract-texts.py --check --sync --lint --complete`.

## Adding a language

Run `tools/extract-texts.py --new fr Français` with the locale code and native name.
Check `Language`, `X-Language-Name` and `Plural-Forms`: unknown plural rules default to
English. Add a glossary like the [German one](../lang/de/glossary.md), complete the pass
and look at it with `target/debug/coldplate --demo --language de --page settings`.
