# Performance

Tephra aims for Obsidian's functionality at a fraction of its memory and start-up time, so
performance is a feature with a budget. A change that breaks a target below needs a measured
reason. Update the numbers here when a change moves them.

## Measuring

```sh
make perf                      # idle memory, cold start, typing, search and indexing
VAULT=<vault> make perf        # the same on a real vault
make perf-obsidian             # adds Obsidian on the same vault, in an isolated profile
```

Without `VAULT`, a synthetic math-heavy vault is generated. Raw results go to `reports/`
(gitignored) as JSONL. `TEPHRA_BENCH=1` runs only the in-app typing benchmark. Compare the medians
of alternating runs of both builds: a single run is too noisy for small differences.

Run `make perf` for any change to the editor, the parser, the index, the tab row or the sidebars.

## Method

Reference hardware: **Ryzen 7 7735HS + RTX 4050 Laptop GPU (6 GB), 16 GB RAM, Arch Linux,
KDE Wayland**. Baseline: **Obsidian 1.15.1 (Electron 43)** on the same machine, isolated
profile, vault open with the heaviest math note displayed. Memory is summed over the whole
process tree (RSS double-counts shared libraries; PSS splits them; USS is private only).
Cold start is exec → note visible and interactive, warm page cache, with only that note open
(`make perf` sets `TEPHRA_NO_WORKSPACE=1`, so no saved tabs are restored — as in the Obsidian
baseline run).

## Targets

| Metric | Target |
|---|---:|
| Idle memory, vault open, heaviest math note | ≤ 50% of Obsidian's RSS (≤ ~475 MiB RSS, ≤ ~300 MiB PSS) |
| Cold start to interactive | < 1.5 s |
| Typing frame work per keystroke in a ~20 KB math-heavy note (~200 formulas, 13 images) | < 16 ms |
| Full-text search across the vault | < 100 ms |
| Full vault index (then incremental) | < 2 s |

## Current numbers

From the latest `make perf` run on the reference machine, math-heavy note open:

| Metric | Obsidian baseline | Tephra | Target |
|---|---:|---:|---:|
| Idle RSS / PSS | 938–979 / 590–631 MiB | **242 / 227 MiB** (~25% / ~37% of Obsidian RSS/PSS) | ≤ ~475 / ~300 MiB ✓ |
| Cold start | ~2–4 s | **0.49 s** | < 1.5 s ✓ |
| Typing, plain text p50 / p95 / max | — | **7.2 / 9.3 / 10.0 ms** | < 16 ms ✓ |
| Typing inside a formula p50 / max | — | **6.6 / 8.4 ms** | < 16 ms ✓ |
| Search p50 / max | — | **0.25 / 6.2 ms** | < 100 ms ✓ |
| Full index | — | **32 ms** | < 2 s ✓ |

Related measurements on the same machine: graph view with attachments (1,630 nodes /
1,285 edges) builds in 1.3 ms and settles in ~2.5 s (Barnes–Hut, 2–3 ticks per frame only
while settling); PDF export of the math-heavy note (12 pages, ~200 formulas) takes ~1.5 s
and runs in the worker process, so the app's memory does not move.

### Logging

Logging costs nothing measurable. Medians of alternating runs (12 idle, 6 typing) on a
math-heavy note, without a log file and with one at the default and debug levels:

| Metric | No log file | Info (default) | Debug |
|---|---:|---:|---:|
| Cold start | 426 ms | 431 ms | 428 ms |
| Idle RSS / PSS | 250.4 / 193.4 MiB | 250.8 / 193.8 MiB | 250.5 / 193.5 MiB |
| Typing, plain text p50 / p95 | 5.4 / 6.6 ms | 5.2 / 6.4 ms | 5.1 / 6.6 ms |
| Typing inside a formula p50 / max | 5.9 / 9.4 ms | 5.9 / 9.3 ms | 5.8 / 9.4 ms |
| Search p50 / max | 0.30 / 8.3 ms | 0.31 / 8.3 ms | 0.31 / 7.8 ms |
| Full index | 44 ms | 45 ms | 45 ms |
