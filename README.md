# 英雄出裝指南

A small Traditional Chinese desktop viewer for League of Legends builds.
**大亂鬥** (ARAM, 隨機單中大亂鬥) is the default. Search by localized name
or Data Dragon ID (e.g. `阿璃` or `Ahri`), choose a champion and press **查詢**.
Switch to **積分** for ranked builds and choose a lane. The lane selector
is hidden in ARAM. The heading identifies the displayed
result even if the controls change. **重新整理** fetches a fresh build for the
current selection; **更新英雄名單** updates the roster independently.

## Windows

Install stable Rust with rustup (MSVC target), Visual Studio Build Tools with
**Desktop development with C++**, and the Windows SDK. From this directory:

```powershell
cargo test --locked
cargo build --release --locked
.\target\release\lol-build-tool.exe
```

The Windows Actions workflow also publishes the standalone executable. No
WebView or external UI files are needed. Install Traditional Chinese fonts
(e.g. Microsoft JhengHei) if the system lacks CJK glyphs. On Linux, use the
same Cargo commands, a C linker, an X11 or Wayland desktop and CJK fonts;
run `target/release/lol-build-tool`.

## Data and cache

`Source::build` in `src/source.rs` handles cache lookup and calls OP.GG's
`lol_get_champion_analysis` over JSON-RPC (JSON or SSE). OP.GG requires a
position even for ARAM, so the source always sends `mid` for ARAM; the
position does not affect ARAM stats. The roster comes from Data Dragon (`zh_TW`).
`src/source/repr.rs` reads the positional text without evaluating it. To
exercise both public services explicitly, run
`cargo test live_ahri -- --ignored --nocapture`. Normal tests are offline:
they use a recorded ranked response and a constructed ARAM example in
`tests/fixtures/`. The ARAM values illustrate the response shape, not live stats.

The app reads timestamped JSON in `%LOCALAPPDATA%\lol-build-tool` on Windows
or `$XDG_CACHE_HOME/lol-build-tool` (default `~/.cache/lol-build-tool`) on
Linux. `champions.json` is independent of the build cache. Builds are keyed
by champion, game mode and position (e.g. `Ahri-aram-mid.json` and
`Ahri-ranked-mid.json`). Old files without a mode are ignored.
Cache misses fetch once; hits do not expire. Refresh after
patches. A failed request does not overwrite a cached result. The first use
of an uncached selection requires Internet access. No account, key, game
client, daemon or polling is involved.

## Footprint

Slint with winit and only the CPU software renderer avoids a browser process,
GPU renderer and JavaScript runtime. Blocking ureq calls and disk access run
on short-lived workers, not in the UI event loop. Only the roster and current
result are needed in memory. At 100% scaling an 820 × 900 32-bit surface
uses about 2.8 MiB; buffers, fonts, executable pages and TLS add overhead.
The Windows goal is under 50 MB, not a hard limit. For a comparable reading,
launch the release executable, load a build, let the worker finish and run:

```powershell
Get-Process lol-build-tool | Select-Object WorkingSet64, PrivateMemorySize64, PeakWorkingSet64
```

These are bytes: resident working set (including shared pages), private
committed memory and peak resident working set. Record DPI and font settings;
scaling to 200% quadruples the pixel count.

## Limitations

OP.GG's text layout and champion aliases are not a stable schema. Changes
can require updating the parser or ID mapping. A dash means a field was
unavailable. Win rate, pick rate and games are OP.GG summary averages, not
the performance of an individual item combination. Low-sample lanes may
have no recommendations. This is an unofficial viewer, not a game overlay.
