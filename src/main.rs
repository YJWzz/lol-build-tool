#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod source;

use serde::{Deserialize, Serialize};
use source::{Icon, Icons, Mode, Position, Source};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Deserialize, Serialize)]
struct Champion {
    id: String,
    #[serde(default)]
    key: String,
    name: String,
    #[serde(default)]
    version: String,
}

impl Champion {
    fn valid(&self) -> bool {
        !self.name.is_empty()
            && !self.id.is_empty()
            && self.id.bytes().all(|b| b.is_ascii_alphanumeric())
    }
}

#[derive(Default, Debug, Deserialize, Serialize)]
struct Augment {
    id: u32,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    rarity: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon_url: Option<String>,
    desc: String,
    tier: u8,
    performance: f64,
    popular: f64,
}

#[derive(Default, Debug, Deserialize, Serialize)]
struct Build {
    #[serde(skip_serializing_if = "Option::is_none")]
    mayhem_patch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    augments: Option<Vec<Augment>>,
    #[serde(default)]
    item_ids: std::collections::BTreeMap<String, u32>,
    #[serde(default)]
    rune_ids: std::collections::BTreeMap<String, u32>,
    #[serde(default)]
    spell_ids: std::collections::BTreeMap<String, u32>,
    stats: Option<(u64, f64, f64)>,
    starter: Vec<String>,
    boots: Vec<String>,
    core: Vec<String>,
    fourth: Vec<String>,
    fifth: Vec<String>,
    sixth: Vec<String>,
    primary: Vec<String>,
    secondary: Vec<String>,
    mods: Vec<String>,
    spells: Vec<String>,
    #[serde(default)]
    starter_options: Vec<Vec<String>>,
    #[serde(default)]
    core_options: Vec<Vec<String>>,
    #[serde(default)]
    suggested_starters: Vec<Vec<String>>,
    #[serde(default)]
    suggested_cores: Vec<Vec<String>>,
}

use slint::{ComponentHandle, Image, Model, ModelExt, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, rc::Rc, sync::Arc};

slint::include_modules!();

fn model(values: impl Iterator<Item = String>) -> ModelRc<SharedString> {
    Rc::new(VecModel::from(
        values.map(SharedString::from).collect::<Vec<_>>(),
    ))
    .into()
}

#[derive(Default)]
struct Selection {
    all: Vec<Champion>,
    current: Arc<()>,
    icon_queue: Option<std::sync::mpsc::Sender<Icon>>,
    rankings: ModelRc<TierRow>,
    augments: ModelRc<AugmentRow>,
    augment_icons: Vec<(u32, Option<String>)>,
    version: String,
    roster_token: Arc<()>,
    portraits: Option<std::sync::mpsc::Sender<Icon>>,
}

fn display(ui: &App, hero: Champion, b: Build) {
    ui.set_augment_y(0.);
    ui.set_build_y(0.);
    let (games, win, pick) = b
        .stats
        .map(|(n, w, p)| {
            (
                n.to_string(),
                format!("{:.1}%", w * 100.),
                format!("{:.1}%", p * 100.),
            )
        })
        .unwrap_or_default();
    ui.set_games(games.into());
    ui.set_win(win.into());
    ui.set_pick(pick.into());
    ui.set_heading(hero.name.into());
    ui.set_portrait(Image::default());
    ui.set_mods(model(b.mods.into_iter()));
    let rows = SELECTION.with_borrow_mut(|s| {
        s.version = hero.version.clone();
        s.icon_queue = None;
        let augments = b.augments.unwrap_or_default();
        s.augments = ModelRc::new(VecModel::from(augment_rows(&augments)));
        s.augment_icons = augments.into_iter().map(|a| (a.id, a.icon_url)).collect();
        s.augments.clone()
    });
    ui.set_top_augments(ModelRc::new(rows.filter(|row| row.slot < 10)));
    filter_augments(ui);

    let mut jobs = vec![Icon::Portrait(hero.id)];
    let mut group = |names: Vec<String>,
                     ids: &std::collections::BTreeMap<String, u32>,
                     icon: fn(String, Option<u32>) -> Icon| {
        let mut picks = Vec::new();
        for name in names {
            let id = ids.get(&name).copied();
            jobs.push(icon(name.clone(), id));
            picks.push(Pick {
                name: name.into(),
                ..Default::default()
            });
        }
        ModelRc::new(VecModel::from(picks))
    };
    let mut sequences = |first, options: Vec<Vec<String>>, suggestions: Vec<Vec<String>>| {
        let rows = std::iter::once(first)
            .chain(options)
            .map(|row| (row, false))
            .chain(suggestions.into_iter().map(|row| (row, true)))
            .filter(|(row, _)| !row.is_empty())
            .map(|(row, suggested)| ItemRow {
                picks: group(row, &b.item_ids, Icon::Item),
                suggested,
            })
            .collect::<Vec<_>>();
        ModelRc::new(VecModel::from(rows))
    };
    ui.set_loadout(Loadout {
        core: sequences(b.core, b.core_options, b.suggested_cores),
        starter: sequences(b.starter, b.starter_options, b.suggested_starters),
        boots: group(b.boots, &b.item_ids, Icon::Item),
        spells: group(b.spells, &b.spell_ids, Icon::Spell),
        primary: group(b.primary, &b.rune_ids, Icon::Rune),
        secondary: group(b.secondary, &b.rune_ids, Icon::Rune),
        fourth: group(b.fourth, &b.item_ids, Icon::Item),
        fifth: group(b.fifth, &b.item_ids, Icon::Item),
        sixth: group(b.sixth, &b.item_ids, Icon::Item),
    });
    // Dropping the previous token cancels its downloads and queued UI updates.
    let current = SELECTION.with_borrow_mut(|s| {
        s.current = Arc::new(());
        Arc::downgrade(&s.current)
    });
    load_icons(ui, hero.version, jobs, current);
}

