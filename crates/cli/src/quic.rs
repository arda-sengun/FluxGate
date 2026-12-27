//! QUIC el sıkışması denemesi. Yönetici yetkisi istemez.
use mydpi_core::dns;
use mydpi_engine::doh::Doh;
use std::fmt::Write as _;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

/// `Ok`: sunucudan yanıt geldi (sertifika uyuşmazlığı da yanıttır). `Err`: sessizlik.
async fn handshake(endpoint: &quinn::Endpoint, ip: IpAddr, sni: &str) -> Result<String, String> {
    let connecting = endpoint.connect(SocketAddr::new(ip, 443), sni).map_err(|e| e.to_string())?;
    match tokio::time::timeout(Duration::from_secs(4), connecting).await {
        Err(_) => Err("yanıt yok".into()),
        Ok(Ok(c)) => {
            c.close(0u32.into(), b"");
            Ok("bağlandı".into())
        }
        Ok(Err(quinn::ConnectionError::TimedOut)) => Err("yanıt yok".into()),
        Ok(Err(e)) => Ok(format!("sunucu yanıtladı: {e}")),
    }
}

fn client() -> io::Result<quinn::Endpoint> {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    #[allow(deprecated)] // bkz. engine/src/doh.rs
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![b"h3".to_vec()];
    let crypto =
        quinn::crypto::rustls::QuicClientConfig::try_from(tls).map_err(io::Error::other)?;
    let mut endpoint = quinn::Endpoint::client((Ipv4Addr::UNSPECIFIED, 0).into())?;
    endpoint.set_default_client_config(quinn::ClientConfig::new(Arc::new(crypto)));
    Ok(endpoint)
}

/// (bağlanmak istenen IP'nin sahibi, SNI)
const CASES: [(&str, &str); 5] = [
    ("discord.com", "discord.com"),
    ("discord.com", "example.com"),
    ("cdn.discordapp.com", "cdn.discordapp.com"),
    ("gateway.discord.gg", "gateway.discord.gg"),
    ("www.cloudflare.com", "www.cloudflare.com"),
];

pub fn run() -> io::Result<(String, bool)> {
    let mut r = String::from("== QUIC el sıkışması, her satır 5 deneme\n");
    for (owner, sni) in CASES {
        let _ = writeln!(r, "{owner} adresi, SNI {sni}: {}", attempt(owner, sni)?);
    }
    Ok((r, true))
}

/// `owner`ın gerçek adresine `sni` adıyla aynı anda beş el sıkışma.
pub fn attempt(owner: &str, sni: &'static str) -> io::Result<String> {
    let query = dns::build_query(0, owner, dns::A).expect("geçerli ad");
    let ips = dns::addresses(&Doh::new().resolve(&query).unwrap_or_default());
    let Some(&ip) = ips.first() else { return Ok("DoH başarısız".into()) };
    let runtime = tokio::runtime::Runtime::new()?;
    let _guard = runtime.enter();
    let endpoint = client()?;
    let started = std::time::Instant::now();
    let got = runtime.block_on(async {
        let jobs: Vec<_> = (0..5)
            .map(|_| {
                let endpoint = endpoint.clone();
                tokio::spawn(async move { handshake(&endpoint, ip, sni).await })
            })
            .collect();
        let mut out = Vec::new();
        for j in jobs {
            out.push(j.await.unwrap_or_else(|e| Err(e.to_string())));
        }
        out
    });
    let good = got.iter().filter(|g| g.is_ok()).count();
    let (Ok(first) | Err(first)) = &got[0];
    Ok(format!("{good}/5 ({first}) {:.0?}", started.elapsed()))
}
