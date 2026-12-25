#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod source;

use serde::{Deserialize, Serialize};
use source::{Mode, Position, Source};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Deserialize, Serialize)]
struct Champion {
    id: String,
    name: String,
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

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, rc::Rc};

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

fn display(ui: &App, b: Build) {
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
    ui.set_details(model(
        [
            b.starter,
            b.boots,
            b.core,
            b.fourth,
            b.fifth,
            b.sixth,
            b.primary,
            b.secondary,
            b.mods,
            b.spells,
            b.skills,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, parts)| parts.join(if i == 10 { " → " } else { "  ·  " })),
    ));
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
                        ui.set_heading(format!("{}  /  {label}", hero.name).into());
                        ui.set_status(format!("OP.GG · {}", build.status).into());
                        display(&ui, build.data);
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