fn augment_rows(augments: &[Augment]) -> Vec<AugmentRow> {
    // Only OP.GG rows need a performance cutoff. Grade before filtering.
    let mut tier_three = augments
        .iter()
        .filter(|a| a.rarity.is_none() && a.tier == 3);
    let top = tier_three.clone().count().div_ceil(3);
    let cutoff = tier_three.nth(top.saturating_sub(1)).map(|a| a.performance);
    augments
        .iter()
        .enumerate()
        .map(|(slot, a)| {
            let (grade, rarity) = if let Some(rarity) = a.rarity {
                let grade = match a.tier {
                    1 => "S",
                    2 => "A",
                    3 => "B",
                    _ => "C",
                };
                (grade, i32::from(rarity) + 1)
            } else {
                let grade = match a.tier {
                    0..=2 => "S",
                    3 if cutoff.is_some_and(|score| a.performance >= score) => "S",
                    3 => "A",
                    4 => "B",
                    _ => "C",
                };
                (grade, source::augment_rarity(a.id))
            };
            AugmentRow {
                slot: slot as i32,
                name: a.name.as_str().into(),
                grade: grade.into(),
                rarity,
                icon: Image::default(),
            }
        })
        .collect()
}

fn filtered_tiers(rows: ModelRc<TierRow>, query: &str) -> ModelRc<TierRow> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return rows;
    }
    ModelRc::new(rows.filter(move |row| {
        row.name.to_ascii_lowercase().contains(&query)
            || row.alias.to_ascii_lowercase().contains(&query)
            || row.key.to_ascii_lowercase().contains(&query)
    }))
}

fn filter_augments(ui: &App) {
    let rarity = ui.get_rarity();
    let query = ui.get_augment_query().trim().to_ascii_lowercase();
    let rows = SELECTION.with_borrow(|s| s.augments.clone());
    ui.set_augments(ModelRc::new(rows.filter(move |row| {
        (rarity == 0 || row.rarity == rarity) && row.name.to_ascii_lowercase().contains(&query)
    })));
}

fn request_icon(ui: &App, slot: usize) {
    SELECTION.with_borrow_mut(|s| {
        let Some((id, url)) = s.augment_icons.get(slot).cloned() else {
            return;
        };
        let queue = s.icon_queue.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            load_icons(ui, s.version.clone(), rx, Arc::downgrade(&s.current));
            tx
        });
        if let Err(e) = queue.send(Icon::Augment { id, slot, url }) {
            eprintln!("圖示載入失敗：{e}");
        }
    });
}

