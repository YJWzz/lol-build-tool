use crate::{Augment, Champion, Result};
use serde::{Deserialize, Serialize};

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

#[derive(Default, Deserialize)]
struct Recommendations {
    build: Option<Equipment>,
    #[serde(default)]
    builds: Vec<Equipment>,
    #[serde(default)]
    items: Vec<Item>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Equipment {
    pub starting_items: Vec<Sequence>,
    pub core_items: Vec<Sequence>,
    pub full_items: Vec<Sequence>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Sequence {
    pub item_ids: Vec<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Item {
    pub id: u32,
    pub is_boots: bool,
    stats: ItemStats,
}

#[derive(Deserialize)]
struct ItemStats {
    #[serde(rename = "pickRate")]
    pick_rate: Option<f64>,
}

#[derive(Deserialize, Serialize)]
pub struct Ranking {
    id: u32,
    pub alias: String,
    #[serde(skip)]
    pub name: Option<String>,
    #[serde(skip)]
    pub rank: Option<u16>,
    pub stats: Rating,
}

impl From<super::opgg::Entry> for Ranking {
    fn from(entry: super::opgg::Entry) -> Self {
        Self {
            id: entry.champion_id,
            alias: entry.key,
            name: Some(entry.name),
            rank: Some(entry.rank),
            stats: Rating {
                tier: entry.tier,
                win_rate: None,
            },
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rating {
    pub tier: u8,
    pub win_rate: Option<f64>,
}

impl Ranking {
    pub fn champion_index(&self, roster: &[Champion]) -> Option<usize> {
        roster
            .iter()
            .position(|c| c.key.parse() == Ok(self.id))
            .or_else(|| {
                roster
                    .iter()
                    .position(|c| c.id.eq_ignore_ascii_case(&self.alias))
            })
    }

    pub fn champion<'a>(&self, roster: &'a [Champion]) -> Option<&'a Champion> {
        self.champion_index(roster).map(|i| &roster[i])
    }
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

fn config(get: fn(&str) -> Result<String>) -> Result<Config> {
    let config: Config = serde_json::from_str(&get(&format!("{API}/config"))?)?;
    let version = &config.data_version;
    if config.game_patch.trim().is_empty()
        || !version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err("大混戰版本格式錯誤".into());
    }
    Ok(config)
}

pub(super) fn rankings(get: fn(&str) -> Result<String>) -> Result<Vec<Ranking>> {
    #[derive(Deserialize)]
    struct Response {
        data: Vec<Ranking>,
    }
    let version = config(get)?.data_version;
    let mut rows =
        serde_json::from_str::<Response>(&get(&format!("{API}/data/{version}/champions.json"))?)?
            .data;
    rows.retain(|r| {
        (1..=5).contains(&r.stats.tier)
            && r.stats.win_rate.is_some_and(|w| (0.0..=1.0).contains(&w))
    });
    if rows.is_empty() {
        return Err("大混戰排行資料空白".into());
    }
    rows.sort_by(|a, b| {
        a.stats
            .tier
            .cmp(&b.stats.tier)
            .then_with(|| b.stats.win_rate.partial_cmp(&a.stats.win_rate).unwrap())
    });
    Ok(rows)
}

pub(super) struct Mayhem {
    pub patch: String,
    pub rows: Vec<Augment>,
    pub equipment: Equipment,
    pub items: Vec<Item>,
}

pub(super) fn fetch(get: fn(&str) -> Result<String>, id: u32) -> Result<Mayhem> {
    let config = config(get)?;
    let version = config.data_version;
    let url = format!("{API}/data/{version}/champions/{id}.json");
    let body = get(&url)?;
    let mut data: ChampionData = serde_json::from_str(&body)?;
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
    // Optional equipment schema changes must not discard valid Mayhem augments.
    let mut gear: Recommendations = serde_json::from_str(&body).unwrap_or_else(|e| {
        eprintln!("大混戰裝備格式錯誤，使用 OP.GG 出裝：{e}");
        Recommendations::default()
    });
    gear.items.sort_by(|a, b| {
        b.stats
            .pick_rate
            .unwrap_or_default()
            .total_cmp(&a.stats.pick_rate.unwrap_or_default())
    });
    Ok(Mayhem {
        patch: config.game_patch,
        rows,
        equipment: gear
            .build
            .or_else(|| gear.builds.into_iter().next())
            .unwrap_or_default(),
        items: gear.items,
    })
}
