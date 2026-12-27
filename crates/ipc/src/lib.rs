//! Yetkisiz arayüz ile yönetici yetkili servis arasındaki dil ve yerel kanal.
//! Her istek ve her yanıt tek satır JSON'dur. Arayüz yalnızca `Request`
//! içindekileri isteyebilir; komut, filtre ya da çalıştırılacak dosya gönderemez.
mod pipe;
mod service_access;

pub use pipe::{connect, Connection, Listener};
pub use service_access::let_users_start;

use serde::{Deserialize, Serialize};

pub const SERVICE: &str = "MyDpi";
pub const PIPE: &str = r"\\.\pipe\MyDpi";
/// Arayüz servisi bununla başlatır: motor, kullanıcı istemeden açılmaz.
pub const IDLE_ARG: &str = "beklemede";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub mode: Mode,
    /// "Yalnızca listem" modunun siteleri.
    pub hosts: Vec<String>,
    /// "Tüm siteler" modunda dokunulmayacak siteler.
    #[serde(default)]
    pub exceptions: Vec<String>,
    /// `mydpi_engine::tune::METHODS` içindeki bir ad.
    pub method: String,
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// Bilgisayar açılınca servis kendiliğinden başlasın. Motor, en son nasıl
    /// bırakıldıysa öyle açılır.
    #[serde(default = "yes")]
    pub boot: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    TumSiteler,
    YalnizcaListem,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Dosya adı (`oyun.exe`) ya da tam yol. Yalnızca karşılaştırılır, çalıştırılmaz.
    pub app: String,
    pub action: RuleAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuleAction {
    /// Bu uygulamanın paketlerine dokunma.
    Dokunma,
    /// Açıkken motoru ve sürücüyü tamamen kapat.
    Kapat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Request {
    /// Durum `seen` numarasından farklı olunca ya da en geç on saniyede yanıtlanır.
    /// Böylece arayüz sürekli sormadan haberdar olur.
    Wait {
        seen: u64,
    },
    Power {
        on: bool,
    },
    Configure {
        config: Config,
    },
    /// Yöntemleri dener, çalışanı ayarlara yazar.
    Tune,
}

/// `Err`: istek neden yerine getirilmedi.
pub type Reply = Result<State, String>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Her değişiklikte artar.
    pub seq: u64,
    pub power: Power,
    /// Motorun açıldığı an, 1970'ten beri milisaniye.
    pub since: Option<u64>,
    /// `Paused` iken kurala uyan uygulamanın dosya adı.
    pub app: Option<String>,
    /// `Error` iken nedeni.
    pub error: Option<String>,
    pub tune: Tune,
    pub config: Config,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Power {
    Off,
    Starting,
    On,
    Stopping,
    /// Açık, ama kuraldaki bir uygulama çalıştığı için motor ve sürücü kapalı.
    Paused,
    /// Açık isteniyor ama açılamıyor. Servis dakikada bir yeniden dener.
    Error,
    /// Motoru ya da sürücüyü başka bir program kapattı. Kullanıcı isteyene ya da
    /// bilgisayar yeniden başlayana kadar denenmez.
    Taken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tune {
    /// Bu açılışta hiç denenmedi.
    Never,
    Running {
        step: u32,
        total: u32,
    },
    Found,
    /// Engelli denenecek site yok; ayar değişmedi.
    NothingToSplit,
    NoInternet,
    NotFound,
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_have_a_fixed_shape() {
        let parse = |t: &str| serde_json::from_str::<Request>(t);
        assert_eq!(parse(r#"{"cmd":"power","on":true}"#).unwrap(), Request::Power { on: true });
        assert_eq!(parse(r#"{"cmd":"wait","seen":3}"#).unwrap(), Request::Wait { seen: 3 });
        assert_eq!(parse(r#"{"cmd":"tune"}"#).unwrap(), Request::Tune);
        for bad in [
            "",
            "[]",
            r#"{"cmd":"run","path":"a.exe"}"#,
            r#"{"cmd":"power"}"#,
            r#"{"cmd":"power","on":true,"filter":"true"}"#,
            r#"{"cmd":"configure","config":{"hosts":[],"method":"x","exe":"a"}}"#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
