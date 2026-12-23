# Performance

How fast Loom is, how that was measured, and what was decided from it. Figures are from 24 December 2026, on Windows 11 with an 8-core laptop at 2.1 GHz and 32 GB of memory. They are medians of 3 rounds, with the programs run in turns on a quiet machine. "Before" is Loom as it was after the clean-up phase. Other computers give other figures, so compare only figures measured side by side.

## Results

| Action | Before (ms) | After (ms) |
|---|---|---|
| 1 MB response: from Send to shown | 94 | 78 |
| 10 MB response: from Send to shown | 413 | 314 |
| 100 MB response: from Send to shown (first 10 MB) | 398 | 318 |
| 100 MB response: longest frame | 23.5 | 11.9 |
| 100 MB response: longest time spent on one message | 9.4 | 5.6 |
| 100 MB response saved to a file | not possible | 1,521 |
| Search for a word in a 10 MB response | 21 to 31 | 4 to 10 |
| Type a letter in a 5 MB JSON body, whole frame | 3.0 | 2.4 |
| Format a 5 MB JSON body, on the UI thread | 183 | 115 |
| Format a 5 MB JSON body, in the background | 153 | 123 |
| Frame with 5,000 requests open in the sidebar | 25 | 24 |
| Read a Postman file with 5,000 requests | 52 | 42 |
| Open the command palette | 4.4 | 3.1 |
| Start with an empty profile, before the first frame (10 rounds) | 56 | 52 |
| Start with 50 tabs and 5,000 requests, before the first frame (10 rounds) | 168 | 138 |
| Close with 50 tabs and a 5 MB body | 73 | 56 |

| Program | Before | After |
|---|---|---|
| `loom.exe` | 27.4 MB | 42.7 MB |
| Time to the first window | 42 ms | 41 ms |
| Idle, private memory | 150 MB | 145 MB |
| Idle, processor time in 3 seconds | 0 to 31 ms | 0 ms |
| Highest memory while a 100 MB response arrives | 180 MB | 182 MB |

The time to the first window is for a program that ran before; the first start after a reboot also reads the program from disk. Memory while a response arrives is the same for 10 MB and 100 MB, whether or not the body is saved to a file. Most idle memory belongs to the graphics driver and the fonts.

Every frame of a 100 MB response stays under 32 ms, which was the goal. No action became slower beyond the differences between two rounds of the same program.

## What changed

**Speed instead of size.** Release builds used `opt-level = "z"`, which favours a small program. Three levels were compared:

| Level | `loom.exe` | `loom-cli.exe` | Build of the benchmark program | Search in 10 MB | Longest frame, 100 MB response | 10 MB response shown |
|---|---|---|---|---|---|---|
| `z` | 27.4 MB | 11.9 MB | 22 min | 21 to 31 ms | 23.5 ms | 413 ms |
| `s` | 31.0 MB | 13.8 MB | 25 min | 21 to 28 ms | 18.1 ms | 404 ms |
| `3` | 42.7 MB | 20.4 MB | 23 min | 4 to 9 ms | 14.7 ms | 324 ms |

Loom uses `3`. The build times come from a slow disk with other work going on, and only show that the level hardly matters for them. Link-time optimisation, one codegen unit, stripped symbols and `panic = "abort"` stay as they were.

**Syntax definitions load early.** The first editor that was drawn had to load them, which took about 10 ms of that frame on a warm disk cache and up to 100 ms on a cold one. A thread now loads them at start. Highlighting itself was never a problem: it stops after 8 ms in each frame and goes on in the next.

**Large responses go to a file.** Loom keeps the first 10 MB in memory for the viewer. "Send again and save" writes the whole body to a file in pieces, so memory does not grow with its size. A cancelled or failed download leaves no file behind.

**Two time limits.** Connecting may take 15 seconds; the whole request has the limit from Settings. A dead address therefore fails early, even if the request may take minutes. Idle connections are closed after 90 seconds, the default of the HTTP library. That suits a tool where the next request comes within a minute or not at all.

**Fewer copies.** A collection run with many iterations shares its requests instead of copying each one again.

## Known limits

- Formatting a 5 MB body holds the window for about a tenth of a second, while the editor takes in the new text.
- Importing 5,000 requests holds it for about a fifth of a second, while they are written to the database.
- `git config` takes 60 ms at start. It runs off the UI thread.

## Measure again

```sh
LOOM_BENCH_DATA=<folder> cargo test --release -p loom --bin loom app::boot::bench -- --ignored --nocapture --test-threads=1
```

The folder may be empty, or hold a copy of a `loom.db`; the benchmarks work on a copy of it. On Windows, `scripts/measure.ps1 -Program <loom.exe>` measures size, time to the first window and idle memory with a temporary data folder, and removes the folder and its key afterwards.

Frames are drawn without a window or graphics card. They cover building the view, layout, and preparing what is drawn, but not the time the graphics card needs.
