use crate::Result;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Serialize, Deserialize)]
struct Entry<T> {
    timestamp: u64,
    data: T,
}

pub(super) fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    fs::create_dir_all(path.parent().ok_or("快取路徑錯誤")?)?;
    let temp = path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&temp, bytes)?;
    fs::rename(temp, path)?;
    Ok(())
}

pub struct Loaded<T> {
    pub data: T,
    pub status: String,
}

pub(super) fn directory() -> Result<PathBuf> {
    let root = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
    };
    Ok(root.ok_or("找不到快取目錄")?.join("lol-build-tool"))
}

pub(super) fn load<T: Serialize + DeserializeOwned>(
    path: &Path,
    refresh: bool,
    fetch: impl FnOnce() -> Result<T>,
) -> Result<Loaded<T>> {
    load_with_ttl(path, refresh, u64::MAX, fetch)
}

pub(super) fn load_with_ttl<T: Serialize + DeserializeOwned>(
    path: &Path,
    refresh: bool,
    ttl_seconds: u64,
    fetch: impl FnOnce() -> Result<T>,
) -> Result<Loaded<T>> {
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|t| t.as_secs())
    };
    if !refresh {
        match fs::read(path) {
            Ok(bytes) => {
                let entry: Entry<T> = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("快取損毀，請重新整理：{e}"))?;
                let age = now()?.saturating_sub(entry.timestamp);
                if age < ttl_seconds {
                    return Ok(Loaded {
                        data: entry.data,
                        status: format!("本機快取 · {} 分鐘前", age / 60),
                    });
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    let data = fetch()?;
    let persist = || -> Result<()> {
        let bytes = serde_json::to_vec(&Entry {
            timestamp: now()?,
            data: &data,
        })?;
        save(path, &bytes)
    };
    let status = match persist() {
        Ok(()) => "已更新".into(),
        Err(e) => format!("無法儲存快取：{e}"),
    };
    Ok(Loaded { data, status })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_hit_skips_fetch_and_failed_refresh_preserves_data() -> Result<()> {
        let file = env::temp_dir().join(format!("lol-cache-{}-test.json", std::process::id()));
        load(&file, true, || Ok(42))?;
        assert!(load::<i32>(&file, true, || Err("offline".into())).is_err());
        assert_eq!(
            load::<i32>(&file, false, || panic!("network"))
                .unwrap()
                .data,
            42
        );
        fs::remove_file(file)?;
        Ok(())
    }
}
