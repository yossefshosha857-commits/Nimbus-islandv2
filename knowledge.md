# Working on Nimbus Island

A native Rust overlay for Windows. One layered window, workers with channels, no web view.

## Read only what you need

- `DEVELOPMENT.md` has a table of what each file in `src` does. Start there, then open only those files.
- `README.md` is for users and long. Do not read it for code questions.
- Never read `target`, `dist`, `assets`, `.cloud-attachments`. They hold builds, pictures and old texts.

## Rules

- Every new feature gets a switch in the settings, and costs nothing when it is off or during a game.
- Every text exists twice: `l.t("English", "Arabic")`. An Arabic line does not begin with a Latin word, or it is shown the wrong way round.
- Pages are compact: few words, signs instead of labels, one card style, nothing nested in a card.
- Something that was written is never lost, also when the island closes.
- `icon::NOTE` is a musical note. For writing use `icon::EDIT`.
- New logic gets a small unit test. Check with `cargo test --offline`.
- Files are UTF-8 without BOM, with LF line ends. Comments are plain English sentences.
- No new dependencies. Downloads are checked by exact size and SHA-256, see `fetch` in `voice.rs`.
- The user requests automatic local installation of each completed Nimbus app update on this PC after tests and packaging pass. Back up the existing installation and settings, install the new local build, restart Nimbus and verify the installed binary and settings. No repeat prompt is needed unless the user changes this preference.
- Do not change the version number without being asked.
