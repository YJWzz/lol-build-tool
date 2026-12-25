use crate::{Augment, Result};
use serde::Deserialize;

const API: &str = "https://data.dtodo.cn/api/client/v1";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    game_patch: String,
    data_version: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChampionData {
    champion_id: u32,
    data_version: String,
    augments: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: u32,
    name: String,
    rarity: u8,
    icon_url: Option<String>,
    stats: Stats,
}

#[derive(Deserialize)]
struct Stats {
    tier: u8,
    rank: u32,
}

pub(super) fn fetch(get: fn(&str) -> Result<String>, id: u32) -> Result<(String, Vec<Augment>)> {
    let config: Config = serde_json::from_str(&get(&format!("{API}/config"))?)?;
    let version = config.data_version;
    if config.game_patch.trim().is_empty()
        || !version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err("大混戰版本格式錯誤".into());
    }
    let url = format!("{API}/data/{version}/champions/{id}.json");
    let mut data: ChampionData = serde_json::from_str(&get(&url)?)?;
    if data.champion_id != id || data.data_version != version || data.augments.is_empty() {
        return Err("大混戰英雄資料不符或空白".into());
    }
    if data.augments.iter().any(|a| {
        a.id == 0
            || a.name.trim().is_empty()
            || a.rarity > 2
            || !(1..=4).contains(&a.stats.tier)
            || a.stats.rank == 0
    }) {
        return Err("大混戰增幅格式錯誤".into());
    }
    data.augments.sort_by_key(|a| (a.stats.tier, a.stats.rank));
    let rows = data
        .augments
        .into_iter()
        .map(|a| Augment {
            id: a.id,
            name: super::icons::augment_name(a.id).map_or(a.name, str::to_owned),
            rarity: Some(a.rarity),
            icon_url: a.icon_url,
            tier: a.stats.tier,
            ..Default::default()
        })
        .collect();
    Ok((config.game_patch, rows))
}
