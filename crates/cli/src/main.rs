//! Geliştirme ve ölçüm aracı. Yönetici yetkisi ister.
mod compare;
mod ladder;
mod probe;
mod quic;
mod rules;
mod selftest;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (result, out) = match args[..] {
        // Kural denemelerinde oyun yerine geçen, hiçbir şey yapmayan süreç.
        ["bekle", seconds] => {
            std::thread::sleep(std::time::Duration::from_secs(seconds.parse().unwrap_or(1)));
            return;
        }
        // Başka bir programın sürücüyü kullanmasını taklit eder.
        ["tut", seconds] => (rules::hold(seconds.parse().unwrap_or(1)), None),
        ["kural", service, out] => (rules::run(service), Some(out)),
        ["izleme-maliyeti"] => (rules::watch_cost(), None),
        ["karsilastir", "engelsiz", out] => (compare::free(), Some(out)),
        ["karsilastir", "engelli", out] => (compare::blocked(), Some(out)),
        ["quic"] => (quic::run(), None),
        ["ladder", out] => (ladder::run(), Some(out)),
        ["selftest", only] => (selftest::run(only), None),
        ["selftest", only, out] => (selftest::run(only), Some(out)),
        _ => {
            eprintln!("kullanım: mydpi selftest|ladder|quic [rapor-dosyası]");
            std::process::exit(2);
        }
    };
    let (text, code) = match result {
        Ok((text, true)) => (text, 0),
        Ok((text, false)) => (text, 1),
        Err(e) => (format!("HATA: {e}\n"), 1),
    };
    print!("{text}");
    if let Some(path) = out {
        let _ = std::fs::write(path, text);
    }
    std::process::exit(code);
}
