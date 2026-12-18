//! Eşleştirme metni: telefondaki DroidServer'ın Remote ekranında gösterilen QR'ın içeriği.
//!
//! `dsremote://pair?v=1&k=<sunucunun açık anahtarı, base64url>&c=<tek kullanımlık kod>&n=<sunucunun adı>&a=<adres>…`
//! Adresler sırayla denenir: `tcp://ip:port` (yerel ağ, doğrudan erişim, Tailscale, playit) ya da
//! `wss://alan/remote` (Cloudflare).

use crate::error::{Error, Result};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairing {
    pub server_key: [u8; 32],
    pub code: Option<String>,
    pub server_name: String,
    pub addresses: Vec<String>,
}

/// Eşleştirme metnini çözer.
pub fn parse(text: &str) -> Result<Pairing> {
    let bad = || Error::new("Bu bir DroidServer Remote eşleştirme metni değil");
    let rest = text.trim().strip_prefix("dsremote://pair?").ok_or_else(bad)?;
    let (mut version, mut key, mut code, mut name, mut addresses) = (None, None, None, None, Vec::new());
    for part in rest.split('&') {
        let (k, v) = part.split_once('=').unwrap_or((part, ""));
        let v = percent_decode(v).ok_or_else(bad)?;
        match k {
            "v" => version = Some(v),
            "k" => key = Some(v),
            "c" => code = Some(v),
            "n" => name = Some(v),
            "a" => addresses.push(v),
            _ => {}
        }
    }
    if version.as_deref() != Some("1") {
        return Err(Error::new("Eşleştirme metninin sürümü desteklenmiyor; DroidServer Remote'u güncelleyin"));
    }
    let server_key = decode_key(&key.ok_or_else(bad)?).ok_or_else(bad)?;
    addresses.retain(|a| valid_address(a));
    if addresses.is_empty() {
        return Err(Error::new("Eşleştirme metninde adres yok"));
    }
    Ok(Pairing {
        server_key,
        code: code.filter(|c| !c.is_empty()),
        server_name: name.filter(|n| !n.is_empty()).unwrap_or_else(|| "DroidServer".into()),
        addresses,
    })
}

/// Desteklenen adres: `tcp://host:port`, `ws://…`, `wss://…`.
pub fn valid_address(a: &str) -> bool {
    let a = a.trim();
    a.strip_prefix("tcp://").is_some_and(|h| h.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()))
        || a.starts_with("wss://")
        || a.starts_with("ws://")
}

/// Anahtar: base64url (eşleştirme metni) ya da standart base64 (sunucunun listesi).
pub fn decode_key(text: &str) -> Option<[u8; 32]> {
    let bytes = URL_SAFE_NO_PAD.decode(text.trim()).or_else(|_| STANDARD.decode(text.trim())).ok()?;
    bytes.try_into().ok()
}

pub fn encode_key(key: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(key)
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_phones_text() {
        let key = encode_key(&[7u8; 32]);
        let text = format!(
            "dsremote://pair?v=1&k={key}&c=123456&n=Ev+sunucusu&a=tcp%3A%2F%2F192.168.0.60%3A8885&a=wss%3A%2F%2Fx.trycloudflare.com%2Fremote&a=ftp%3A%2F%2Fx"
        );
        let p = parse(&text).unwrap();
        assert_eq!(p.server_key, [7u8; 32]);
        assert_eq!(p.code.as_deref(), Some("123456"));
        assert_eq!(p.server_name, "Ev sunucusu");
        assert_eq!(p.addresses, vec!["tcp://192.168.0.60:8885", "wss://x.trycloudflare.com/remote"]);
    }

    #[test]
    fn rejects_other_text() {
        assert!(parse("https://example.com").is_err());
        assert!(parse("dsremote://pair?v=2&k=AAAA&a=tcp%3A%2F%2Fx%3A1").is_err());
        assert!(parse(&format!("dsremote://pair?v=1&k={}", encode_key(&[1u8; 32]))).is_err());
    }
}
