# Translations

This directory holds the translation catalogs for Crazy Diamond. Each catalog is
a flat JSON object: the key is the exact English source text, the value is the
rendering in that language.

There are two ways a string reaches the screen, and both read these catalogs:

- the Slint UI calls `@tr("…")`, and its strings come from the gettext `.po`
  files that `build_utils/po.rs` generates from the JSON catalogs at build time;
- the Rust side calls `i18n::t`, `i18n::t_with` or `i18n::tn`, and reads the JSON
  catalogs directly (`include_str!`).

## Files

| File | Contents |
|---|---|
| `en.json` | English **plural records only**. |
| `ru.json` | The Russian catalog: static strings plus plural objects. |
| `README.md` | This rulebook. |

`en.json` deliberately holds no static strings. A static English string is its
own key, so the English UI needs no lookup and the code stays readable; keeping
`en.json` to plural records makes it a strict subset of `ru.json`, which the
catalog gate checks (`en` keys must all exist in `ru`).

`build_utils/po.rs` converts every catalog except `en.json` into
`<lang>/LC_MESSAGES/crazy-diamond.po` under `OUT_DIR`; `build.rs` hands that
directory to `slint-build`, which bundles it into the binary. Plural objects are
skipped there — the UI has no plural-form `@tr` calls, and plural lookups happen
in Rust through `i18n::tn`, which reads the JSON. The PO header carries the
language's gettext plural rule (`Plural-Forms:`), so tooling and translators see
the right categories instead of gettext's `n != 1` default.

## The key is the exact English text

- Slint: the complete string inside `@tr("…")`, including punctuation and
  leading/trailing spaces.
- Rust: the first argument of `t("…")`, `t_with("…", …)` or `tn("…", …)`.

Keys are never translated, never reworded and never invented: the catalog lookup
is a hash of the English text. Changing the English wording is a change of key,
so the call site and both catalogs move together in one commit.

Why this shape: English is the source language and needs no catalog entry; a
translation can be read side by side with the string it belongs to; and a search
for a displayed string finds both the code and every translation of it.

## English fallback

When a key is missing from the target language, `i18n::translate` logs a
`tracing::warn!` and returns the key itself with its placeholders substituted.
The UI therefore shows correct English instead of a raw identifier, and a
partially translated catalog still works. The same rule applies to a plural key
whose selected form is missing: `other`, then `many`, then the key.

The catalog gate turns this fallback into a test failure for the checked-in
languages: `cargo test -p crazy-diamond` fails when a key found in `ui/` or
`src/` is missing from `ru.json` or carries different placeholders.

## Plural records

A plural key's value is an object of plural categories:

```json
"Added {count} downloads": {
  "one": "Добавлено {count} скачивание",
  "few": "Добавлено {count} скачивания",
  "many": "Добавлено {count} скачиваний",
  "other": "Добавлено {count} скачивания"
}
```

- English (`en.json`) uses `one` and `other`. When English has a single form,
  `one` repeats `other` byte for byte (`"{count} downloading"`).
- Russian uses `one`, `few`, `many` and `other`: `one` for 1, 21, 31…; `few` for
  2–4, 22–24…; `many` for 0, 5–20, 25–30…; `other` as the fallback. Every form
  must exist; the gate checks that.
- The count is substituted into `{count}` by `i18n::tn` (and into the named
  arguments it is given). Every form of a key whose English carries `{count}`
  must carry it too — the gate compares the placeholder sets of the key and of
  each form, and a form without it would silently drop the number. A plural
  record whose English has no `{count}` (`Starting over replaces the finished
  file on disk.`) legitimately has none.
- Counts that English writes with a plural word use a plural record even when
  the English forms are identical. Counts that English spells without agreement
  (`{files} files` in a statistics row) stay a plain `t_with` string, so English
  remains byte-identical and Russian carries its own wording
  (`{size} · файлов: {files}`).

## Placeholders

They are never translated, renamed, reordered by name, duplicated or dropped.

- **Slint (fluid syntax)**: `{}` takes the next positional argument, `{0}`,
  `{1}`, … address arguments explicitly. A translation may reorder them with
  explicit indices; the gate compares the set of positional indices of the key
  and of the value, so nothing can be lost. Arguments are only passed when the
  `@tr` call has them.
