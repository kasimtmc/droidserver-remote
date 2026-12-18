//! DroidServer Remote'un arayüzden bağımsız çekirdeği: eşleştirme metni ([`pairing`]), uçtan uca şifreli kanal
//! ([`channel`]: Noise IK, TCP ya da WebSocket), kanal içindeki akışlar ([`remote`]: durum ve MQTT) ve küçük bir MQTT
//! istemcisi ([`mqtt`]).
//!
//! Kanalın ucu telefondaki DroidServer'dır; aradaki aktarıcılar (Cloudflare, playit) yalnız şifreli baytları görür.
//! Kendi kriptomuz yoktur: Noise `snow` ile, TLS (yalnız Cloudflare'in WebSocket'i için) `rustls` ile.

pub mod channel;
pub mod controls;
pub mod error;
pub mod mqtt;
pub mod pairing;
pub mod remote;

pub use error::{Error, Result};
