//! Uçtan uca şifreli kanal: `Noise_IK_25519_ChaChaPoly_BLAKE2s`. İstemci sunucunun açık anahtarını eşleştirme
//! metninden bilir; ilk mesajda kendi statik anahtarını şifreli gönderir. Sunucu onu eşleştirilmiş istemcilerde arar.
//!
//! Taşıyıcı yoldan bağımsızdır, her Noise mesajı bir çerçevedir: TCP'de 2 bayt (büyük sonlu) uzunluk + mesaj,
//! WebSocket'te bir ikili çerçeve. İlk mesajın yükü JSON (`t`: artan zaman damgası; eşleştirmede `pair` ve `name`),
//! ikincisininki sunucunun yanıtı (`name`: istemcinin kayıtlı adı, `server`: sunucunun adı).

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use snow::StatelessTransportState;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tungstenite::protocol::WebSocket;
use tungstenite::{Message, client};

pub const PROTOCOL: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
/// El sıkışmaya bağlanan sürüm (sunucudakiyle aynı olmalı).
pub const PROLOGUE: &[u8] = b"DroidServer Remote 1";
/// Bir Noise mesajının en büyük boyu.
pub const MAX_MESSAGE: usize = 65535;
const MAC: usize = 16;
/// Şifreli mesaja sığan en büyük düz metin.
pub const MAX_PLAINTEXT: usize = MAX_MESSAGE - MAC;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
/// WebSocket'te okuyan iş parçacığı kilidi bu aralıkla bırakır (yazan da girebilsin).
const WS_POLL: Duration = Duration::from_millis(100);

/// İstemcinin anahtar çifti (kurulumda bir kez üretilir).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    #[serde(with = "key_b64")]
    pub private: [u8; 32],
    #[serde(with = "key_b64")]
    pub public: [u8; 32],
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Identity({})", crate::pairing::encode_key(&self.public))
    }
}

impl Identity {
    pub fn generate() -> Result<Self> {
        let k = snow::Builder::new(PROTOCOL.parse()?).generate_keypair()?;
        Ok(Identity {
            private: k.private.as_slice().try_into().map_err(|_| Error::new("anahtar"))?,
            public: k.public.as_slice().try_into().map_err(|_| Error::new("anahtar"))?,
        })
    }
}

mod key_b64 {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(k: &[u8; 32], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&crate::pairing::encode_key(k))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 32], D::Error> {
        let t = String::deserialize(d)?;
        crate::pairing::decode_key(&t).ok_or_else(|| serde::de::Error::custom("anahtar"))
    }
}

/// İlk mesajın yükü.
#[derive(Serialize)]
pub struct Hello<'a> {
    pub t: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<&'a str>,
}

/// Sunucunun yanıtı.
#[derive(Debug, Clone, Deserialize)]
pub struct Welcome {
    pub ok: bool,
    /// İstemcinin sunucudaki adı.
    pub name: String,
    pub server: String,
}

// ---- taşıyıcı ----

/// Çerçeveleri okuyan uç (tek iş parçacığı).
pub(crate) trait FrameReader: Send {
    /// Sıradaki mesaj; bağlantı kapandıysa hata.
    fn read(&mut self) -> Result<Vec<u8>>;
}

/// Çerçeveleri yazan uç (birçok iş parçacığından, kilitli).
pub(crate) trait FrameWriter: Send {
    fn write(&mut self, message: &[u8]) -> Result<()>;
    fn shutdown(&mut self);
}

struct TcpReader(TcpStream);
struct TcpWriter(TcpStream);

impl FrameReader for TcpReader {
    fn read(&mut self) -> Result<Vec<u8>> {
        let mut len = [0u8; 2];
        self.0.read_exact(&mut len)?;
        let mut m = vec![0u8; u16::from_be_bytes(len) as usize];
        self.0.read_exact(&mut m)?;
        Ok(m)
    }
}

impl FrameWriter for TcpWriter {
    fn write(&mut self, message: &[u8]) -> Result<()> {
        let mut out = Vec::with_capacity(message.len() + 2);
        out.extend_from_slice(&(message.len() as u16).to_be_bytes());
        out.extend_from_slice(message);
        self.0.write_all(&out)?;
        Ok(())
    }

    fn shutdown(&mut self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

/// WebSocket'in altındaki akış: düz TCP (`ws://`) ya da TLS (`wss://`).
enum WsStream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl WsStream {
    fn tcp(&self) -> &TcpStream {
        match self {
            WsStream::Plain(s) => s,
            WsStream::Tls(s) => s.get_ref(),
        }
    }
}

impl Read for WsStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            WsStream::Plain(s) => s.read(buf),
            WsStream::Tls(s) => s.read(buf),
        }
    }
}

