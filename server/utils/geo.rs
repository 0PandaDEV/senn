use std::{
    io::Read,
    net::IpAddr,
    path::PathBuf,
    sync::{Arc, RwLock},
    time::{Duration, SystemTime},
};

use maxminddb::{Reader, geoip2};

use super::{config::config, logs};

static DB: RwLock<Option<Arc<Reader<Vec<u8>>>>> = RwLock::new(None);

const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const RETRY: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_SIZE: u64 = 64 * 1024 * 1024;

fn path() -> PathBuf {
    config().data_dir.join("country.mmdb")
}

pub fn country(ip: &str) -> Option<String> {
    let ip: IpAddr = ip.parse().ok()?;
    let db = DB.read().expect("geo lock").clone()?;
    let found = db.lookup(ip).ok()?.decode::<geoip2::Country>().ok()??;
    found.country.iso_code.map(String::from)
}

fn load() {
    if let Ok(reader) = Reader::open_readfile(path()) {
        *DB.write().expect("geo lock") = Some(Arc::new(reader));
    }
}

fn outdated() -> bool {
    std::fs::metadata(path())
        .and_then(|m| m.modified())
        .ok()
        .and_then(|at| SystemTime::now().duration_since(at).ok())
        .is_none_or(|age| age > MAX_AGE)
}

async fn download() -> Result<(), String> {
    let month = jiff::Timestamp::now().strftime("%Y-%m");
    let url = format!("https://download.db-ip.com/free/dbip-country-lite-{month}.mmdb.gz");
    let packed = reqwest::get(url)
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?
        .bytes()
        .await
        .map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(&packed[..])
        .take(MAX_SIZE)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    Reader::from_source(&data[..]).map_err(|e| e.to_string())?;
    let staged = path().with_extension("tmp");
    std::fs::write(&staged, data)
        .and_then(|_| std::fs::rename(&staged, path()))
        .map_err(|e| e.to_string())
}

pub fn start() {
    if !logs::enabled() {
        return;
    }
    load();
    if std::env::var("SENN_GEOIP").is_ok_and(|v| v.trim() == "false") {
        return;
    }
    tokio::spawn(async {
        loop {
            if outdated() {
                match download().await {
                    Ok(()) => load(),
                    Err(e) => tracing::warn!("country database download failed: {e}"),
                }
            }
            tokio::time::sleep(RETRY).await;
        }
    });
}
