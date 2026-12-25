use crate::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::{BufReader, Read},
};

#[derive(Deserialize, Serialize)]
pub(super) struct Entry {
    pub champion_id: u32,
    pub key: String,
    pub name: String,
    pub tier: u8,
    pub rank: u16,
}

pub(super) fn fetch() -> Result<Vec<Entry>> {
    let mut response = super::client()
        .get("https://op.gg/zh-tw/lol/modes/aram-mayhem")
        .header("Accept", "text/html")
        .call()?;
    parse(response.body_mut().as_reader())
}

pub(super) fn valid(rows: &[Entry]) -> bool {
    let mut ids = HashSet::new();
    rows.len() > 100
        && rows.iter().enumerate().all(|(index, row)| {
            usize::from(row.rank) == index + 1
                && (1..=5).contains(&row.tier)
                && row.champion_id != 0
                && ids.insert(row.champion_id)
                && !row.name.trim().is_empty()
                && !row.key.trim().is_empty()
        })
}

pub(super) fn parse(reader: impl Read) -> Result<Vec<Entry>> {
    // RSC also contains unrelated champions arrays. Buffer only one flat candidate.
    const MARKER: &[u8] = br#"\"champions\":["#;
    let mut bytes = BufReader::new(reader.take(8 * 1024 * 1024)).bytes();
    let mut matched = 0;
    while let Some(byte) = bytes.next() {
        let byte = byte?;
        if byte != MARKER[matched] {
            matched = usize::from(byte == MARKER[0]);
            continue;
        }
        matched += 1;
        if matched != MARKER.len() {
            continue;
        }
        matched = 0;
        // Decode the outer JavaScript string before deserializing the JSON array.
        let mut candidate = b"\"[".to_vec();
        for byte in bytes.by_ref().take(128 * 1024) {
            let byte = byte?;
            candidate.push(byte);
            if byte == b']' {
                candidate.push(b'"');
                if let Ok(mut rows) = serde_json::from_slice::<String>(&candidate)
                    .and_then(|json| serde_json::from_str::<Vec<Entry>>(&json))
                {
                    rows.sort_unstable_by_key(|row| row.rank);
                    if valid(&rows) {
                        return Ok(rows);
                    }
                }
                break;
            }
        }
    }
    Err("找不到有效的 OP.GG 大混戰英雄排行".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(count: u16) -> String {
        let mut page = String::from(r#"\"champions\":[] ... \"champions\":["#);
        page.push_str(include_str!("../../tests/fixtures/opgg-tiers.txt").trim());
        for rank in 3..=count {
            page.push_str(&format!(r#",{{\"key\":\"hero{rank}\",\"name\":\"英雄\",\"champion_id\":{},\"tier\":{},\"rank\":{rank}}}"#, 1000 + rank, if rank < 22 { 1 } else { 2 }));
        }
        page.push_str("]}])</script>");
        page
    }

    #[test]
    fn escaped_rows_are_localized_and_sorted_by_rank() -> Result<()> {
        let rows = parse(page(101).as_bytes())?;
        assert_eq!(rows[0].key, "twistedfate");
        assert_eq!(rows[0].name, "逆命");
        assert_eq!(rows[1].champion_id, 25);
        assert_eq!((rows[20].tier, rows[21].tier), (1, 2));
        Ok(())
    }

    #[test]
    fn cached_rankings_refresh_on_expiry_or_request() -> Result<()> {
        let mut source = super::super::tests::fixture_source(|_| panic!("unexpected MCP"))?;
        source.fetch_tiers = || parse(page(101).as_bytes());
        assert!(source.rankings(false)?.status.contains("OP.GG 大混戰"));
        source.fetch_tiers = || panic!("fresh cache should skip OP.GG");
        assert_eq!(
            source.rankings(false)?.data[0].name.as_deref(),
            Some("逆命")
        );

        let path = source.directory.join("opgg-tiers.json");
        let mut cache: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        cache["timestamp"] = 0.into();
        std::fs::write(path, serde_json::to_vec(&cache)?)?;
        source.fetch_tiers = || parse(page(102).as_bytes());
        assert_eq!(source.rankings(false)?.data.len(), 102);
        source.fetch_tiers = || parse(page(103).as_bytes());
        assert_eq!(source.rankings(true)?.data.len(), 103);
        std::fs::remove_dir_all(source.directory)?;
        Ok(())
    }

    #[test]
    fn rejects_short_duplicate_and_gapped_rankings() {
        assert!(parse(page(100).as_bytes()).is_err());
        for rank in [1, 102] {
            let invalid = page(101).replace(r#"\"rank\":101"#, &format!(r#"\"rank\":{rank}"#));
            assert!(parse(invalid.as_bytes()).is_err());
        }
    }
}