impl Write for WsStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            WsStream::Plain(s) => s.write(buf),
            WsStream::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            WsStream::Plain(s) => s.flush(),
            WsStream::Tls(s) => s.flush(),
        }
    }
}

/// WebSocket tek nesnedir: okuyan ve yazan aynı kilidi paylaşır; okuyan kısa zaman aşımıyla bekler.
struct Ws(Arc<Mutex<WebSocket<WsStream>>>);

fn timed_out(e: &tungstenite::Error) -> bool {
    matches!(e, tungstenite::Error::Io(io) if matches!(io.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut))
}

impl FrameReader for Ws {
    fn read(&mut self) -> Result<Vec<u8>> {
        loop {
            let r = self.0.lock().unwrap().read();
            match r {
                Ok(Message::Binary(b)) => return Ok(b.to_vec()),
                Ok(Message::Close(_)) => return Err(Error::new("Sunucu bağlantıyı kapattı")),
                Ok(_) => {}
                Err(e) if timed_out(&e) => std::thread::sleep(Duration::from_millis(5)),
                Err(e) => return Err(Error::new(format!("WebSocket: {e}"))),
            }
        }
    }
}

impl FrameWriter for Ws {
    fn write(&mut self, message: &[u8]) -> Result<()> {
        let mut ws = self.0.lock().unwrap();
        ws.send(Message::binary(message.to_vec())).map_err(|e| Error::new(format!("WebSocket: {e}")))
    }

    fn shutdown(&mut self) {
        if let Ok(mut ws) = self.0.lock() {
            let _ = ws.close(None);
            let _ = ws.get_ref().tcp().shutdown(std::net::Shutdown::Both);
        }
    }
}

fn tcp_connect(host: &str, port: u16) -> Result<TcpStream> {
    let mut last = None;
    for addr in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(s) => {
                s.set_nodelay(true)?;
                return Ok(s);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last.map(Error::from).unwrap_or_else(|| Error::new(format!("{host} çözümlenemedi"))))
}

fn split_host_port(hp: &str, default: u16) -> Result<(String, u16)> {
    if let Some(rest) = hp.strip_prefix('[') {
        let (h, p) = rest.split_once(']').ok_or_else(|| Error::new("adres"))?;
        let port =
            p.strip_prefix(':').map(|p| p.parse().map_err(|_| Error::new("port"))).transpose()?.unwrap_or(default);
        return Ok((h.to_string(), port));
    }
    match hp.rsplit_once(':') {
        Some((h, p)) => Ok((h.to_string(), p.parse().map_err(|_| Error::new("port"))?)),
        None => Ok((hp.to_string(), default)),
    }
}