fn load_icons(
    ui: &App,
    version: String,
    jobs: impl IntoIterator<Item = Icon> + Send + 'static,
    current: std::sync::Weak<()>,
) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let icons = match Icons::new(version) {
            Ok(icons) => icons,
            Err(e) => return eprintln!("圖示載入失敗：{e}"),
        };
        let mut seen = std::collections::HashSet::new();
        for job in jobs {
            if current.upgrade().is_none() {
                break;
            }
            if !seen.insert(job.clone()) {
                continue;
            }
            let path = match icons.path(&job) {
                Ok(path) => path,
                Err(e) => {
                    eprintln!("圖示載入失敗：{e}");
                    continue;
                }
            };
            // Keep large PNGs out of Slint's path cache.
            let pixels = match image::open(&path) {
                Ok(image) => match job {
                    Icon::TierPortrait(..) => image.thumbnail(44, 44),
                    Icon::Augment { .. } => image.thumbnail(48, 48),
                    Icon::Rune(..) => image.thumbnail(48, 48),
                    _ => image,
                }
                .into_rgba8(),
                Err(e) => {
                    eprintln!("無法讀取圖示：{}：{e}", path.display());
                    let _ = std::fs::remove_file(path);
                    continue;
                }
            };
            let buffer = slint::SharedPixelBuffer::clone_from_slice(
                pixels.as_raw(),
                pixels.width(),
                pixels.height(),
            );
            let token = current.clone();
            if weak
                .upgrade_in_event_loop(move |ui| {
                    if token.upgrade().is_none() {
                        return;
                    }
                    set_icon(&ui, job, Image::from_rgba8(buffer));
                })
                .is_err()
            {
                break;
            }
        }
    });
}

fn set_icon(ui: &App, icon: Icon, image: Image) {
    let b = ui.get_loadout();
    let (name, groups) = match icon {
        Icon::TierPortrait(_, slot) => {
            let rows = SELECTION.with_borrow(|s| s.rankings.clone());
            if let Some(mut row) = rows.row_data(slot) {
                row.icon = image;
                rows.set_row_data(slot, row);
            }
            return;
        }
        Icon::Augment { slot, .. } => {
            let rows = SELECTION.with_borrow(|s| s.augments.clone());
            if let Some(mut row) = rows.row_data(slot) {
                row.icon = image;
                rows.set_row_data(slot, row);
            }
            return;
        }
        Icon::Portrait(_) => return ui.set_portrait(image),
        Icon::Item(name, _) => (
            name,
            b.starter
                .iter()
                .chain(b.core.iter())
                .map(|r| r.picks)
                .chain([b.boots, b.fourth, b.fifth, b.sixth])
                .collect::<Vec<_>>(),
        ),
        Icon::Rune(name, _) => (name, vec![b.primary, b.secondary]),
        Icon::Spell(name, _) => (name, vec![b.spells]),
    };
    for group in groups {
        for (i, mut pick) in group.iter().enumerate() {
            if pick.name == name {
                pick.icon = image.clone();
                group.set_row_data(i, pick);
            }
        }
    }
}

fn load_roster(ui: &App, refresh: bool) {
    ui.set_busy(true);
    ui.set_status("正在讀取英雄名單…".into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let result = Source::new().and_then(|source| source.champions(refresh));
        let loaded = result.is_ok();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_busy(false);
            match result {
                Ok(list) => {
                    let selected = ui.get_selected();
                    if !list.data.iter().any(|c| c.id == selected.as_str()) {
                        ui.set_selected(list.data[0].id.as_str().into());
                    }
                    SELECTION.with_borrow_mut(|s| s.all = list.data);
                    ui.set_status(format!("英雄名單：{} · 點選排行中的英雄", list.status).into());
                    ui.set_tier_status("正在讀取大混戰排行…".into());
                }
                Err(e) => ui.set_status(format!("名單載入失敗，請更新英雄名單：{e}").into()),
            }
        });
        if loaded {
            let result = Source::new().and_then(|source| source.rankings(refresh));
            let _ = weak.upgrade_in_event_loop(move |ui| match result {
                Ok(ranks) => SELECTION.with_borrow_mut(|s| {
                    for rank in &ranks.data {
                        if let Some(name) = &rank.name
                            && let Some(index) = rank.champion_index(&s.all)
                        {
                            s.all[index].name.clone_from(name);
                        }
                    }
                    ui.set_show_win_rates(
                        ranks
                            .data
                            .first()
                            .is_some_and(|r| r.stats.win_rate.is_some()),
                    );
                    let rows = ranks
                        .data
                        .iter()
                        .filter_map(|rank| {
                            let c = rank.champion(&s.all)?;
                            Some((rank, c))
                        })
                        .enumerate()
                        .map(|(index, (rank, c))| TierRow {
                            rank: rank.rank.map(i32::from).unwrap_or(index as i32 + 1),
                            name: c.name.as_str().into(),
                            alias: c.id.as_str().into(),
                            key: rank.alias.as_str().into(),
                            tier: rank.stats.tier.into(),
                            win: rank
                                .stats
                                .win_rate
                                .map(|w| format!("{:.2}%", w * 100.))
                                .unwrap_or_default()
                                .into(),
                            icon: Image::default(),
                        })
                        .collect::<Vec<_>>();
                    s.roster_token = Arc::new(());
                    s.portraits = None;
                    s.rankings = ModelRc::new(VecModel::from(rows));
                    ui.set_rankings(filtered_tiers(s.rankings.clone(), &ui.get_tier_query()));
                    ui.set_tier_status(ranks.status.into());
                }),
                Err(e) => ui.set_tier_status(format!("排行載入失敗：{e}").into()),
            });
        }
    });
}

