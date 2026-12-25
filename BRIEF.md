# Rust LoL build tool MVP

Goal: lightweight Windows desktop tool (Rust) to view League of Legends champion item/rune recommendations, replacing heavy OP.GG web/desktop. Memory target < 50 MB.

## Data source (verified 2026-12-25)
- OP.GG MCP endpoint: POST https://mcp-api.op.gg/mcp, JSON-RPC 2.0, Streamable HTTP.
- Tool: lol_get_champion_analysis with arguments: game_mode="ranked", champion UPPER_SNAKE_CASE (e.g. AHRI), position top|mid|jungle|adc|support, lang="zh_TW", desired_output_fields list, client_app, user_intent.
- Response: result.content[0].text is a Python-like repr, e.g. LolGetChampionAnalysis("阿璃",Data(Summary(AverageStats(242659,0.51,0.11)),CoreItems(["惡意","隼影之炎","中婭沙漏"],7378,3851,0.12),...)). Field order follows requested fields but classes may repeat (summoner_spells also rendered as CoreItems). Parse defensively; write unit tests with a captured sample.
- Champion list/names: Riot Data Dragon https://ddragon.leagueoflegends.com/cdn/{version}/data/zh_TW/champion.json, version from https://ddragon.leagueoflegends.com/api/versions.json. Cache locally.

## Requirements
- Rust, native GUI with low memory: prefer Slint (software renderer) or iced; avoid Tauri/WebView/Electron. Justify choice in README.
- UI (Traditional Chinese, low density, large text): champion search/select, position select, fetch button, display starter items, boots, core items, 4th/5th/6th item options, runes (primary/secondary/stat mods), summoner spells, skill order, win/pick rate, sample size.
- Local cache: cache fetched analysis per champion+position to a JSON file next to exe or in user cache dir, with timestamp; load cache first, refresh on demand. No background daemon, no polling.
- Data-source layer isolated in its own module so OP.GG MCP can be swapped later.
- Async HTTP must not block UI; keep dependencies minimal (prefer ureq blocking on a thread over tokio if simpler/lighter).
- Include README: build instructions for Windows (cargo build --release), how memory was measured/estimated, limitations.
- Include GitHub Actions workflow to build Windows .exe artifact.
- cargo test must pass; cargo build --release must succeed on Linux if possible (GUI deps permitting).

Write the full project in this directory. Do not include any API keys or personal data.

## Update 2026-12-25: ARAM is the primary mode
User mainly plays ARAM (隨機單中大亂鬥). Verified: game_mode="aram" works; position is still required by API but does not affect ARAM stats (top/support returned identical data), so UI should hide position selector in ARAM mode and send a fixed position internally. Default mode = ARAM, with ranked as secondary mode (position selector shown only for ranked). Cache key includes game_mode.
