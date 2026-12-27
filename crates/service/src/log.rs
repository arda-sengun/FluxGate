//! Küçük, yerel günlük. Alan adı ve adres yazılmaz.
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_SIZE: u64 = 256 * 1024;

pub fn write(message: &str) {
    let Ok(path) = crate::config::dir().map(|d| d.join("service.log")) else { return };
    let full = std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_SIZE);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(!full)
        .truncate(full)
        .open(path);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if let Ok(mut f) = file {
        let _ = writeln!(f, "{now} {message}");
    }
}