fn tls_config() -> Arc<rustls::ClientConfig> {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    // ring: saf Rust/asm, Android'de de C araç zinciri istemez (aws-lc-rs isterdi). Kanalın kendisi Noise ile
    // şifrelidir; TLS yalnız Cloudflare'e giden WebSocket'in dış katmanıdır.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    Arc::new(
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("TLS sürümleri")
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

/// Adrese bağlanır: okuyan ve yazan uçlar.
pub(crate) fn open(address: &str) -> Result<(Box<dyn FrameReader>, Box<dyn FrameWriter>)> {
    let a = address.trim();
    if let Some(hp) = a.strip_prefix("tcp://") {
        let (host, port) = split_host_port(hp, 8885)?;
        let s = tcp_connect(&host, port)?;
        return Ok((Box::new(TcpReader(s.try_clone()?)), Box::new(TcpWriter(s))));
    }
    let (tls, rest) = if let Some(r) = a.strip_prefix("wss://") {
        (true, r)
    } else if let Some(r) = a.strip_prefix("ws://") {
        (false, r)
    } else {
        return Err(Error::new(format!("Desteklenmeyen adres: {a}")));
    };
    let hp = rest.split('/').next().unwrap_or(rest);
    let (host, port) = split_host_port(hp, if tls { 443 } else { 80 })?;
    let tcp = tcp_connect(&host, port)?;
    tcp.set_read_timeout(Some(Duration::from_secs(15)))?;
    let stream = if tls {
        let name = rustls::pki_types::ServerName::try_from(host.clone()).map_err(|_| Error::new("alan adı"))?;
        let conn = rustls::ClientConnection::new(tls_config(), name).map_err(|e| Error::new(format!("TLS: {e}")))?;
        WsStream::Tls(Box::new(rustls::StreamOwned::new(conn, tcp)))
    } else {
        WsStream::Plain(tcp)
    };
    let (ws, _) = client(a, stream).map_err(|e| Error::new(format!("WebSocket: {e}")))?;
    ws.get_ref().tcp().set_read_timeout(Some(WS_POLL))?;
    let shared = Arc::new(Mutex::new(ws));
    Ok((Box::new(Ws(shared.clone())), Box::new(Ws(shared))))
}

// ---- Noise ----

/// El sıkışmadan sonra: şifreli okuma/yazma. Nonce'lar sırayla artar; sıra şaşarsa şifre çözülmez.
pub(crate) struct Crypto {
    transport: StatelessTransportState,
}

/// Yazan uç: şifreleme ve gönderme aynı kilitte (nonce sırası gönderim sırasıyla aynı).
pub(crate) struct Sender {
    crypto: Arc<Crypto>,
    writer: Box<dyn FrameWriter>,
    nonce: u64,
}

impl Sender {
    pub fn send(&mut self, plain: &[u8]) -> Result<()> {
        if plain.len() > MAX_PLAINTEXT {
            return Err(Error::new("ileti çok büyük"));
        }
        let mut out = vec![0u8; plain.len() + MAC];
        let n = self.crypto.transport.write_message(self.nonce, plain, &mut out)?;
        self.nonce += 1;
        self.writer.write(&out[..n])
    }

    pub fn shutdown(&mut self) {
        self.writer.shutdown();
    }
}

/// Okuyan uç.
pub(crate) struct Receiver {
    crypto: Arc<Crypto>,
    reader: Box<dyn FrameReader>,
    nonce: u64,
}

impl Receiver {
    pub fn recv(&mut self) -> Result<Vec<u8>> {
        let m = self.reader.read()?;
        let mut out = vec![0u8; m.len()];
        let n = self
            .crypto
            .transport
            .read_message(self.nonce, &m, &mut out)
            .map_err(|_| Error::new("Şifreli kanal bozuldu"))?;
        self.nonce += 1;
        out.truncate(n);
        Ok(out)
    }
}

/// Başlatan tarafın el sıkışması. Sunucu kabul etmezse yanıt vermeden kapatır: "reddedildi" hatası.
pub(crate) fn handshake(
    address: &str,
    identity: &Identity,
    server_key: &[u8; 32],
    hello: &Hello,
) -> Result<(Sender, Receiver, Welcome)> {
    let (mut reader, mut writer) = open(address)?;
    let mut hs = snow::Builder::new(PROTOCOL.parse()?)
        .local_private_key(&identity.private)?
        .remote_public_key(server_key)?
        .prologue(PROLOGUE)?
        .build_initiator()?;
    let payload = serde_json::to_vec(hello).map_err(|e| Error::new(e.to_string()))?;
    let mut buf = vec![0u8; MAX_MESSAGE];
    let n = hs.write_message(&payload, &mut buf)?;
    writer.write(&buf[..n])?;
    let reply = reader.read().map_err(|_| {
        Error::new("Sunucu bağlantıyı reddetti: bu cihaz eşleştirilmemiş ya da iptal edilmiş (kod yanlış ya da süresi dolmuş olabilir)")
    })?;
    let mut out = vec![0u8; reply.len()];
    let n = hs
        .read_message(&reply, &mut out)
        .map_err(|_| Error::new("Sunucunun kimliği doğrulanamadı (anahtar uyuşmuyor)"))?;
    let welcome: Welcome =
        serde_json::from_slice(&out[..n]).map_err(|_| Error::new("Sunucunun yanıtı anlaşılamadı"))?;
    if !welcome.ok {
        return Err(Error::new("Sunucu bağlantıyı reddetti"));
    }
    let crypto = Arc::new(Crypto { transport: hs.into_stateless_transport_mode()? });
    Ok((Sender { crypto: crypto.clone(), writer, nonce: 0 }, Receiver { crypto, reader, nonce: 0 }, welcome))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_and_port() {
        assert_eq!(split_host_port("192.168.0.60:8885", 1).unwrap(), ("192.168.0.60".into(), 8885));
        assert_eq!(split_host_port("[fd00::1]:9", 1).unwrap(), ("fd00::1".into(), 9));
        assert_eq!(split_host_port("x.example.com", 443).unwrap(), ("x.example.com".into(), 443));
    }

    #[test]
    fn identity_round_trips() {
        let id = Identity::generate().unwrap();
        let json = serde_json::to_string(&id).unwrap();
        let back: Identity = serde_json::from_str(&json).unwrap();
        assert_eq!(back, id);
    }
}
