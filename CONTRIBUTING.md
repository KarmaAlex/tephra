# Contributing to Tephra

Bug reports, fixes, features, themes and documentation are all welcome. For a larger feature or a
change of behaviour, open an issue first, so the approach is agreed before you write the code.

## Get it running

You need [Rust through rustup](https://rustup.rs) (`rust-toolchain.toml` pins the version) and
Node.js with npm, which builds the embedded JavaScript bundles once.

On Linux, install the development packages as well (clang compiles the C code in the WebAssembly plugins):

```sh
# Arch
sudo pacman -S --needed base-devel clang libxcb libxkbcommon-x11 wayland fontconfig
```

```sh
# Debian, Ubuntu
sudo apt install build-essential clang pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev
```

Then:

```sh
make build
target/release/tephra <vault folder or note.md>
```

`make help` lists all targets. On Windows, see [packaging/README.md](packaging/README.md#windows).

Try changes on a copy of your vault, not on the only one you have.

## Find your way

| To | Read |
|---|---|
| Learn how the code is organised | [docs/architecture.md](docs/architecture.md) |
| Run or write tests | [docs/testing.md](docs/testing.md) |
| Add or change a feature (every feature is a plugin) | [docs/plugins.md](docs/plugins.md) |
| Write a plugin outside the app | [docs/external-plugins.md](docs/external-plugins.md) |
| Write a theme or change the theming | [docs/themes.md](docs/themes.md) |
| Change anything a user can see | [docs/ui-conventions.md](docs/ui-conventions.md) |
| Check speed and memory | [docs/performance.md](docs/performance.md) |
| Upgrade GPUI, or work around a bug in it | [docs/gpui-workarounds.md](docs/gpui-workarounds.md) |
| Build an installable package | [packaging/README.md](packaging/README.md) |

## Rules that always hold

- **No Electron and no bundled browser.** The stack is Rust and GPUI.
- **Never write to `.obsidian/`.** The app's own files go in `.tephra/`.
- **Never lose or alter a note.** Opening and saving a note without edits leaves it identical, byte
  for byte. Saves are atomic, and a file that changed on disk is reloaded or reported as a conflict,
  never overwritten.
- **Other apps edit the vault too.** Changes made by sync tools and other editors are picked up, and
  `*.sync-conflict-*` files are shown clearly.
- **Obsidian compatibility wins.** When a real vault and an assumption in the code disagree, the
  code is wrong.
- **`crates/core` has no interface code**, so other front ends stay possible.
- **Stay within the [performance targets](docs/performance.md).**
- **Never commit vault data.** Fixtures and reports are gitignored.

## Code

- Match the code around you. Comments explain why, not what.
- Log with `log::{error, warn, info, debug}!`; the levels are defined at the top of
  `crates/app/src/logging.rs`. Log file names, paths, ids, counts and I/O errors. Never log note text,
  search queries, URLs or setting values, nor messages that quote them.
- Code that works around a bug in GPUI or gpui-kit gets an entry in
  [docs/gpui-workarounds.md](docs/gpui-workarounds.md) that says when it can be removed.
- Update the documentation in the same change: the plugin API in `docs/plugins.md`, theming in
  `docs/themes.md`, new modules in `docs/architecture.md`.

## Commits and pull requests

1. Work on a branch, in small commits that each pass `make test`.
2. Write commit messages as [Conventional Commits](https://www.conventionalcommits.org): `feat:`,
   `fix:`, `perf:`, `docs:`, `refactor:`, `test:`, `build:` or `chore:`, with a `!` or a
   `BREAKING CHANGE:` footer for a breaking change. They decide the next version number and become the
   changelog, so describe what changes for the user.
3. Open a pull request against `main` that says what changes and how you tested it, with a
   screenshot if it is visible.

Code written with an AI assistant is held to the same standard: understand it, test it, and be ready
to explain it. Assistants get their instructions from [AGENTS.md](AGENTS.md).

## Releases

Never change `version` in `Cargo.toml` by hand. [release-plz](https://release-plz.dev)
keeps a release pull request open with the version bump and the `CHANGELOG.md` entries taken from the
commits; edit the changelog there if an entry needs rewording. Merging it tags `vX.Y.Z` and creates
the GitHub Release, and CI builds and attaches the packages. Nothing is published to crates.io.

## License

Contributions are released under the [MIT license](LICENSE) of the project.
