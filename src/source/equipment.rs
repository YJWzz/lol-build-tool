use super::{Source, cache, mayhem::Mayhem};
use crate::{Build, Champion};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
struct Catalog {
    data: BTreeMap<u32, Recipe>,
}

#[derive(Deserialize, Serialize)]
struct Recipe {
    name: String,
    #[serde(default)]
    from: Vec<String>,
    gold: Gold,
    maps: BTreeMap<String, bool>,
}

#[derive(Deserialize, Serialize)]
struct Gold {
    total: u32,
    purchasable: bool,
}

pub(super) fn apply(source: &Source, hero: &Champion, build: &mut Build, data: &Mayhem) {
    let version = &hero.version;
    let gear = &data.equipment;
    let catalog = if version.is_empty()
        || !version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || (data.items.is_empty()
            && gear.core_items.is_empty()
            && gear.starting_items.is_empty()
            && gear.full_items.is_empty())
    {
        None
    } else {
        let path = source.directory.join(format!("recipes-{version}.json"));
        cache::load::<Catalog>(&path, false, || {
            let url =
                format!("https://ddragon.leagueoflegends.com/cdn/{version}/data/zh_TW/item.json");
            Ok(serde_json::from_str(&(source.get)(&url)?)?)
        })
        .map(|entry| entry.data)
        .map_err(|e| eprintln!("裝備配方載入失敗：{e}"))
        .ok()
    };
    merge(build, data, catalog.as_ref());
}

fn merge(build: &mut Build, data: &Mayhem, catalog: Option<&Catalog>) {
    let mut label = |id: u32| {
        if let Some((name, _)) = build.item_ids.iter().find(|(_, value)| **value == id) {
            return name.clone();
        }
        let name = catalog
            .and_then(|c| c.data.get(&id))
            .map_or_else(|| id.to_string(), |r| r.name.clone());
        build.item_ids.insert(name.clone(), id);
        name
    };
    let gear = &data.equipment;
    for row in &gear.starting_items {
        let items: Vec<_> = row.item_ids.iter().copied().map(&mut label).collect();
        if !items.is_empty() && items != build.starter && !build.starter_options.contains(&items) {
            build.starter_options.push(items);
        }
    }
    for row in gear.core_items.iter().chain(&gear.full_items) {
        let items: Vec<_> = row
            .item_ids
            .iter()
            .take(3)
            .copied()
            .map(&mut label)
            .collect();
        if items.len() >= 2 && items != build.core && !build.core_options.contains(&items) {
            build.core_options.push(items);
        }
    }
    for item in data.items.iter().filter(|i| i.is_boots) {
        let name = label(item.id);
        if !build.boots.contains(&name) {
            build.boots.push(name);
        }
    }

    // Mayhem often reports only individual item popularity, not observed sets.
    let popular = gear
        .core_items
        .iter()
        .filter(|s| s.item_ids.len() == 1)
        .map(|s| s.item_ids[0])
        .chain(data.items.iter().filter(|i| !i.is_boots).map(|i| i.id));
    for id in popular {
        if build.core_options.len() + build.suggested_cores.len() < 3 && build.core.len() >= 2 {
            let name = label(id);
            if !build.core.contains(&name) {
                let mut row = build.core[..2].to_vec();
                row.push(name);
                if !build.core_options.contains(&row) && !build.suggested_cores.contains(&row) {
                    build.suggested_cores.push(row);
                }
            }
        }
        let Some(catalog) = catalog else { continue };
        let Some(recipe) = catalog.data.get(&id) else {
            continue;
        };
        for component in &recipe.from {
            if build.starter_options.len() + build.suggested_starters.len() >= 2 {
                break;
            }
            let Ok(part) = component.parse() else {
                continue;
            };
            let Some(item) = catalog.data.get(&part) else {
                continue;
            };
            if !item.gold.purchasable
                || item.maps.get("12") != Some(&true)
                || !(800..=1400).contains(&item.gold.total)
            {
                continue;
            }
            let mut row = vec![label(part)];
            if let Some(potion) = catalog.data.get(&2031)
                && potion.gold.purchasable
                && potion.maps.get("12") == Some(&true)
                && potion.gold.total + item.gold.total <= 1400
            {
                row.push(label(2031));
            }
            if !build.starter.contains(&row[0])
                && !build.starter_options.contains(&row)
                && !build.suggested_starters.contains(&row)
            {
                build.suggested_starters.push(row);
            }
        }
    }
}
