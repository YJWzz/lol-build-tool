use crate::{Augment, Build, Result};
use std::collections::BTreeMap;

// Split only siblings: names may contain commas, quotes and parentheses.
fn fields(input: &str) -> Result<Vec<&str>> {
    let mut out = Vec::new();
    let mut stack = Vec::new();
    let mut quote = None;
    let mut escaped = false;
    let mut start = 0;
    for (i, c) in input.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' => stack.push(')'),
            '[' => stack.push(']'),
            ')' | ']' if stack.pop() != Some(c) => return Err("括號不符".into()),
            ',' if stack.is_empty() => {
                out.push(input[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    if !stack.is_empty() || quote.is_some() {
        return Err("OP.GG 資料不完整".into());
    }
    if !input[start..].trim().is_empty() {
        out.push(input[start..].trim());
    }
    Ok(out)
}

fn call(s: &str) -> Option<(&str, &str)> {
    let (name, args) = s.split_once('(')?;
    Some((name.trim(), args.strip_suffix(')')?))
}

fn names(s: &str, depth: usize) -> Result<Vec<String>> {
    if depth > 10 {
        return Err("資料巢狀層數過多".into());
    }
    if s.starts_with('"') {
        return Ok(vec![serde_json::from_str(s)?]);
    }
    if let Some(text) = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return Ok(vec![text.replace("\\'", "'").replace("\\\\", "\\")]);
    }
    let array = s.strip_prefix('[').and_then(|s| s.strip_suffix(']'));
    let inner = array.or_else(|| call(s).map(|(_, args)| args));
    let mut values = vec![];
    if let Some(inner) = inner {
        for field in fields(inner)? {
            if array.is_some() && field.parse::<u32>().is_ok() {
                values.push(field.to_owned());
            } else {
                values.extend(names(field, depth + 1)?);
            }
        }
    }
    Ok(values)
}

// OP.GG descriptions carry Riot markup tags; keep only readable text.
fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.replace("<br>", " ").chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// Even the *_names fields can contain Riot IDs in zh_TW.
fn localize(values: &mut [String]) {
    for value in values {
        *value = match value.as_str() {
            "1" => "淨化",
            "3" => "虛弱",
            "4" => "閃現",
            "6" => "鬼步",
            "7" => "治癒",
            "11" => "重擊",
            "12" => "傳送",
            "13" => "清晰",
            "14" => "點燃",
            "21" => "光盾",
            "32" => "標記",
            "5001" => "成長生命",
            "5005" => "攻擊速度",
            "5007" => "技能加速",
            "5008" => "適性之力",
            "5010" => "跑速",
            "5011" => "生命值",
            "5013" => "韌性與緩速抗性",
            _ => continue,
        }
        .into();
    }
}

fn columns<'a>(header: &'a str, kind: &str) -> Vec<&'a str> {
    header
        .lines()
        .find_map(|line| {
            let (class, fields) = line.trim().strip_prefix("class ")?.split_once(':')?;
            (class == kind).then(|| fields.split(',').map(str::trim).collect())
        })
        .unwrap_or_default()
}

fn remember(ids: &mut BTreeMap<String, u32>, labels: &[String], raw: &[String]) {
    if raw.len() == labels.len() {
        for (label, value) in labels.iter().zip(raw) {
            if let Ok(id) = value.parse() {
                ids.insert(label.clone(), id);
            }
        }
    }
}

fn choice_rows(
    header: &str,
    field: &str,
    ids: &mut BTreeMap<String, u32>,
    spells: bool,
) -> Result<Vec<Vec<String>>> {
    let mut result = Vec::new();
    let records = match field.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        Some(inner) => fields(inner)?,
        None => vec![field],
    };
    for record in records {
        let Some((kind, args)) = call(record) else {
            result.push(names(record, 0)?);
            continue;
        };
        let cols = columns(header, kind);
        let parts = fields(args)?;
        let get = |key| {
            cols.iter()
                .position(|&c| c == key)
                .and_then(|i| parts.get(i).copied())
        };
        let raw = names(get("ids").unwrap_or(""), 0)?;
        let mut labels = names(get("ids_names").or(get("ids")).unwrap_or(record), 0)?;
        if labels.is_empty() {
            labels.clone_from(&raw);
        }
        if spells {
            localize(&mut labels);
        }
        remember(ids, &labels, &raw);
        result.push(labels);
    }
    result.retain(|row| !row.is_empty());
    Ok(result)
}

