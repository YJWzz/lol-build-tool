mod cache;
mod equipment;
mod icons;
mod mayhem;
mod opgg;
mod repr;
pub use icons::{Icon, Icons, augment_rarity};
pub use mayhem::Ranking;

use crate::{Build, Champion, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf, time::Duration};

#[derive(Clone, Copy, Default)]
pub enum Mode {
    #[default]
    Aram,
    Ranked(Position),
}

#[derive(Clone, Copy)]
pub enum Position {
    Top,
    Mid,
    Jungle,
    Adc,
    Support,
}

pub struct Source {
    directory: PathBuf,
    send: fn(Value) -> Result<String>,
    get: fn(&str) -> Result<String>,
    fetch_tiers: fn() -> Result<Vec<opgg::Entry>>,
}

impl Source {
    pub fn new() -> Result<Self> {
        Ok(Self {
            directory: cache::directory()?,
            send: post,
            fetch_tiers: opgg::fetch,
            get: |url| {
                Ok(client()
                    .get(url)
                    .header("Accept", "application/json")
                    .config()
                    .timeout_global(Some(Duration::from_secs(8)))
                    .build()
                    .call()
                    .map_err(|e| format!("{url}: {e}"))?
                    .body_mut()
                    .read_to_string()?)
            },
        })
    }

    pub fn champions(&self, refresh: bool) -> Result<cache::Loaded<Vec<Champion>>> {
        let path = self.directory.join("champions.json");
        let mut list = cache::load(&path, refresh, champions)?;
        if list.data.is_empty() || !list.data.iter().all(Champion::valid) {
            return Err("請更新英雄名單".into());
        }
        // Upgrade pre-augment rosters once, but keep cached builds accessible offline.
        if list.data.iter().any(|c| c.key.is_empty()) {
            match cache::load(&path, true, champions) {
                Ok(updated) => return Ok(updated),
                Err(e) => list.status.push_str(&format!(" · 英雄編號更新失敗：{e}")),
            }
        }
        Ok(list)
    }

    pub fn rankings(&self, refresh: bool) -> Result<cache::Loaded<Vec<Ranking>>> {
        let primary = cache::load_with_ttl(
            &self.directory.join("opgg-tiers.json"),
            refresh,
            24 * 60 * 60,
            self.fetch_tiers,
        );
        match primary {
            Ok(list) if opgg::valid(&list.data) => {
                return Ok(cache::Loaded {
                    data: list.data.into_iter().map(Ranking::from).collect(),
                    status: format!("OP.GG 大混戰 · {}", list.status),
                });
            }
            Ok(_) => eprintln!("OP.GG 排行快取格式錯誤"),
            Err(e) => eprintln!("OP.GG 大混戰排行載入失敗：{e}"),
        }
        let mut fallback = cache::load(&self.directory.join("tiers.json"), refresh, || {
            mayhem::rankings(self.get)
        })?;
        fallback.status = format!("aramgg（國服資料） · {}", fallback.status);
        Ok(fallback)
    }

