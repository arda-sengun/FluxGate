//! Kuraldaki uygulamaların çalışıp çalışmadığını ucuza izler.
use mydpi_core::apps::AppMatch;
use mydpi_divert::{image_path, process_ids, running};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Süreç numaraları yeniden kullanılabildiği için arada bir her şeye baştan bakılır.
const FULL_SCAN_EVERY: Duration = Duration::from_secs(2);

pub struct Watcher {
    apps: Vec<AppMatch>,
    known: HashSet<u32>,
    matched: HashMap<u32, String>,
    last_full: Option<Instant>,
}

impl Watcher {
    pub fn new(apps: Vec<AppMatch>) -> Self {
        Self { apps, known: HashSet::new(), matched: HashMap::new(), last_full: None }
    }

    pub fn is_idle(&self) -> bool {
        self.apps.is_empty()
    }

    /// Kuraldaki uygulamalardan en az biri çalışıyor mu?
    pub fn any_running(&mut self) -> bool {
        if self.apps.is_empty() {
            return false;
        }
        let ids = process_ids();
        let due = self.last_full.is_none_or(|t| t.elapsed() >= FULL_SCAN_EVERY);
        // Liste alınamadıysa ya da yeni bir sürecin adı okunamadıysa tam tarama.
        let quick = !due && ids.is_some_and(|ids| self.check_new(ids));
        if !quick {
            self.scan_all();
        }
        !self.matched.is_empty()
    }

    /// Son bakışta çalıştığı görülen uygulamalardan birinin dosya adı.
    pub fn seen(&self) -> Option<&str> {
        self.matched.values().map(String::as_str).min()
    }

    fn check_new(&mut self, ids: HashSet<u32>) -> bool {
        self.matched.retain(|p, _| ids.contains(p));
        let mut complete = true;
        for &pid in ids.difference(&self.known) {
            match image_path(pid) {
                Some(path) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    if self.apps.iter().any(|a| a.accepts(&name, || Some(&path))) {
                        self.matched.insert(pid, name.into_owned());
                    }
                }
                None => complete = false,
            }
        }
        self.known = ids;
        complete
    }

    fn scan_all(&mut self) {
        // Geçici bir hatada son bilinen durum korunur.
        let Ok(list) = running() else { return };
        self.last_full = Some(Instant::now());
        self.known = list.iter().map(|(pid, _)| *pid).collect();
        let apps = &self.apps;
        let is_match =
            |pid: u32, name: &str| apps.iter().any(|a| a.accepts(name, || image_path(pid)));
        self.matched = list.into_iter().filter(|(pid, name)| is_match(*pid, name)).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn sees_start_and_exit_without_a_full_scan() {
        let name = "mydpi-izleme-denemesi.exe";
        let exe = std::env::temp_dir().join(name);
        let root = std::env::var("SystemRoot").unwrap();
        std::fs::copy(format!("{root}\\System32\\sort.exe"), &exe).unwrap();
        let mut w = Watcher::new(vec![AppMatch::parse(name).unwrap()]);
        assert!(!w.any_running());
        // sort.exe girdisi kapanana kadar bekler.
        let mut child =
            Command::new(&exe).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        w.last_full = Some(Instant::now());
        assert!(w.any_running());
        assert_eq!(w.seen(), Some(name));
        child.kill().unwrap();
        child.wait().unwrap();
        // Windows kapanan süreci listeden kısa bir süre sonra silebilir.
        let limit = Instant::now() + Duration::from_secs(2);
        loop {
            w.last_full = Some(Instant::now());
            if !w.any_running() {
                break;
            }
            assert!(Instant::now() < limit, "kapanan süreç hâlâ çalışıyor görünüyor");
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = std::fs::remove_file(exe);
    }
}
