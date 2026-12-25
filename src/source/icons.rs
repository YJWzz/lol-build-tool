use super::{cache, client, latest_version};
use crate::Result;
use serde::Deserialize;
use std::{
    cell::OnceCell,
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

const CDN: &str = "https://ddragon.leagueoflegends.com/cdn";

#[derive(Clone, Hash, PartialEq, Eq)]
pub enum Icon {
    Portrait(String),
    TierPortrait(String, usize),
    Augment {
        id: u32,
        slot: usize,
        url: Option<String>,
    },
    Item(String, Option<u32>),
    Rune(String, Option<u32>),
    Spell(String, Option<u32>),
}

// CommunityDragon game/maps/modespecificdata/kiwi.bin.json: AugmentPlatformId,
// AugmentNameId without ARAM_, relative AugmentLargeIconPath, rarity and zh_TW NameTra.
fn augment_metadata(id: u32) -> Option<(&'static str, &'static str, i32, &'static str)> {
    let id = id.to_string();
    include_str!("augment-icons.tsv").lines().find_map(|line| {
        let (key, paths) = line.split_once('\t')?;
        let (name, rest) = (key == id).then_some(paths)?.split_once('\t')?;
        let (asset, rarity) = rest.split_once('\t')?;
        let (rarity, localized) = rarity.split_once('\t').unwrap_or((rarity, ""));
        Some((name, asset, rarity.parse().ok()?, localized))
    })
}

pub fn augment_rarity(id: u32) -> i32 {
    // UI index zero is "all"; unknown IDs must not match a specific rarity.
    augment_metadata(id).map_or(0, |(_, _, rarity, _)| rarity + 1)
}

pub(super) fn augment_name(id: u32) -> Option<&'static str> {
    augment_metadata(id)
        .map(|row| row.3)
        .filter(|s| !s.is_empty())
}

type Index = BTreeMap<String, String>;

pub struct Icons {
    agent: ureq::Agent,
    root: PathBuf,
    version: String,
    items: OnceCell<Option<Index>>,
    runes: OnceCell<Option<Index>>,
    spells: OnceCell<Option<Index>>,
}

impl Icons {
    pub fn new(version: String) -> Result<Self> {
        let root = cache::directory()?.join("icons");
        let agent = client();
        // Rosters cached before portraits were supported have no version.
        let version = if version.is_empty() {
            cache::load(&root.join("version.json"), false, || latest_version(&agent))?.data
        } else {
            version
        };
        if !version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err("遊戲版本格式錯誤".into());
        }
        Ok(Self {
            agent,
            root: root.join(&version),
            version,
            items: OnceCell::new(),
            runes: OnceCell::new(),
            spells: OnceCell::new(),
        })
    }

    fn download(&self, url: String, limit: u64) -> Result<Vec<u8>> {
        Ok(self
            .agent
            .get(url)
            .config()
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .call()?
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()?)
    }

    fn lookup(
        &self,
        index: &OnceCell<Option<Index>>,
        file: &str,
        parse: fn(&[u8]) -> Result<Index>,
        name: &str,
        id: Option<u32>,
    ) -> Result<String> {
        let data = index.get_or_init(|| {
            cache::load(&self.root.join(format!("{file}.json")), false, || {
                let bytes = self.download(
                    format!("{CDN}/{}/data/zh_TW/{file}.json", self.version),
                    4_000_000,
                )?;
                parse(&bytes)
            })
            .map(|entry| entry.data)
            .map_err(|e| eprintln!("{file}: {e}"))
            .ok()
        });
        let data = data.as_ref().ok_or("無法載入圖示索引")?;
        id.and_then(|n| data.get(&n.to_string()))
            .or_else(|| data.get(name))
            .cloned()
            .ok_or_else(|| format!("找不到圖示：{name}").into())
    }

    pub fn path(&self, icon: &Icon) -> Result<PathBuf> {
        let relative = match icon {
            Icon::Augment { id, url, .. } => {
                let path = self.root.join(format!("aram-augment/{id}.png"));
                cached_png(&path, || {
                    if let Some(url) = url.as_ref().filter(|url| {
                        url.starts_with("https://cdn.dtodo.cn/hextech/augment-icons/")
                    }) {
                        match self.download(url.clone(), 512_000) {
                            Ok(bytes) => return Ok(bytes),
                            Err(e) => eprintln!("大混戰增幅圖示 {id}：{e}"),
                        }
                    }
                    let (name, asset, ..) = augment_metadata(*id).ok_or("找不到增幅圖示")?;
                    let url = format!(
                        "https://opgg-static.akamaized.net/meta/images/lol/latest/aram-augment/{name}_large.png"
                    );
                    self.download(url, 512_000).or_else(|e| {
                        eprintln!("OP.GG 增幅圖示 {id}：{e}");
                        self.download(
                            format!(
                                "https://raw.communitydragon.org/latest/game/assets/ux/{asset}"
                            ),
                            512_000,
                        )
                    })
                })?;
                return Ok(path);
            }
            Icon::Portrait(id) | Icon::TierPortrait(id, _) => format!("champion/{id}.png"),
            Icon::Item(name, id) => {
                let id = match id.or_else(|| name.parse().ok()) {
                    Some(id) => id,
                    None => self
                        .lookup(&self.items, "item", items, name, None)?
                        .parse()?,
                };
                format!("item/{id}.png")
            }
            Icon::Rune(name, id) => self.lookup(&self.runes, "runesReforged", runes, name, *id)?,
            Icon::Spell(name, id) => format!(
                "spell/{}.png",
                self.lookup(&self.spells, "summoner", spells, name, *id)?
            ),
        };
        if !relative.ends_with(".png")
            || relative.split('/').any(|s| {
                s.is_empty()
                    || s.starts_with('.')
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
            })
        {
            return Err("圖示路徑錯誤".into());
        }
        let version = if matches!(icon, Icon::Rune(..)) {
            String::new()
        } else {
            format!("{}/", self.version)
        };
        let path = self.root.join(&relative);
        cached_png(&path, || {
            self.download(format!("{CDN}/{version}img/{relative}"), 512_000)
        })?;
        Ok(path)
    }
}