    pub fn build(
        &self,
        hero: &Champion,
        mode: Mode,
        refresh: bool,
    ) -> Result<cache::Loaded<Build>> {
        let id = &hero.id;
        let (game_mode, position) = match mode {
            Mode::Aram => ("aram", "mid"),
            Mode::Ranked(lane) => (
                "ranked",
                match lane {
                    Position::Top => "top",
                    Position::Mid => "mid",
                    Position::Jungle => "jungle",
                    Position::Adc => "adc",
                    Position::Support => "support",
                },
            ),
        };
        let path = self
            .directory
            .join(format!("{id}-{game_mode}-{position}.json"));
        let mut result = cache::load(&path, refresh, || {
            let body = (self.send)(request(id, game_mode, position))?;
            let mut build = repr::parse(&response_text(&body)?)?;
            if matches!(mode, Mode::Aram) {
                let champion_id = hero
                    .key
                    .parse::<u32>()
                    .map_err(|_| "請更新英雄名單以取得英雄編號")?;
                let localized = (self.send)(augment_request(champion_id))
                    .and_then(|body| repr::augments(&response_text(&body)?, champion_id));
                build.augments = Some(match mayhem::fetch(self.get, champion_id) {
                    Ok(data) => {
                        equipment::apply(self, hero, &mut build, &data);
                        let mut rows = data.rows;
                        build.mayhem_patch = Some(data.patch);
                        match localized {
                            Ok(names) => {
                                let mut names: BTreeMap<_, _> =
                                    names.into_iter().map(|a| (a.id, a.name)).collect();
                                for row in &mut rows {
                                    if let Some(name) = names.remove(&row.id) {
                                        row.name = name;
                                    }
                                }
                            }
                            Err(e) => eprintln!("無法取得繁體增幅名稱：{e}"),
                        }
                        rows
                    }
                    Err(e) => {
                        eprintln!("大混戰資料載入失敗：{e}");
                        localized.map_err(|other| format!("大混戰：{e} · 一般大亂鬥：{other}"))?
                    }
                });
            }
            Ok(build)
        })?;
        if matches!(mode, Mode::Aram) {
            match &result.data.mayhem_patch {
                Some(patch) => result.status.push_str(&format!(" · 大混戰 {patch}")),
                None if result.data.augments.is_some() => result.status.push_str(" · 一般大亂鬥"),
                None => result.status.push_str(" · 請重新整理以取得強化符文"),
            }
        }
        // A single OP.GG core can still branch into its reported fourth-slot choices.
        let build = &mut result.data;
        if !build.core.is_empty()
            && build.core_options.is_empty()
            && build.suggested_cores.is_empty()
        {
            for item in &build.fourth {
                let mut sequence = build.core.clone();
                sequence.push(item.clone());
                if !build.core.contains(item) && !build.suggested_cores.contains(&sequence) {
                    build.suggested_cores.push(sequence);
                }
            }
        }
        Ok(result)
    }
}

fn client() -> ureq::Agent {
    ureq::Agent::config_builder()
        // Coalesce small CONNECT writes; some proxies stall on fragmented requests.
        .no_delay(false)
        .user_agent(concat!("lol-build-tool/", env!("CARGO_PKG_VERSION")))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into()
}

#[derive(Deserialize)]
struct Roster {
    data: BTreeMap<String, Champion>,
}

fn latest_version(agent: &ureq::Agent) -> Result<String> {
    let versions: Vec<String> = serde_json::from_str(
        &agent
            .get("https://ddragon.leagueoflegends.com/api/versions.json")
            .call()?
            .body_mut()
            .read_to_string()?,
    )?;
    versions
        .into_iter()
        .next()
        .ok_or_else(|| "找不到遊戲版本".into())
}

fn champions() -> Result<Vec<Champion>> {
    let agent = client();
    let version = latest_version(&agent)?;
    let url = format!("https://ddragon.leagueoflegends.com/cdn/{version}/data/zh_TW/champion.json");
    let roster: Roster =
        serde_json::from_str(&agent.get(url).call()?.body_mut().read_to_string()?)?;
    let champions: Vec<_> = roster.data.into_values().collect();
    if champions.is_empty()
        || !champions
            .iter()
            .all(|c| c.valid() && c.key.parse::<u32>().is_ok())
    {
        return Err("英雄名單格式錯誤".into());
    }
    Ok(champions)
}

fn champion_key(id: &str) -> String {
    match id {
        "MonkeyKing" => "WUKONG",
        "JarvanIV" => "JARVAN_IV",
        "KSante" => "K_SANTE",
        "Kaisa" => "KAI_SA",
        "Chogath" => "CHO_GATH",
        "Belveth" => "BEL_VETH",
        "Khazix" => "KHA_ZIX",
        "Velkoz" => "VEL_KOZ",
        "Renata" => "RENATA_GLASC",
        "Nunu" => "NUNU_WILLUMP",
        _ => {
            let mut key = String::new();
            for c in id.chars() {
                if c.is_ascii_uppercase() && !key.is_empty() {
                    key.push('_');
                }
                key.push(c.to_ascii_uppercase());
            }
            return key;
        }
    }
    .into()
}

