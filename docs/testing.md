# Testing

| Command | Runs | Needs |
|---|---|---|
| `make test` | Unit and fixture tests of the whole workspace | |
| `make export-check` | Every note of the fixture vault through PDF export | A fixture vault |
| `make ui-smoke` | The scripted UI tests, one after another | A display |
| `make test-all` | All of the above | Both |

`make test` works in a fresh clone, without a vault or a display, and needs the network the first
time. After it has run once, `cargo test --release -p tephra <name>` runs a single test. Without the
JavaScript bundles it builds, the app doesn't compile, and without the plugins, their tests are skipped.

`make test` has to pass before every commit. Run the UI tests that cover the part you changed, and
`make test-all` before a pull request that touches the editor or the workspace. The UI tests open
windows for a moment and need the keyboard focus, so don't type while they run.

## Fixture vault

Some tests run over a real vault, given by `VAULT=<vault>` or found at `~/dev/vault-fixture`.
Without one they are skipped and pass. Any vault works, and one with a lot of math, callouts and
embeds finds the most. It is never committed. A test must not depend on what is in it: cover the
behaviour itself with a small vault that the test creates.

## Scripted UI tests

A UI test in `tests/ui/` is a shell script that creates a small vault in a temporary folder, runs the
release binary with `TEPHRA_SCRIPT=<file>`, and checks what the app prints and what it wrote to disk.
The script sends real input through GPUI's dispatch, one command per line:

```
wait 900
key ctrl-f
type cat
key enter
state
quit
```

The commands are listed at the top of [`crates/app/src/script.rs`](../crates/app/src/script.rs).
[`tests/ui/find.sh`](../tests/ui/find.sh) is a short complete example.

- **Click by name.** Elements marked with `script::probe` are clicked with `clickk <key>`, which
  keeps working when the layout changes. Use pixel coordinates only inside a note.
- **Wait for a condition** (`waittext`, `waitgraph`) where there is one. A fixed `wait` that is too
  short fails on a slower machine.
- **Isolate the run.** Scripted runs leave the list of recent vaults alone. Set `TEPHRA_CONFIG_DIR`
  to a temporary folder if the test reads or writes per-user settings.
- **Add the test** to the list in the `ui-smoke` target of the `Makefile`.

`shot <path.png>` saves a picture of the app's window. This works on KDE Plasma with Wayland, after
`make build` and running `tools/winshot/install.sh` once.

## Environment variables

| Variable | Effect |
|---|---|
| `TEPHRA_SCRIPT=<file>` | Runs a UI script |
| `TEPHRA_BENCH=1` | Runs the typing benchmark |
| `TEPHRA_CONFIG_DIR=<dir>` | Replaces the per-user config folder |
| `TEPHRA_DATA_DIR=<dir>` | Replaces the folder for file recovery snapshots |
| `TEPHRA_NO_WORKSPACE=1` | Neither restores nor saves the open tabs |
| `TEPHRA_LOG=<file>`, `TEPHRA_LOG_LEVEL=<level>` | Where the log goes and how much it holds |
| `TEPHRA_TIMING=1` | Prints timings and file watcher events |