thread_local! {
    static SELECTION: RefCell<Selection> = RefCell::default();
}

fn main() -> std::result::Result<(), slint::PlatformError> {
    let ui = App::new()?;
    #[cfg(target_os = "linux")]
    ui.set_font_family("Noto Sans CJK TC".into());
    let weak = ui.as_weak();
    ui.on_reload(move || load_roster(&weak.unwrap(), true));
    let weak = ui.as_weak();
    ui.on_filter_tiers(move || {
        let ui = weak.unwrap();
        let rows = SELECTION.with_borrow(|s| s.rankings.clone());
        ui.set_rankings(filtered_tiers(rows, &ui.get_tier_query()));
    });
    let weak = ui.as_weak();
    ui.on_filter_augments(move || filter_augments(&weak.unwrap()));
    let weak = ui.as_weak();
    ui.on_request_icon(move |slot| request_icon(&weak.unwrap(), slot as usize));
    let weak = ui.as_weak();
    ui.on_request_portrait(move |rank| {
        SELECTION.with_borrow_mut(|s| {
            let ui = weak.unwrap();
            let Some((slot, row)) = s
                .rankings
                .iter()
                .enumerate()
                .find(|(_, row)| row.rank == rank)
            else {
                return;
            };
            let queue = s.portraits.get_or_insert_with(|| {
                let (tx, rx) = std::sync::mpsc::channel();
                load_icons(
                    &ui,
                    s.all[0].version.clone(),
                    rx,
                    Arc::downgrade(&s.roster_token),
                );
                tx
            });
            if let Err(e) = queue.send(Icon::TierPortrait(row.alias.to_string(), slot)) {
                eprintln!("頭像載入失敗：{e}");
            }
        })
    });
    let weak = ui.as_weak();
    ui.on_fetch(move |ranked, lane, refresh| {
        let ui = weak.unwrap();
        let selected = ui.get_selected();
        let hero =
            SELECTION.with_borrow(|s| s.all.iter().find(|c| c.id == selected.as_str()).cloned());
        let Some(hero) = hero else {
            ui.set_status("請選擇英雄".into());
            return;
        };
        let (mode, label) = if ranked {
            let lanes = [
                (Position::Top, "積分 · 上路"),
                (Position::Mid, "積分 · 中路"),
                (Position::Jungle, "積分 · 打野"),
                (Position::Adc, "積分 · 下路"),
                (Position::Support, "積分 · 輔助"),
            ];
            let Some(&(position, label)) = lanes.get(lane as usize) else {
                ui.set_status("請選擇位置".into());
                return;
            };
            (Mode::Ranked(position), label)
        } else {
            (Mode::default(), "大亂鬥")
        };
        ui.set_busy(true);
        ui.set_status(format!("正在查詢 {} · {label}…", hero.name).into());
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            let result = Source::new().and_then(|source| source.build(&hero, mode, refresh));
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.set_busy(false);
                match result {
                    Ok(build) => {
                        ui.set_mode_label(label.into());
                        ui.set_status(format!("OP.GG · {}", build.status).into());
                        display(&ui, hero, build.data);
                    }
                    Err(e) => {
                        ui.set_status(format!("{} · {label} 查詢失敗：{e}", hero.name).into())
                    }
                }
            });
        });
    });
    load_roster(&ui, false);
    ui.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier_search_preserves_rank_and_selection_and_clears() {
        let rows = ModelRc::new(VecModel::from(vec![
            TierRow {
                rank: 1,
                alias: "Ahri".into(),
                ..Default::default()
            },
            TierRow {
                rank: 42,
                name: "悟空".into(),
                key: "Wukong".into(),
                alias: "MonkeyKing".into(),
                ..Default::default()
            },
        ]));
        for query in ["空", " KoNG ", "kEyK"] {
            let matches = filtered_tiers(rows.clone(), query);
            assert_eq!(matches.row_count(), 1);
            let row = matches.row_data(0).unwrap();
            assert_eq!(row.rank, 42);
            assert_eq!(row.alias, "MonkeyKing");
        }
        assert_eq!(filtered_tiers(rows.clone(), "zzz").row_count(), 0);
        assert_eq!(filtered_tiers(rows, "").row_count(), 2);
    }
}
