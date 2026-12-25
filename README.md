# 英雄出裝指南

A small Traditional Chinese desktop viewer for League of Legends builds.
**大亂鬥** (ARAM, 隨機單中大亂鬥) is the default. Search by localized name
or Data Dragon ID (e.g. `阿璃` or `Ahri`), choose a champion and press **查詢**.
Switch to **積分** for ranked builds and choose a lane. The lane selector
is hidden in ARAM. The heading identifies the displayed
result even if the controls change. **重新整理** fetches a fresh build for the
current selection; **更新英雄名單** updates the roster independently.

The dark dashboard pairs the champion portrait with win rate, pick rate and
games played. Numbered skill chips show each level. The left column shows
starting items, boots, the ordered core build and alternatives for slots 4–6.
The right column shows both rune paths, stat shards and summoner spells.

## Windows

Install stable Rust with rustup (MSVC target), Visual Studio Build Tools with
**Desktop development with C++**, and the Windows SDK. From this directory:

```powershell
cargo test --locked
cargo build --release --locked
.\target\release\lol-build-tool.exe
```

The Windows Actions workflow also publishes the standalone executable. No
WebView or external UI files are needed. The default font is Microsoft
JhengHei UI; install the Windows Traditional Chinese supplemental fonts if
needed. On Linux, use the same Cargo commands, a C linker, an X11 or Wayland
desktop and Noto Sans CJK TC (`fonts-noto-cjk` on Debian/Ubuntu);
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

`src/source/icons.rs` fetches only the displayed build's Data Dragon PNGs.
It uses the champion ID, numeric item IDs and localized rune and summoner
spell indexes. Older name-only builds still work; their items are matched
against the Traditional Chinese item catalog. PNGs and compact indexes live
under `icons/<version>/` beside the JSON cache. Update the roster to switch
to a new Data Dragon patch. Missing icons never block the text results.

## Footprint

Slint with winit and only the CPU software renderer avoids a browser process,
GPU renderer and JavaScript runtime. Slint 1.19 uses Swash for system fonts
instead of eagerly processing all glyph outlines in a large CJK font.
Short-lived workers fetch builds and icons; Slint loads the small PNGs by
file path. No game artwork is embedded. At 100% scaling a 960 × 880 32-bit
surface uses about 3.2 MiB. A 64 × 64 RGBA item costs 16 KiB and a
256 × 256 rune costs 256 KiB decoded. Buffers, fonts, executable pages
and TLS add overhead.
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