fn request(id: &str, game_mode: &str, position: &str) -> Value {
    json!({
        "jsonrpc":"2.0", "id":1, "method":"tools/call",
        "params":{"name":"lol_get_champion_analysis","arguments":{
            "game_mode":game_mode, "champion":champion_key(id), "position":position,
            "lang":"zh_TW", "client_app":concat!("lol-build-tool/", env!("CARGO_PKG_VERSION")),
            "user_intent":"查看指定英雄與模式的多組推薦出裝與符文",
            "desired_output_fields":[
                "champion", "data.summary.average_stats.{play,win_rate,pick_rate}",
                "data.core_items.{ids[],ids_names[]}", "data.boots.{ids[],ids_names[]}",
                "data.starter_items.{ids[],ids_names[]}", "data.fourth_items[].{ids[],ids_names[]}",
                "data.fifth_items[].{ids[],ids_names[]}", "data.sixth_items[].{ids[],ids_names[]}",
                "data.summoner_spells.{ids[],ids_names[]}",
                "data.runes.{primary_page_name,primary_rune_ids[],primary_rune_names[],secondary_page_name,secondary_rune_ids[],secondary_rune_names[],stat_mod_names[]}"
            ]
        }}
    })
}

fn augment_request(champion_id: u32) -> Value {
    json!({
        "jsonrpc":"2.0", "id":1, "method":"tools/call",
        "params":{"name":"lol_list_aram_augments","arguments":{
            "champion_id":champion_id, "lang":"zh_TW",
            "client_app":concat!("lol-build-tool/", env!("CARGO_PKG_VERSION")),
            "user_intent":"查看大亂鬥海克斯增幅推薦",
            "desired_output_fields":["champion_id","data.augments[].{id,name,desc,tier,performance,popular}"]
        }}
    })
}

fn post(request: Value) -> Result<String> {
    Ok(client()
        .post("https://mcp-api.op.gg/mcp")
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .send(request.to_string())?
        .body_mut()
        .read_to_string()?)
}