fn cached_png(path: &Path, fetch: impl FnOnce() -> Result<Vec<u8>>) -> Result<()> {
    if path.is_file() {
        return Ok(());
    }
    let bytes = fetch()?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.len() < 24
        || bytes[16..24]
            .as_chunks::<4>()
            .0
            .iter()
            .any(|&n| !(1..=512).contains(&u32::from_be_bytes(n)))
    {
        return Err("圖示格式錯誤".into());
    }
    cache::save(path, &bytes)
}

#[derive(Deserialize)]
struct Catalog {
    data: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    #[serde(default)]
    key: String,
}

fn items(bytes: &[u8]) -> Result<Index> {
    let mut index = Index::new();
    for (id, item) in serde_json::from_slice::<Catalog>(bytes)?.data {
        // Prefer the normal item over Arena variants with the same name.
        if id.len() == 4 {
            index.insert(item.name, id);
        }
    }
    Ok(index)
}

fn spells(bytes: &[u8]) -> Result<Index> {
    let mut index = Index::new();
    for (file, spell) in serde_json::from_slice::<Catalog>(bytes)?.data {
        if spell.key.len() <= 2 {
            index.entry(spell.name).or_insert_with(|| file.clone());
        }
        index.insert(spell.key, file);
    }
    Ok(index)
}

#[derive(Deserialize)]
struct Rune {
    id: u32,
    name: String,
    icon: String,
    #[serde(default)]
    slots: Vec<Slot>,
}

#[derive(Deserialize)]
struct Slot {
    runes: Vec<Rune>,
}

fn runes(bytes: &[u8]) -> Result<Index> {
    let mut index = Index::new();
    for mut page in serde_json::from_slice::<Vec<Rune>>(bytes)? {
        let slots = std::mem::take(&mut page.slots);
        for rune in std::iter::once(page).chain(slots.into_iter().flat_map(|slot| slot.runes)) {
            index.insert(rune.id.to_string(), rune.icon.clone());
            index.insert(rune.name, rune.icon);
        }
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires live augment CDN access"]
    fn live_augment_png() -> Result<()> {
        let icons = Icons::new("1.0".into())?;
        let bytes = icons.download(
            "https://opgg-static.akamaized.net/meta/images/lol/latest/aram-augment/Goldrend_large.png".into(),
            512_000,
        )?;
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        Ok(())
    }

    #[test]
    fn augment_icons_use_platform_ids_and_preserve_cdn_case() {
        assert_eq!(
            augment_metadata(1062).map(|(name, path, ..)| (name, path)),
            Some(("OmniSoul", "cherry/augments/icons/omnisoul_large.png"))
        );
        assert_eq!(
            augment_metadata(3071),
            Some((
                "BrassBlast",
                "kiwi/augments/icons/camo_large.png",
                1,
                "銅管爆破"
            ))
        );
        assert_eq!(augment_rarity(1007), 1);
        assert_eq!(augment_rarity(1001), 3);
        assert_eq!(augment_rarity(u32::MAX), 0);
    }

    #[test]
    fn indexes_ids_and_legacy_labels_without_arena_variants() -> Result<()> {
        let rune_index = runes(
            r#"[{"id":8100,"name":"征服","icon":"page.png","slots":[
            {"runes":[{"id":8128,"name":"靈魂收割","icon":"harvest.png"}]}]}]"#
                .as_bytes(),
        )?;
        assert_eq!(rune_index["征服"], "page.png");
        assert_eq!(rune_index["8128"], "harvest.png");
        assert_eq!(rune_index["靈魂收割"], "harvest.png");
        let item_index = items(
            r#"{"data":{"3089":{"name":"死亡之帽"},"773089":{"name":"死亡之帽"}}}"#.as_bytes(),
        )?;
        assert_eq!(item_index["死亡之帽"], "3089");
        let spell_index =
            spells(r#"{"data":{"SummonerSnowball":{"name":"標記","key":"32"}}}"#.as_bytes())?;
        assert_eq!(spell_index["32"], "SummonerSnowball");
        assert_eq!(spell_index["標記"], "SummonerSnowball");
        Ok(())
    }

    #[test]
    fn failed_icon_is_retryable_and_cached_icon_needs_no_network() -> Result<()> {
        let path = std::env::temp_dir().join(format!("lol-icon-{}.png", std::process::id()));
        assert!(cached_png(&path, || Ok(b"not a png".to_vec())).is_err());
        assert!(!path.exists());
        // A pre-existing file must be passed through to Slint without a fetch.
        std::fs::write(&path, b"existing")?;
        cached_png(&path, || panic!("unexpected download"))?;
        std::fs::remove_file(path)?;
        Ok(())
    }
}
