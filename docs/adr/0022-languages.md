# 0022: Languages of the interface

Accepted, 2026-12-23.

## Decision

The window speaks English, Russian and Ukrainian. Settings > General > Language offers those
and System, the default, which takes the display language of Windows and falls back to
English. A change shows at once.

The English text stays in the code, where it is used, and is the key:

```rust
tr("Delete chat")
tr!("{model} runs on {server}.", model = name, server = host)
count!(n, "1 model", "{n} models")
```

`crates/litebrisk-llm/src/text/ru.rs` and `uk.rs` are sorted lists of pairs, English and
translation. A phrase with a count has its forms in one entry, separated by `|`: one, few,
many. Values are put into the phrase by name, so a translation can order them its own way.
Numbers with a fraction get a decimal comma outside English.

A test reads the sources and fails when a phrase has no translation, when a translation has
no phrase, or when the two do not name the same values. English is what shows if a phrase
is missing all the same.

## What stays English

- What is written for someone else: the problem report (it becomes a GitHub issue), the
  answers of the local APIs, logs.
- The details of an error, after the colon: they come from the libraries, from llama.cpp
  or from Windows, which words its own in its display language.
- The text of the license, the credit line and the names of models, files and environment
  variables.
- The setup, for now.

The window shown when the data folder cannot be opened comes before the settings are read, so
it follows Windows.

The names of new projects are stored in the language of the moment; they are the user's
from then on.

## Rejected

- Fluent (`fluent-bundle`): made for grammars and tools this app does not need, nine more
  crates, and identifiers in the code in place of the words on screen.
- gettext `.po` files: the same idea as here, plus a parser, a build step and external
  tools to extract the phrases.
- Translations at each place of use: checked by the compiler, but three times the text in
  the code, and nobody can translate it without reading the code.

## Failure modes

- Changing an English phrase orphans its translations. The test says so.
- A longer translation does not fit a fixed width. Fixed widths are for numbers only;
  screens are looked at in Russian, the longest of the three.
- A display language of Windows that is not one of the three: English.