fn response_text(body: &str) -> Result<String> {
    let rpc: Value = if body.trim_start().starts_with('{') {
        serde_json::from_str(body)?
    } else {
        let mut reply = None;
        for event in body.replace("\r\n", "\n").split("\n\n") {
            let data = event
                .lines()
                .filter_map(|l| l.strip_prefix("data:"))
                .collect::<Vec<_>>()
                .join("\n");
            if data.trim().is_empty() {
                continue;
            }
            let message: Value = serde_json::from_str(&data)?;
            if message["id"] == 1 {
                reply = Some(message);
                break;
            }
        }
        reply.ok_or("找不到 MCP 回應")?
    };
    if let Some(error) = rpc.get("error") {
        return Err(format!("OP.GG：{error}").into());
    }
    let result = &rpc["result"];
    let text = result["content"][0]["text"]
        .as_str()
        .ok_or("OP.GG 回應缺少文字")?;
    if result["isError"] == true {
        return Err(format!("OP.GG：{text}").into());
    }
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(text: &str) -> String {
        json!({"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":text}]}})
            .to_string()
    }

    fn ahri() -> Champion {
        serde_json::from_str(r#"{"id":"Ahri","name":"阿璃","key":"103"}"#).unwrap()
    }

    pub(super) fn fixture_source(send: fn(Value) -> Result<String>) -> Result<Source> {
        let directory = std::env::temp_dir().join(format!(
            "lol-build-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        std::fs::create_dir(&directory)?;
        Ok(Source {
            directory,
            send,
            get: |_| Err("offline".into()),
            fetch_tiers: || opgg::parse(&b"invalid page"[..]),
        })
    }

    #[test]
    fn tier_order_uses_localized_id_then_alias_and_caches_results() -> Result<()> {
        let mut source = fixture_source(|_| panic!("no MCP for tiers"))?;
        source.get = |url| {
            if url.ends_with("/config") {
                return Ok(r#"{"gamePatch":"16.24","dataVersion":"16.24.5"}"#.into());
            }
            assert!(url.ends_with("/data/16.24.5/champions.json"));
            Ok(json!({"data":[
                {"id":103,"alias":"Other","stats":{"tier":2,"winRate":0.59}},
                {"id":999,"alias":"ahri","stats":{"tier":1,"winRate":0.51}},
                {"id":1,"alias":"Annie","stats":{"tier":1,"winRate":0.52}},
                {"id":2,"alias":"Olaf","stats":{"tier":0,"winRate":0.6}}
            ]})
            .to_string())
        };
        assert!(source.rankings(true)?.status.contains("（國服資料）"));
        source.get = |_| panic!("expected cached tiers");
        let ranks = source.rankings(false)?.data;
        let roster = [ahri()];
        assert_eq!(ranks.len(), 3);
        assert!(ranks[0].champion(&roster).is_none());
        assert_eq!(ranks[1].champion(&roster).unwrap().name, "阿璃");
        assert_eq!(ranks[2].stats.tier, 2);
        assert_eq!(ranks[2].champion(&roster).unwrap().id, "Ahri");
        std::fs::remove_dir_all(source.directory)?;
        Ok(())
    }

    #[test]
    fn mayhem_preserves_sequences_and_separates_suggestions_from_reported_builds() -> Result<()> {
        let mut source = fixture_source(|request| {
            if request["params"]["name"] == "lol_list_aram_augments" {
                return Ok(reply(include_str!("../tests/fixtures/ahri-augments.txt")));
            }
            Ok(reply(include_str!("../tests/fixtures/ahri-aram.txt")))
        })?;
        source.get = |url| {
            if url.ends_with("/config") {
                return Ok(r#"{"gamePatch":"16.24","dataVersion":"16.24.5"}"#.into());
            }
            if url.ends_with("/item.json") {
                return Ok(json!({"data":{
                    "3157":{"name":"中婭沙漏","from":["1058","9999"],"maps":{"12":true},"gold":{"total":3250,"purchasable":true}},
                    "1058":{"name":"巨型魔棒","maps":{"12":true},"gold":{"total":1200,"purchasable":true}},
                    "9999":{"name":"貴","maps":{"12":true},"gold":{"total":1500,"purchasable":true}}
                }}).to_string());
            }
            let mut data: Value =
                serde_json::from_str(include_str!("../tests/fixtures/ahri-mayhem.json"))?;
            data["builds"] = json!([{
                "coreItems":[{"itemIds":[3157]},{"itemIds":[6655,3135,3089]}],
                "startingItems":[{"itemIds":[1001,1001]}]
            }]);
            data["items"] = json!([
                {"id":3020,"isBoots":true,"stats":{"pickRate":0.5}},
                {"id":3111,"isBoots":true,"stats":{"pickRate":0.1}}
            ]);
            Ok(data.to_string())
        };
        let mut hero = ahri();
        hero.version = "16.24.1".into();
        let b = source.build(&hero, Mode::Aram, false)?.data;
        assert_eq!(b.boots, ["法師之靴", "3111"]);
        assert_eq!(b.starter_options, [["鞋子", "鞋子"]]);
        assert_eq!(b.core_options, [["盧登夥伴", "虛空之杖", "死亡之帽"]]);
        assert_eq!(b.suggested_cores, [["盧登夥伴", "黯影之炎", "中婭沙漏"]]);
        assert_eq!(b.suggested_starters, [["巨型魔棒"]]);
        std::fs::remove_dir_all(source.directory)?;
        Ok(())
    }

    #[test]
    fn default_build_requests_aram_with_a_fixed_position() -> Result<()> {
        let source = fixture_source(|request| {
            let args = &request["params"]["arguments"];
            if request["params"]["name"] == "lol_list_aram_augments" {
                assert_eq!(args["champion_id"], 103);
                assert_eq!(args["lang"], "zh_TW");
                return Ok(reply(include_str!("../tests/fixtures/ahri-augments.txt")));
            }
            assert_eq!(args["champion"], "AHRI");
            assert_eq!(args["game_mode"], "aram");
            assert_eq!(args["position"], "mid");
            Ok(reply(include_str!("../tests/fixtures/ahri-aram.txt")))
        })?;
        let result = source.build(&ahri(), Mode::default(), true)?;
        assert!(result.status.contains("一般大亂鬥"));
        let build = result.data;
        assert_eq!(build.augments.unwrap()[0].name, "鋼管爆破");
        assert_eq!(build.core[0], "盧登夥伴");
        assert_eq!(
            build.suggested_cores,
            [["盧登夥伴", "黯影之炎", "死亡之帽", "虛空之杖"]]
        );
        assert_eq!(build.primary[1], "靈魂收割");
        assert_eq!(build.spells, ["閃現", "標記"]);
        assert_eq!(build.item_ids["盧登夥伴"], 6655);
        assert_eq!(build.item_ids["星河馳騁"], 4629);
        assert_eq!(build.rune_ids["靈魂收割"], 8128);
        assert_eq!(build.secondary, ["精準", "氣定神閒", "致命一擊"]);
        assert_eq!(build.mods, ["技能加速", "適性之力", "成長生命"]);
        std::fs::remove_dir_all(source.directory)?;
        Ok(())
    }

    #[test]
    fn mayhem_uses_rank_rarity_and_localized_names_across_cache_and_refresh() -> Result<()> {
        let mut source = fixture_source(|request| {
            if request["params"]["name"] == "lol_list_aram_augments" {
                return Ok(reply(include_str!("../tests/fixtures/ahri-augments.txt")));
            }
            Ok(reply(include_str!("../tests/fixtures/ahri-aram.txt")))
        })?;
        source.get = |url| match url {
            "https://data.dtodo.cn/api/client/v1/config" => {
                Ok(r#"{"gamePatch":"16.24","dataVersion":"16.24.5"}"#.into())
            }
            "https://data.dtodo.cn/api/client/v1/data/16.24.5/champions/103.json" => {
                Ok(include_str!("../tests/fixtures/ahri-mayhem.json").into())
            }
            _ => panic!("unexpected URL: {url}"),
        };
        let fresh = source.build(&ahri(), Mode::Aram, false)?;
        assert!(fresh.status.contains("大混戰 16.24"));
        source.get = |_| panic!("cached Mayhem should work offline");
        let cached = source.build(&ahri(), Mode::Aram, false)?;
        assert!(cached.status.contains("大混戰 16.24"));
        let rows = cached.data.augments.unwrap();
        assert_eq!(
            rows.iter().map(|a| a.id).collect::<Vec<_>>(),
            [1030, 1097, 1004, 3071, 1044]
        );
        assert!(
            rows[0]
                .icon_url
                .as_ref()
                .unwrap()
                .ends_with("/eureka_large.png")
        );
        let graded = crate::augment_rows(&rows);
        assert_eq!(
            graded
                .iter()
                .map(|r| (r.grade.as_str(), r.rarity))
                .collect::<Vec<_>>(),
            [("S", 3), ("S", 1), ("A", 3), ("B", 2), ("C", 1)]
        );
        assert_eq!(graded[3].name, "鋼管爆破");
        assert_eq!(graded[1].name, "女巫思維");
        source.get = |_| Ok("{}".into());
        let fallback = source.build(&ahri(), Mode::Aram, true)?;
        assert!(fallback.status.contains("一般大亂鬥"));
        assert_eq!(fallback.data.augments.unwrap()[0].id, 3071);
        std::fs::remove_dir_all(source.directory)?;
        Ok(())
    }

    #[test]
    fn mayhem_without_mcp_uses_local_names_then_original_and_api_rarity() -> Result<()> {
        let mut source = fixture_source(|request| {
            if request["params"]["name"] == "lol_list_aram_augments" {
                return Err("offline".into());
            }
            Ok(reply(include_str!("../tests/fixtures/ahri-aram.txt")))
        })?;
        source.get = |url| {
            if url.ends_with("/config") {
                return Ok(r#"{"gamePatch":"16.24","dataVersion":"16.24.5"}"#.into());
            }
            let mut data: Value =
                serde_json::from_str(include_str!("../tests/fixtures/ahri-mayhem.json"))?;
            data["augments"][0]["id"] = json!(999999);
            data["augments"][1]["rarity"] = json!(0);
            data["augments"].as_array_mut().unwrap().reverse();
            Ok(data.to_string())
        };
        let build = source.build(&ahri(), Mode::Aram, false)?.data;
        let rows = crate::augment_rows(&build.augments.unwrap());
        assert_eq!(rows[0].name, "靈光一閃");
        assert_eq!(rows[0].rarity, 1);
        assert_eq!(rows[2].name, "回归基本功");
        std::fs::remove_dir_all(source.directory)?;
        Ok(())
    }

    #[test]
    fn aram_and_ranked_mid_keep_independent_cached_recommendations() -> Result<()> {
        let mut source = fixture_source(|request| {
            if request["params"]["name"] == "lol_list_aram_augments" {
                return Ok(reply(include_str!("../tests/fixtures/ahri-augments.txt")));
            }
            let args = &request["params"]["arguments"];
            assert_eq!(args["position"], "mid");
            match args["game_mode"].as_str() {
                Some("aram") => Ok(reply(include_str!("../tests/fixtures/ahri-aram.txt"))),
                Some("ranked") => Ok(reply(include_str!("../tests/fixtures/ahri-mid.txt"))),
                _ => panic!("unexpected mode: {args}"),
            }
        })?;
        let mid = Mode::Ranked(Position::Mid);
        source.build(&ahri(), Mode::Aram, false)?;
        let ranked = source.build(&ahri(), mid, false)?.data;
        assert!(ranked.augments.is_none());
        source.send = |request| match request["params"]["name"].as_str() {
            Some("lol_get_champion_analysis") => {
                Ok(reply(include_str!("../tests/fixtures/ahri-aram.txt")))
            }
            _ => Err("offline".into()),
        };
        assert!(source.build(&ahri(), Mode::Aram, true).is_err());
        source.send = |_| panic!("cached builds should work offline");
        let aram = source.build(&ahri(), Mode::Aram, false)?.data;
        assert_eq!(aram.augments.unwrap()[0].performance, 83.72);
        let cached_mid = source.build(&ahri(), mid, false)?.data;
        source.send = |request| match request["params"]["name"].as_str() {
            Some("lol_get_champion_analysis") => {
                Ok(reply(include_str!("../tests/fixtures/ahri-aram.txt")))
            }
            Some("lol_list_aram_augments") => Ok(reply("LolListAramAugments(103,Data([]))")),
            _ => panic!("unexpected request"),
        };
        source.build(&ahri(), Mode::Aram, true)?;
        source.send = |_| panic!("refreshed builds should work offline");
        assert!(
            source
                .build(&ahri(), Mode::Aram, false)?
                .data
                .augments
                .unwrap()
                .is_empty()
        );
        std::fs::remove_dir_all(source.directory)?;
        assert_eq!(ranked.core[0], "惡意");
        assert_eq!(cached_mid.primary[1], "死亡電刑");
        assert_eq!(aram.primary[1], "靈魂收割");
        Ok(())
    }

    #[test]
    #[ignore = "requires live aramgg"]
    fn live_mayhem() -> Result<()> {
        let data = mayhem::fetch(Source::new()?.get, 103)?;
        assert!(!data.patch.is_empty());
        assert!(!data.rows.is_empty());
        Ok(())
    }

    #[test]
    #[ignore = "requires live OP.GG and Data Dragon"]
    fn live_ahri() -> Result<()> {
        let hero = champions()?.into_iter().find(|c| c.id == "Ahri").unwrap();
        let build = Source::new()?.build(&hero, Mode::default(), true)?.data;
        assert!(!build.augments.unwrap().is_empty());
        assert!(!build.item_ids.is_empty() && !build.rune_ids.is_empty());
        assert!(!build.core.is_empty() && !build.primary.is_empty());
        Ok(())
    }

    #[test]
    fn handles_events_and_errors() {
        let reply = r#"{"id":1,"result":{"content":[{"text":"build"}]}}"#;
        assert_eq!(
            response_text(&format!(": ok\r\n\r\ndata: {reply}\r\n\r\n")).unwrap(),
            "build"
        );
        assert!(response_text(r#"{"error":{"message":"failed"}}"#).is_err());
        assert!(
            response_text(r#"{"result":{"isError":true,"content":[{"text":"failed"}]}}"#).is_err()
        );
    }

    #[test]
    fn translates_dragon_ids() {
        assert_eq!(champion_key("Ahri"), "AHRI");
        assert_eq!(champion_key("LeeSin"), "LEE_SIN");
        assert_eq!(champion_key("JarvanIV"), "JARVAN_IV");
    }
}
