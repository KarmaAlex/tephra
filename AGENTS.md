# AGENTS.md

Instructions for coding agents working on Tephra, a native (Rust + GPUI) notes app that opens
Obsidian vaults in place.

**Read [CONTRIBUTING.md](CONTRIBUTING.md) before changing anything.** Its rules, code conventions and
commit format apply to you as they do to everyone else. Then read what the task touches:

| Task | Read first |
|---|---|
| Finding the right module | [docs/architecture.md](docs/architecture.md) |
| Creating or changing an external (WebAssembly) plugin | [docs/external-plugins.md](docs/external-plugins.md), `crates/plugin-api`, `plugins/charts` |
| Creating or changing a built-in plugin | [docs/plugins.md](docs/plugins.md), `crates/app/src/plugins/api.rs` and `mod.rs` |
| Creating or changing a theme or snippet | [docs/themes.md](docs/themes.md), `crates/app/src/theme.rs` |
| Anything visible | [docs/ui-conventions.md](docs/ui-conventions.md), including its checklist |
| Editor, parser, index, or anything drawn while typing | [docs/performance.md](docs/performance.md) |
| Tests | [docs/testing.md](docs/testing.md) |
| Upgrading GPUI or gpui-kit, or working around them | [docs/gpui-workarounds.md](docs/gpui-workarounds.md) |
| Packages and releases | [packaging/README.md](packaging/README.md) |

## Commands

```sh
make build                              # app, plugins and screenshot tool; builds the JS bundles if missing
make test                               # before every commit
cargo test --release -p tephra <name>   # one test
tests/ui/<name>.sh                      # one UI test; needs a display and `make build` first
make perf                               # memory, start-up, typing, search
```

## Working rules

- UI tests run the binary in `target/release`, so rebuild before running them.
- UI tests share the screen and the keyboard focus. Run them one at a time.
- Never run the app or a test on the user's real vault. Create one in a temporary folder and set
  `TEPHRA_CONFIG_DIR` to a temporary folder too.
- Never put content from a user's vault in code, tests, commits, logs or screenshots.
- Say which tests you ran and which you could not. Don't report a performance effect you haven't
  measured.
- Keep the documentation current in the same change. New guidance that is useful to people goes in
  `CONTRIBUTING.md` or `docs/`, and only what is specific to agents goes here.
