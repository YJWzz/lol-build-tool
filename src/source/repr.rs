use crate::{Build, Result};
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

fn choices(
    header: &str,
    field: &str,
    ids: &mut BTreeMap<String, u32>,
    spells: bool,
) -> Result<Vec<String>> {
    let mut result = Vec::new();
    let records = match field.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        Some(inner) => fields(inner)?,
        None => vec![field],
    };
    for record in records {
        let Some((kind, args)) = call(record) else {
            result.extend(names(record, 0)?);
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
        result.extend(labels);
    }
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
        let items = |ids| choices(header, field, ids, false);
        match slot {
            "summary" | "Summary" => build.stats = fields(args)?.into_iter().find_map(stats),
            "runes" | "Runes" | "Rune" => runes(&mut build, header, kind, args)?,
            "starter_items" | "StarterItems" => build.starter = items(&mut build.item_ids)?,
            "boots" | "Boots" => build.boots = items(&mut build.item_ids)?,
            "core_items" => build.core = items(&mut build.item_ids)?,
            "summoner_spells" | "SummonerSpells" => {
                build.spells = choices(header, field, &mut build.spell_ids, true)?;
            }
            "skills" | "Skills" | "SkillMasteries" => build.skills = names(field, 0)?,
            "fourth_items" | "FourthItems" => build.fourth = items(&mut build.item_ids)?,
            "fifth_items" | "FifthItems" => build.fifth = items(&mut build.item_ids)?,
            "sixth_items" | "SixthItems" => build.sixth = items(&mut build.item_ids)?,
            _ => {}
        }
    }
    if build.core.is_empty()
        && build.starter.is_empty()
        && build.primary.is_empty()
        && build.skills.is_empty()
    {
        return Err("此選擇沒有可用的推薦，或 OP.GG 格式已變更".into());
    }
    Ok(build)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(b.skills.len(), 15);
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
        assert_eq!(build.skills, ["Q", "W", "E"]);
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