fn runes(build: &mut Build, header: &str, kind: &str, args: &str) -> Result<()> {
    let parts = fields(args)?;
    let mut cols = columns(header, kind);
    if cols.is_empty() {
        cols = vec![
            "primary_page_name",
            "primary_rune_names",
            "secondary_page_name",
            "secondary_rune_names",
            "stat_mod_names",
        ];
    }
    let get = |key: &str| {
        let part = cols
            .iter()
            .position(|&c| c == key)
            .and_then(|i| parts.get(i))
            .copied();
        names(part.unwrap_or(""), 0)
    };
    for (page, slot) in [
        ("primary", &mut build.primary),
        ("secondary", &mut build.secondary),
    ] {
        let raw = get(&format!("{page}_rune_ids"))?;
        let mut labels = get(&format!("{page}_rune_names"))?;
        if labels.is_empty() {
            labels.clone_from(&raw);
        }
        remember(&mut build.rune_ids, &labels, &raw);
        *slot = get(&format!("{page}_page_name"))?;
        if slot.is_empty() && !labels.is_empty() {
            slot.push("—".into());
        }
        slot.extend(labels);
    }
    build.mods = get("stat_mod_names")?;
    localize(&mut build.mods);
    Ok(())
}

fn stats(s: &str) -> Option<(u64, f64, f64)> {
    let ("AverageStats", args) = call(s)? else {
        return None;
    };
    let parts = fields(args).ok()?;
    let play = parts.first()?.parse().ok()?;
    let win = parts.get(1)?.parse().ok()?;
    let pick = parts.get(2)?.parse().ok()?;
    ((0.0..=1.0).contains(&win) && (0.0..=1.0).contains(&pick)).then_some((play, win, pick))
}

pub(super) fn augments(text: &str, champion_id: u32) -> Result<Vec<Augment>> {
    let (header, body) = text
        .split_once("LolListAramAugments(")
        .ok_or("無法辨識海克斯增幅格式")?;
    let args = fields(body.trim_end().strip_suffix(')').ok_or("增幅資料不完整")?)?;
    let [id, data] = args.as_slice() else {
        return Err("增幅資料欄位不符".into());
    };
    if id.parse::<u32>()? != champion_id {
        return Err("增幅資料的英雄編號不符".into());
    }
    let Some(("Data", list)) = call(data) else {
        return Err("找不到增幅資料".into());
    };
    let list = list
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or("增幅清單格式錯誤")?;
    let cols = columns(header, "Augment");
    let mut rows = Vec::new();
    for record in fields(list)? {
        let Some(("Augment", args)) = call(record) else {
            return Err("無法辨識增幅項目".into());
        };
        let parts = fields(args)?;
        let keys: &[&str] = match parts.len() {
            n if n == cols.len() => &cols,
            5 => &["id", "name", "tier", "performance", "popular"],
            6 if cols.is_empty() => &["id", "name", "desc", "tier", "performance", "popular"],
            _ => return Err("增幅欄位數量不符".into()),
        };
        let get = |key| keys.iter().position(|&k| k == key).map(|i| parts[i]);
        let required = |key| get(key).ok_or("缺少增幅欄位");
        // OP.GG returns tier-5 rows with null name/desc; skip unlocalized rows.
        if matches!(required("name")?, "null" | "None" | "\"\"") {
            continue;
        }
        let row = Augment {
            rarity: None,
            icon_url: None,
            id: required("id")?.parse()?,
            name: names(required("name")?, 0)?
                .into_iter()
                .next()
                .ok_or("缺少增幅名稱")?,
            desc: strip_tags(&names(get("desc").unwrap_or(""), 0)?.join(" ")),
            tier: required("tier")?.parse()?,
            performance: required("performance")?.parse()?,
            popular: required("popular")?.parse()?,
        };
        if row.name.is_empty()
            || !row.performance.is_finite()
            || !(0.0..=1.0).contains(&row.popular)
        {
            return Err("增幅資料格式錯誤".into());
        }
        rows.push(row);
    }
    rows.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then_with(|| b.performance.total_cmp(&a.performance))
            .then_with(|| b.popular.total_cmp(&a.popular))
    });
    Ok(rows)
}

