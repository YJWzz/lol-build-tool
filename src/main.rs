#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod source;

use serde::{Deserialize, Serialize};
use source::{Icon, Icons, Mode, Position, Source};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Deserialize, Serialize)]
struct Champion {
    id: String,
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
struct Build {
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

use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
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
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let icons = match Icons::new(hero.version) {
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
            let token = current.clone();
            if weak
                .upgrade_in_event_loop(move |ui| {
                    if token.upgrade().is_none() {
                        return;
                    }
                    match Image::load_from_path(&path) {
                        Ok(image) => set_icon(&ui, job, image),
                        Err(_) => {
                            eprintln!("無法讀取圖示：{}", path.display());
                            let _ = std::fs::remove_file(path);
                        }
                    }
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
            let result = Source::new().and_then(|source| source.build(&hero.id, mode, refresh));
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
