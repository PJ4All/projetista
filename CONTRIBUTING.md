# Contributing to Projetista

Thank you for helping! Projetista is a tool *for* network designers, so feedback from people who use it daily matters most.

## Reporting a problem

Open an issue with:

- what you did, what you expected and what happened;
- the version (`projetista --version`) and your operating system;
- for a drawing in the wrong place: the *"How it was located"* steps (copy them from the panel), and if possible a small DXF that shows the problem.
  **Remove anything confidential** first: client names, addresses, real coordinates if needed.

## Development

```sh
git clone https://github.com/PJ4All/projetista
cd projetista
cargo run                     # opens the interface (http://127.0.0.1:7878)
cargo test                    # unit tests
cargo fmt                     # formatting
cargo clippy --all-targets -- -D warnings
```

The interface is plain HTML/CSS/JS in `src/ui/`, embedded into the binary at build time. There is no Node toolchain or bundler.

To see a change:

| You changed | In the browser (`cargo run`) | In the desktop app |
|---|---|---|
| `src/ui/` | reload the page, nothing to compile | `cargo run -p projetista-app` |
| Rust code | `cargo run` again: it takes the place of the one that is open | `cargo run -p projetista-app` |

`cargo build` builds both programs, in `target/debug`; `cargo build --release` puts them in `target/release`, another folder. Without the system web view, add `-p projetista` to build only the first.

### Browser test

```sh
cargo run -- ui --no-browser &
node tests/e2e/ui.js                       # needs Playwright with Chromium
node tests/e2e/ui.js http://127.0.0.1:7878 shots/   # also saves screenshots
```

## Guidelines

- **Keep it simple for non-technical users.** Ask for input only when nothing automatic works, and explain errors in plain words with a suggested action.
- **Texts:**
  - every text in the interface goes in `src/ui/i18n.js`, in **both** `en` and `pt`;
  - server errors that the interface shows start with a code (`ADDRESS_NOT_FOUND: …`) and have a matching `err.CODE` translation;
  - steps of the location pipeline have a `step.key` translation.
- **No new heavy dependencies.** The binary should stay small and start instantly.
- **Tests:** add a unit test for parsing, geodesy and location logic changes. Run the browser test for interface changes.
- Code, comments and commit messages are in English.

## Pictures

The pictures of the program on the site and in the README are taken on GitHub: change something in `tools/site-images` on a branch, and the *Images* workflow commits new ones to it.

## Releasing

Change the version number in `Cargo.toml`, `app/Cargo.toml` and `app/tauri.conf.json`, add the changes to `CHANGELOG.md`, and merge to `main`.
The release workflow sees a version with no release yet, creates the `vX.Y.Z` release and attaches the installers and the command-line programs.
Pushing a `vX.Y.Z` tag also works.

## License

By contributing, you agree that your contributions are licensed under the GNU GPL v3.0 or later, the license of this project.
