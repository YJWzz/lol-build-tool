mod cache;
mod icons;
mod repr;
pub use icons::{Icon, Icons};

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
}

impl Source {
    pub fn new() -> Result<Self> {
        Ok(Self {
            directory: cache::directory()?,
            send: post,
        })
    }

    pub fn champions(&self, refresh: bool) -> Result<cache::Loaded<Vec<Champion>>> {
        let list = cache::load(&self.directory.join("champions.json"), refresh, champions)?;
        if list.data.is_empty() || !list.data.iter().all(Champion::valid) {
            return Err("請更新英雄名單".into());
        }
        Ok(list)
    }

    pub fn build(&self, id: &str, mode: Mode, refresh: bool) -> Result<cache::Loaded<Build>> {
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
        cache::load(&path, refresh, || {
            let body = (self.send)(request(id, game_mode, position))?;
            repr::parse(&response_text(&body)?)
        })
    }
}

fn client() -> ureq::Agent {
    ureq::Agent::config_builder()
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
    if champions.is_empty() || !champions.iter().all(Champion::valid) {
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
            "user_intent":"查看指定英雄與模式的推薦出裝、符文與技能順序",
            "desired_output_fields":[
                "champion", "data.summary.average_stats.{play,win_rate,pick_rate}",
                "data.core_items.{ids[],ids_names[]}", "data.boots.{ids[],ids_names[]}",
                "data.starter_items.{ids[],ids_names[]}", "data.fourth_items[].{ids[],ids_names[]}",
                "data.fifth_items[].{ids[],ids_names[]}", "data.sixth_items[].{ids[],ids_names[]}",
                "data.summoner_spells.{ids[],ids_names[]}",
                "data.runes.{primary_page_name,primary_rune_ids[],primary_rune_names[],secondary_page_name,secondary_rune_ids[],secondary_rune_names[],stat_mod_names[]}",
                "data.skills.order[]"
            ]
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

    fn fixture_source(send: fn(Value) -> Result<String>) -> Result<Source> {
        let directory = std::env::temp_dir().join(format!(
            "lol-build-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        std::fs::create_dir(&directory)?;
        Ok(Source { directory, send })
    }

    #[test]
    fn default_build_requests_aram_with_a_fixed_position() -> Result<()> {
        let source = fixture_source(|request| {
            let args = &request["params"]["arguments"];
            assert_eq!(args["champion"], "AHRI");
            assert_eq!(args["game_mode"], "aram");
            assert_eq!(args["position"], "mid");
            Ok(reply(include_str!("../tests/fixtures/ahri-aram.txt")))
        })?;
        let build = source.build("Ahri", Mode::default(), true)?.data;
        assert_eq!(build.core[0], "盧登夥伴");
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
    fn aram_and_ranked_mid_keep_independent_cached_recommendations() -> Result<()> {
        let mut source = fixture_source(|request| {
            let args = &request["params"]["arguments"];
            assert_eq!(args["position"], "mid");
            match args["game_mode"].as_str() {
                Some("aram") => Ok(reply(include_str!("../tests/fixtures/ahri-aram.txt"))),
                Some("ranked") => Ok(reply(include_str!("../tests/fixtures/ahri-mid.txt"))),
                _ => panic!("unexpected mode: {args}"),
            }
        })?;
        let mid = Mode::Ranked(Position::Mid);
        source.build("Ahri", Mode::Aram, false)?;
        let ranked = source.build("Ahri", mid, false)?.data;
        source.send = |_| panic!("cached builds should work offline");
        let aram = source.build("Ahri", Mode::Aram, false)?.data;
        let cached_mid = source.build("Ahri", mid, false)?.data;
        std::fs::remove_dir_all(source.directory)?;
        assert_eq!(ranked.core[0], "惡意");
        assert_eq!(cached_mid.primary[1], "死亡電刑");
        assert_eq!(aram.primary[1], "靈魂收割");
        Ok(())
    }

    #[test]
    #[ignore = "requires live OP.GG and Data Dragon"]
    fn live_ahri() -> Result<()> {
        assert!(champions()?.iter().any(|c| c.id == "Ahri"));
        let build = Source::new()?.build("Ahri", Mode::default(), true)?.data;
        assert!(!build.item_ids.is_empty() && !build.rune_ids.is_empty());
        assert!(!build.core.is_empty() && !build.primary.is_empty() && !build.skills.is_empty());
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