- **Rust**: named placeholders such as `{name}`, `{count}`, `{e}`, `{size}`,
  `{path}`, `{dir}`. The gate compares the named placeholders of the key and of
  every plural form.

Rules around the values filled in:

- Errors are passed as one pre-rendered string: `let e = format!("{e:#}");` and
  then `t_with("Could not export: {e}", &[("e", e)])`. The wrapper is
  translated, the error chain is not.
- Paths, file names, host names, browser names, category and queue names the
  user chose, and OS/engine wording are data: they are never translation keys
  and never translated.
- Units that the Rust formatters put into table cells stay Latin: `B`, `KB`,
  `MB`, `GB`, `KB/s`, `fps`, `kbps`, `%` — the same forms `rows::bytes` and the
  rest of the UI print. A unit written inside a translated sentence may use the
  Russian abbreviation (`{secs} с`, `{count} мин`). `.0` decimals and dates stay
  as they are.
- Product names (`Prism`, `Crazy Diamond`, `FFmpeg`, `yt-dlp`, `Hugging Face`,
  `SOCKS5`, `Firefox`) keep their spelling.

## No private-use glyphs

Never put a Private Use Area code point (U+E000..U+F8FF — Nerd Font and icon-font
glyphs such as `\u{f019}`) into a key or a value. The catalogs are text: the UI
font of a given system may not render the glyph, it would show a blank box in one
language and not another, and screen readers announce nothing useful. Icons are
set from code and from the Slint sources' own properties, never through a
translation. The gate fails on any PUA code point in either catalog.

## Supported languages

`i18n::LANGUAGES` is the single list of what the Settings page offers and what
locales are recognised:

| Code | Name | Notes |
|---|---|---|
| `""` | System default | Resolves `sys_locale`, then `i18n::resolve_locale`; unknown locales fall back to `en`. |
| `en` | English | Source language; `en.json` holds the plural records. |
| `ru` | Русский | Full catalog; `ru.json` holds static strings and plural objects. |

The gate requires a non-empty `translations/<code>.json` for every non-empty
code in that list; the empty code is the system default, not a language, and has
no catalog of its own.

### Adding a language

1. `translations/<code>.json`: copy `ru.json`, keep every key byte for byte, and
   translate the values. Plural forms follow the categories of the new language;
   fill in the forms the gate requires (see “Plural records” above).
2. Add `("<code>", "Its own name")` to `i18n::LANGUAGES` in `src/i18n.rs`. The
   Settings page and the locale resolver pick it up from there.
3. Add the code to `plural_forms()` in `build_utils/po.rs` so the generated PO
   header declares that language's gettext plural rule (Russian's
   `nplurals=3; plural=(…)` is there as the model; an unknown code gets
   `nplurals=2; plural=(n != 1);`).
4. Extend `i18n::plural_category` in `src/i18n.rs` if the language's categories
   differ from English's `one`/`other`: an unknown language maps every count to
   `other`, which is only correct for languages with a single plural form.
5. Run `CXX=… cargo test -p crazy-diamond`: the catalog gate checks the new
   catalog for missing keys, placeholder mismatches, incomplete plural forms,
   private-use glyphs and empty catalogs, and the PO tests cover the header.
6. Switch the language in Settings › General and walk through the windows; the
   phrase-by-phrase result is the review that no test can do.

## Where the gate lives

`i18n::tests::slint_and_rust_keys_exist_with_valid_shapes_and_placeholders`
(in `src/i18n.rs`) scans `ui/*.slint` for `@tr` keys and `src/*.rs` for
`t`/`t_with`/`tn` keys, then checks every key against `ru.json` (and the plural
keys against `en.json` too). Its helpers have unit tests of their own, so a
scanner that stops finding keys fails loudly instead of passing vacuously.

## Attribution

The initial `ru.json` and `en.json` catalogs are derived from
[FortoGraphy/prism-download-manager](https://github.com/FortoGraphy/prism-download-manager)
(`app/src/locales/ru.json` and `app/src/locales/en.json`), licensed under the
MIT License:

```
MIT License

Copyright (c) 2026 Jan Sechovec and Prism contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
