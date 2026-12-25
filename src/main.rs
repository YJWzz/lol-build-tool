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
    skills: Vec<String>,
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
    filtered: Vec<Champion>,
    current: Arc<()>,
    icon_queue: Option<std::sync::mpsc::Sender<Icon>>,
    augments: ModelRc<AugmentRow>,
    augment_icons: Vec<(u32, Option<String>)>,
    version: String,
}

impl Selection {
    fn filter(&mut self, ui: &App, query: &str) {
        let query = query.trim().to_ascii_lowercase();
        self.filtered = self
            .all
            .iter()
            .filter(|c| c.name.contains(&query) || c.id.to_ascii_lowercase().contains(&query))
            .cloned()
            .collect();
        ui.set_champions(model(
            self.filtered
                .iter()
                .map(|c| format!("{}  {}", c.name, c.id)),
        ));
        ui.set_selected(if self.filtered.is_empty() { -1 } else { 0 });
        ui.set_status(format!("符合條件：{} 位英雄", self.filtered.len()).into());
    }
}

fn display(ui: &App, hero: Champion, b: Build) {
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
    ui.set_skills(model(b.skills.into_iter()));
    ui.set_mods(model(b.mods.into_iter()));
    SELECTION.with_borrow_mut(|s| {
        s.version = hero.version.clone();
        s.icon_queue = None;
        let augments = b.augments.unwrap_or_default();
        s.augments = ModelRc::new(VecModel::from(augment_rows(&augments)));
        s.augment_icons = augments.into_iter().map(|a| (a.id, a.icon_url)).collect();
    });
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
    ui.set_loadout(Loadout {
        core: group(b.core, &b.item_ids, Icon::Item),
        starter: group(b.starter, &b.item_ids, Icon::Item),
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
    let (name, groups): (_, &[ModelRc<Pick>]) = match icon {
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
            &[b.starter, b.boots, b.core, b.fourth, b.fifth, b.sixth],
        ),
        Icon::Rune(name, _) => (name, &[b.primary, b.secondary]),
        Icon::Spell(name, _) => (name, &[b.spells]),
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
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_busy(false);
            match result {
                Ok(list) => {
                    SELECTION.with_borrow_mut(|s| {
                        s.all = list.data;
                        s.filter(&ui, &ui.get_query());
                    });
                    ui.set_status(
                        format!("英雄名單：{} · 選擇英雄後按「查詢」", list.status).into(),
                    );
                }
                Err(e) => ui.set_status(format!("名單載入失敗，請更新英雄名單：{e}").into()),
            }
        });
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
    ui.on_filter(move |query| {
        SELECTION.with_borrow_mut(|s| s.filter(&weak.unwrap(), &query));
    });
    let weak = ui.as_weak();
    ui.on_reload(move || load_roster(&weak.unwrap(), true));
    let weak = ui.as_weak();
    ui.on_filter_augments(move || filter_augments(&weak.unwrap()));
    let weak = ui.as_weak();
    ui.on_request_icon(move |slot| request_icon(&weak.unwrap(), slot as usize));
    let weak = ui.as_weak();
    ui.on_fetch(move |index, ranked, lane, refresh| {
        let ui = weak.unwrap();
        let hero = SELECTION.with_borrow(|s| s.filtered.get(index as usize).cloned());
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