pub(super) fn parse(text: &str) -> Result<Build> {
    let (header, body) = text
        .split_once("LolGetChampionAnalysis(")
        .ok_or("無法辨識 OP.GG 分析格式")?;
    let Some(body) = body.trim_end().strip_suffix(')') else {
        return Err("無法辨識 OP.GG 分析格式".into());
    };
    let data = fields(body)?
        .into_iter()
        .filter_map(call)
        .find(|(name, _)| *name == "Data")
        .ok_or("找不到分析資料")?
        .1;
    let columns = columns(header, "Data");
    let values = fields(data)?;
    if !columns.is_empty() && columns.len() != values.len() {
        return Err("OP.GG 欄位數量不符".into());
    }
    let mut build = Build::default();
    let mut options = ["fourth_items", "fifth_items", "sixth_items"].into_iter();
    for (i, field) in values.into_iter().enumerate() {
        let (kind, args) = call(field).unwrap_or(("", ""));
        // Prefer the declared slot: four different records can all say CoreItems.
        let slot = columns.get(i).copied().unwrap_or_else(|| match kind {
            "CoreItems" if build.core.is_empty() => "core_items",
            "CoreItems" if build.boots.is_empty() && build.primary.is_empty() => "boots",
            "CoreItems" if build.starter.is_empty() && build.primary.is_empty() => "starter_items",
            "CoreItems" => "summoner_spells",
            _ if field.starts_with('[') => options.next().unwrap_or(""),
            _ => kind,
        });
        let items =
            |ids| -> Result<Vec<String>> { Ok(choice_rows(header, field, ids, false)?.concat()) };
        match slot {
            "summary" | "Summary" => build.stats = fields(args)?.into_iter().find_map(stats),
            "runes" | "Runes" | "Rune" => runes(&mut build, header, kind, args)?,
            "starter_items" | "StarterItems" | "core_items" => {
                let mut rows = choice_rows(header, field, &mut build.item_ids, false)?.into_iter();
                let first = rows.next().unwrap_or_default();
                if slot == "core_items" {
                    build.core = first;
                    build.core_options = rows.collect();
                } else {
                    build.starter = first;
                    build.starter_options = rows.collect();
                }
            }
            "boots" | "Boots" => build.boots = items(&mut build.item_ids)?,
            "summoner_spells" | "SummonerSpells" => {
                build.spells = choice_rows(header, field, &mut build.spell_ids, true)?.concat();
            }
            "fourth_items" | "FourthItems" => build.fourth = items(&mut build.item_ids)?,
            "fifth_items" | "FifthItems" => build.fifth = items(&mut build.item_ids)?,
            "sixth_items" | "SixthItems" => build.sixth = items(&mut build.item_ids)?,
            _ => {}
        }
    }
    if build.core.is_empty() && build.starter.is_empty() && build.primary.is_empty() {
        return Err("此選擇沒有可用的推薦，或 OP.GG 格式已變更".into());
    }
    Ok(build)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_unlocalized_augments_and_keeps_readable_line_breaks() {
        let rows = augments(
            r#"LolListAramAugments(103,Data([Augment(1,null,null,5,1,0),Augment(2,"測試","<status>加速</status><br><br>兩秒",5,80,0.1)]))"#,
            103,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].desc, "加速 兩秒");
    }

    #[test]
    fn grades_use_champion_tier_then_performance_and_keep_cutoff_ties() {
        let rows = augments(
            r#"LolListAramAugments(103,Data([Augment(1001,"甲",5,170,0),Augment(1007,"乙",3,80,0),Augment(3071,"丙",4,95,0),Augment(1002,"丁",3,90,0),Augment(1004,"戊",3,90,0)]))"#,
            103,
        )
        .unwrap();
        let graded = crate::augment_rows(&rows);
        assert_eq!(
            graded
                .iter()
                .map(|a| (a.grade.as_str(), a.rarity))
                .collect::<Vec<_>>(),
            [("S", 2), ("S", 3), ("A", 1), ("B", 2), ("C", 3)]
        );
    }

    #[test]
    fn augment_fixture_orders_tiers_then_scores_and_accepts_optional_descriptions() {
        let text = include_str!("../../tests/fixtures/ahri-augments.txt");
        let rows = augments(text, 103).unwrap();
        assert_eq!(
            rows.iter().map(|a| a.id).collect::<Vec<_>>(),
            [3071, 3072, 3073]
        );
        assert_eq!(rows[0].name, "鋼管爆破");
        assert_eq!(
            (rows[0].tier, rows[0].performance, rows[0].popular),
            (3, 83.72, 0.21)
        );
        assert!(rows[0].desc.is_empty());
        assert_eq!(rows[1].desc, "施放技能後, 加速 (2 秒)");
        assert!(augments(text, 104).is_err());
        assert!(augments("LolListAramAugments(103,Data([Augment(1,'A',3)]))", 103).is_err());
    }

    #[test]
    fn live_capture_uses_data_header_and_translates_ids() {
        let b = parse(include_str!("../../tests/fixtures/ahri-mid.txt")).unwrap();
        assert_eq!(b.starter, ["多蘭之戒", "生命藥水", "生命藥水"]);
        assert_eq!(b.boots, ["法師之靴"]);
        assert_eq!(b.core, ["惡意", "黯影之炎", "中婭沙漏"]);
        assert_eq!(b.spells, ["閃現", "點燃"]);
        assert_eq!(b.mods, ["攻擊速度", "適性之力", "成長生命"]);
        assert_eq!(b.secondary, ["巫術", "卓越", "附魔之帶"]);
        assert_eq!(b.sixth.len(), 3);
    }

    #[test]
    fn analysis_keeps_alternative_rows_and_item_ids() {
        let b = parse(r#"class Data: core_items,starter_items,boots
class CoreItems: ids,ids_names

LolGetChampionAnalysis(Data([CoreItems([1,2],["A","B"]),CoreItems([2,3],["B","C"])],[CoreItems([4],["D"]),CoreItems([5,5],["E","E"])],[CoreItems([6],["F"]),CoreItems([7],["G"])]))"#).unwrap();
        assert_eq!(b.core, ["A", "B"]);
        assert_eq!(b.core_options, [["B", "C"]]);
        assert_eq!(b.starter_options, [["E", "E"]]);
        assert_eq!(b.boots, ["F", "G"]);
        assert_eq!(b.item_ids["C"], 3);
    }

    #[test]
    fn captured_brief_excerpt() {
        let build = parse(r#"LolGetChampionAnalysis("阿璃",Data(Summary(AverageStats(242659,0.51,0.11)),CoreItems(["惡意","隼影之炎","中婭沙漏"],7378,3851,0.12)))"#).unwrap();
        assert_eq!(build.stats, Some((242659, 0.51, 0.11)));
        assert_eq!(build.core, ["惡意", "隼影之炎", "中婭沙漏"]);
    }

    #[test]
    fn repeated_records_nested_options_and_escaped_strings() {
        let build = parse(r#"LolGetChampionAnalysis("阿璃",Data(StarterItems(['多蘭之戒']),Boots(["法師之靴"]),CoreItems(["惡意"]),[FourthItems(["A, (B)"]),FourthItems(["C"])],[],[SixthItems(["D"])],Runes("主宰",["電刑"],"巫術",["焦灼"],["攻速"]),CoreItems(["閃現","傳送"]),Skills(["Q","W","E"])))"#).unwrap();
        assert_eq!(build.fourth, ["A, (B)", "C"]);
        assert!(build.fifth.is_empty());
        assert_eq!(build.sixth, ["D"]);
        assert_eq!(build.primary, ["主宰", "電刑"]);
        assert_eq!(build.secondary, ["巫術", "焦灼"]);
        assert_eq!(build.mods, ["攻速"]);
        assert_eq!(build.core, ["惡意"]);
        assert_eq!(build.spells, ["閃現", "傳送"]);
    }

    #[test]
    fn rejects_truncation_and_unknown_payloads() {
        for text in [
            "error",
            "LolGetChampionAnalysis(Data())",
            "LolGetChampionAnalysis(Data(CoreItems([)))",
        ] {
            assert!(parse(text).is_err());
        }
    }
}
