# 英雄出裝指南

A small Traditional Chinese desktop viewer for League of Legends builds.
**大亂鬥** (ARAM, 隨機單中大亂鬥) is the default. Click a champion in
**英雄排行** or open a mode directly to use the first champion in the roster.
Switch to **積分** for ranked builds. Changing lanes loads the build automatically. The lane selector
is hidden in ARAM. The heading identifies the displayed
result even if the controls change. **重新整理** fetches a fresh build for the
current selection; **更新英雄名單** updates the roster and Mayhem rankings.

**英雄排行** opens at startup with [OP.GG 大混戰](https://op.gg/zh-tw/lol/modes/aram-mayhem)
ranks, tiers and Traditional Chinese names. Only the parsed list is cached
(`opgg-tiers.json`, 24 hours). If loading or validation fails, **aramgg（國服資料）**
shows the fallback sorted by tier and descending win rate. Click a row to load that champion's ARAM build.

The dark dashboard pairs the champion portrait with win rate, pick rate and
games played. **出裝** pairs core and starting sets on the left with
alternatives for slots 4–6 and up to three boots in the middle. Scroll down
for runes and shards. Summoner spells appear on the right, above the
independently scrollable ARAM augment ranking.
Reported OP.GG or Mayhem sequences appear first. When Mayhem reports
individual items rather than sets, additional rows show possible combinations,
not measured builds: popular items replace the third core slot, and
starting components from their Data Dragon recipes fit the 1,400 gold budget.
Without alternatives, the app extends OP.GG's core with each fourth-slot choice.
Use **重新整理** to get these choices for older cached builds.

In ARAM, **強化符文** opens a scrollable
list of icons, grades and names. Combine **全部 / 銀 / 黃金 / 稜鏡** with
**搜尋強化符文** to narrow the list. Scroll back to the top to restore
the full portrait and stats. Tabs remain available while scrolling.
Switching to ranked returns to **出裝**.

### Augment grades and rarity

**大混戰** uses [aramgg's config](https://data.dtodo.cn/api/client/v1/config)
to select `data/{dataVersion}/champions/{champion_id}.json` and shows
`gamePatch` in the status. Lower `stats.tier` is better: **1 = S, 2 = A,
3 = B, 4 = C**. Within a tier, lower `stats.rank` comes first. Ahri's
16.24.5 data confirms all four tiers and `rarityName` confirms `rarity`
**0 = 銀, 1 = 黃金, 2 = 稜鏡**. Names come from OP.GG `zh_TW` by augment
ID, then the `zh_TW` names in `augment-icons.tsv`, then aramgg's name
only if neither translation exists. The TSV's optional fifth column is
`NameTra` from CommunityDragon's `kiwi.bin.json` resolved in the
[Traditional Chinese string table](https://raw.communitydragon.org/latest/game/zh_tw/data/menu/en_us/lol.stringtable.json).

If aramgg is unavailable, **一般大亂鬥** identifies the OP.GG fallback
and older cached builds. OP.GG's `lol_list_aram_augments` supplies tier and
performance, not letter grades or rarity. The app skips unnamed entries,
sorts by ascending tier then descending performance, and assigns **S** to
the top third of tier 3 (rounded up, including ties), **A** to the remaining
tier 3, **B** to tier 4 and **C** to tier 5 or higher. Tiers below 3, if
returned, also get **S**. Filtering never changes a grade.

The MCP tool with `apiName`, `imageUrl` and `tier` is `tft_list_augments`,
not LoL ARAM. Instead, `src/source/augment-icons.tsv` joins OP.GG `id` to
`AugmentPlatformId` in [CommunityDragon's ARAM data](https://raw.communitydragon.org/latest/game/maps/modespecificdata/kiwi.bin.json).
Its fourth column is `rarity`: 0 (omitted default) = 銀, 1 = 黃金, 2 = 稜鏡.
The snapshot includes legacy IDs from patches 16.12 and 16.9 that still
appear in OP.GG results. Unknown IDs appear under **全部** only.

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
ARAM also calls `lol_list_aram_augments` with the roster's numeric `key`.
The build and its localized augments refresh together in one cache entry.
Use **重新整理** to upgrade a previously cached ARAM build to Mayhem.
`src/source/repr.rs` reads the positional text without evaluating it. To
exercise the public services explicitly, run
`cargo test live_ -- --ignored --nocapture`. Normal tests are offline:
they use a recorded ranked response and a constructed ARAM example in
`tests/fixtures/`, plus `ahri-mayhem.json` trimmed from aramgg 16.24.5.

The app reads timestamped JSON in `%LOCALAPPDATA%\lol-build-tool` on Windows
or `$XDG_CACHE_HOME/lol-build-tool` (default `~/.cache/lol-build-tool`) on
Linux. `champions.json` is independent of the build cache. Builds are keyed
by champion, game mode and position (e.g. `Ahri-aram-mid.json` and
`Ahri-ranked-mid.json`). Old files without a mode are ignored.
Except for OP.GG rankings, cache misses fetch once and hits do not expire. Refresh after
patches. A failed request does not overwrite a cached result. The first use
of an uncached selection requires Internet access. No account, key, game
client, daemon or polling is involved.

`src/source/icons.rs` fetches the displayed build's Data Dragon PNGs.
Tier portraits load on demand and use 44 × 44 thumbnails.
Visible augment rows reuse cached PNGs, then try the Mayhem `iconUrl`.
For fallback icons, `augment-icons.tsv` maps platform IDs from
CommunityDragon's `game/maps/modespecificdata/kiwi.bin.json` to case-sensitive
OP.GG CDN stems and fallback CommunityDragon PNG paths. Unknown or unavailable
icons leave the grade badge and text intact.
It uses the champion ID, numeric item IDs and localized rune and summoner
spell indexes. Older name-only builds still work; their items are matched
against the Traditional Chinese item catalog. PNGs and compact indexes live
under `icons/<version>/` beside the JSON cache. Update the roster to switch
to a new Data Dragon patch. Missing icons never block the text results.

## Footprint

Slint with winit and only the CPU software renderer avoids a browser process,
GPU renderer and JavaScript runtime. Slint 1.19 uses Swash for system fonts
instead of eagerly processing all glyph outlines in a large CJK font.
Workers fetch builds and decode icons, shrinking augments and
runes before handing them to Slint. No game artwork is embedded. At 100% scaling a 760 × 880 32-bit
surface uses about 2.6 MiB. A 64 × 64 RGBA item costs 16 KiB and a
48 × 48 augment costs 9 KiB decoded. Buffers, fonts, executable pages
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
