# Translations

This directory holds the translation catalogs for Crazy Diamond. Each catalog is
a flat JSON object whose keys are the English source strings from the Slint UI.

## Format

- **Keys**: source English strings exactly as they appear in `ui/*.slint`
  (`@tr("...")`). Do not translate or reword keys; they are the lookup keys.
- **Static strings**: a plain JSON string value.
- **Plurals**: a JSON object with plural categories. `en.json` contains only
  plural records and uses `one` / `other`. `ru.json` contains static strings and
  Russian plurals with `one` / `few` / `many` / `other`.
- **`en.json`** is the source-English plural catalog. Its static strings live in
  the Slint sources and are not duplicated there; only plural records are kept,
  because Slint needs English plural forms at runtime.
- `ru.json` is the Russian catalog (static strings plus plural objects).
- Catalogs other than `en.json` are converted to gettext `.po` files by
  `build_utils/po.rs` and bundled into the binary; plural objects stay in Slint
  translation lookups and are omitted from the `.po`.

## Rules

- **Placeholders**: preserve every `{name}` placeholder exactly (`{count}`,
  `{files}`, `{total}`, `{done}`, ...). Do not rename, drop, or duplicate
  placeholders.
- **No PUA characters**: never use Private Use Area code points (U+E000..U+F8FF)
  or icon-font glyphs in translation text. The UI font may not render them and
  they break accessibility. Use regular text only.
- **Adaptation**: translate naturally for Russian rather than word-for-word.
  Keep the Prism/Crazy Diamond product names and technical terms that users
  expect, match the UI tone, and keep each string concise enough to fit its
  control. Plural forms must use the correct Russian category (`one` for 1, 21,
  31...; `few` for 2-4, 22-24...; `many` for 0, 5-20, 25-30...; `other` as the
  fallback).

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
