//! Kanal içindeki akışlar. Her şifreli mesaj bir çerçevedir: `[tür (1 bayt)][akış (2 bayt)][veri]`.
//! Türler: `OPEN` (veri: hizmet adı), `DATA`, `CLOSE`, `PING`/`PONG` (akış 0). Hizmetler (sunucuda): `status` (MQTT
//! durumu JSON, sonra akış kapanır) ve `mqtt` (broker'a ham MQTT akışı; kimlik eşleştirmeden gelir).

use crate::channel::{self, Hello, Identity, MAX_PLAINTEXT, Sender, Welcome};
use crate::error::{Error, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const OPEN: u8 = 1;
const DATA: u8 = 2;
const CLOSE: u8 = 3;
const PING: u8 = 4;
const PONG: u8 = 5;
const PING_EVERY: Duration = Duration::from_secs(25);
/// Akış verisi bu boydan parçalara bölünür.
const CHUNK: usize = 60_000;

/// Akışa gelen.
#[derive(Debug)]
pub enum Event {
    Data(Vec<u8>),
    Closed,
}

struct Inner {
    sender: Mutex<Sender>,
    streams: Mutex<HashMap<u16, mpsc::Sender<Event>>>,
    next: AtomicU16,
    closed: AtomicBool,
}

impl Inner {
    fn frame(&self, kind: u8, id: u16, data: &[u8]) -> Result<()> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(Error::new("Bağlantı kapandı"));
        }
        let mut m = Vec::with_capacity(data.len() + 3);
        m.push(kind);
        m.extend_from_slice(&id.to_be_bytes());
        m.extend_from_slice(data);
        let r = self.sender.lock().unwrap().send(&m);
        if r.is_err() {
            self.close();
        }
        r
    }

    fn close(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        self.sender.lock().unwrap().shutdown();
        for (_, tx) in self.streams.lock().unwrap().drain() {
            let _ = tx.send(Event::Closed);
        }
    }
}

/// Sunucuyla açık kanal. Klonlanabilir; son kopya düşünce kapanmaz, [`Remote::close`] kapatır.
#[derive(Clone)]
pub struct Remote {
    inner: Arc<Inner>,
    /// Sunucunun bu istemciye verdiği ad.
    pub client_name: String,
    pub server_name: String,
    /// Bağlanılan adres.
    pub address: String,
}

/// Bağlanırken eşleştirme bilgisi (yalnız ilk kez).
#[derive(Debug, Clone, Default)]
pub struct Pair {
    pub code: String,
    pub name: String,
}

impl Remote {
    /// [`addresses`]'i sırayla dener; ilk el sıkışan kanalı döner. [`stamp`] her bağlantıda artmalıdır (sunucu eski
    /// damgayı tekrar sayar ve reddeder). Reddedilen el sıkışmada diğer adresler denenmez.
    pub fn connect(
        addresses: &[String],
        identity: &Identity,
        server_key: &[u8; 32],
        stamp: u64,
        pair: Option<&Pair>,
    ) -> Result<Remote> {
        let hello = Hello { t: stamp, pair: pair.map(|p| p.code.as_str()), name: pair.map(|p| p.name.as_str()) };
        let mut errors = Vec::new();
        for (i, address) in addresses.iter().enumerate() {
            // Aynı ilk mesaj iki kez gönderilmez: sonraki adreste damga bir artar.
            let hello = Hello { t: stamp + i as u64, ..hello };
            match channel::handshake(address, identity, server_key, &hello) {
                Ok((sender, receiver, welcome)) => return Ok(Self::start(sender, receiver, welcome, address.clone())),
                Err(e) if e.0.starts_with("Sunucu bağlantıyı reddetti") || e.0.starts_with("Sunucunun kimliği") => {
                    return Err(e);
                }
                Err(e) => errors.push(format!("{address}: {e}")),
            }
        }
        Err(Error::new(if errors.is_empty() { "Adres yok".to_string() } else { errors.join("\n") }))
    }

    /// Kaç damga kullanıldı ([`connect`] adres başına bir tane harcar).
    pub fn stamps_used(addresses: &[String]) -> u64 {
        addresses.len().max(1) as u64
    }

    fn start(sender: Sender, mut receiver: channel::Receiver, welcome: Welcome, address: String) -> Remote {
        let inner = Arc::new(Inner {
            sender: Mutex::new(sender),
            streams: Mutex::new(HashMap::new()),
            next: AtomicU16::new(1),
            closed: AtomicBool::new(false),
        });
        let reader = inner.clone();
        std::thread::Builder::new()
            .name("remote-read".into())
            .spawn(move || {
                while let Ok(m) = receiver.recv() {
                    if m.len() < 3 {
                        break;
                    }
                    let id = u16::from_be_bytes([m[1], m[2]]);
                    match m[0] {
                        DATA => {
                            if let Some(tx) = reader.streams.lock().unwrap().get(&id) {
                                let _ = tx.send(Event::Data(m[3..].to_vec()));
                            }
                        }
                        CLOSE => {
                            if let Some(tx) = reader.streams.lock().unwrap().remove(&id) {
                                let _ = tx.send(Event::Closed);
                            }
                        }
                        PING => {
                            let _ = reader.frame(PONG, 0, &[]);
                        }
                        _ => {}
                    }
                }
                reader.close();
            })
            .expect("iş parçacığı");
        let pinger = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("remote-ping".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(PING_EVERY);
                    let Some(inner) = pinger.upgrade() else { break };
                    if inner.closed.load(Ordering::SeqCst) || inner.frame(PING, 0, &[]).is_err() {
                        break;
                    }
                }
            })
            .expect("iş parçacığı");
        Remote { inner, client_name: welcome.name, server_name: welcome.server, address }
    }

    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::SeqCst)
    }

    pub fn close(&self) {
        self.inner.close();
    }

    /// Sunucudaki bir hizmete akış açar.
    pub fn open(&self, service: &str) -> Result<Stream> {
        let id = loop {
            let id = self.inner.next.fetch_add(1, Ordering::SeqCst);
            if id != 0 {
                break id;
            }
        };
        let (tx, rx) = mpsc::channel();
        self.inner.streams.lock().unwrap().insert(id, tx);
        self.inner.frame(OPEN, id, service.as_bytes())?;
        Ok(Stream { writer: StreamWriter { inner: self.inner.clone(), id }, rx, buffer: Vec::new() })
    }

    /// MQTT durumu: cihazlar, bağlı istemciler, son mesajlar.
    pub fn status(&self) -> Result<Status> {
        let s = self.open("status")?;
        let mut json = Vec::new();
        loop {
            match s.rx.recv_timeout(Duration::from_secs(15)) {
                Ok(Event::Data(d)) => json.extend_from_slice(&d),
                Ok(Event::Closed) => break,
                Err(_) => return Err(Error::new("Sunucu yanıt vermedi")),
            }
        }
        if json.is_empty() {
            return Err(Error::new("MQTT telefonda kapalı"));
        }
        serde_json::from_slice(&json).map_err(|e| Error::new(format!("Durum anlaşılamadı: {e}")))
    }
}

/// Akışın yazan ucu (klonlanabilir, iş parçacıkları arasında paylaşılır).
#[derive(Clone)]
pub struct StreamWriter {
    inner: Arc<Inner>,
    id: u16,
}

impl StreamWriter {
    pub fn write(&self, bytes: &[u8]) -> Result<()> {
        for chunk in bytes.chunks(CHUNK.min(MAX_PLAINTEXT - 3)) {
            self.inner.frame(DATA, self.id, chunk)?;
        }
        Ok(())
    }

    pub fn close(&self) {
        if self.inner.streams.lock().unwrap().remove(&self.id).is_some() {
            let _ = self.inner.frame(CLOSE, self.id, &[]);
        }
    }
}

/// Açık akış: yazan uç ve gelen baytlar.
pub struct Stream {
    pub writer: StreamWriter,
    rx: Receiver<Event>,
    buffer: Vec<u8>,
}

impl Stream {
    /// En az [`n`] bayt birikene dek bekler (zaman aşımında `Ok(false)`); akış kapandıysa hata.
    pub fn fill(&mut self, n: usize, timeout: Duration) -> Result<bool> {
        while self.buffer.len() < n {
            match self.rx.recv_timeout(timeout) {
                Ok(Event::Data(d)) => self.buffer.extend_from_slice(&d),
                Ok(Event::Closed) | Err(RecvTimeoutError::Disconnected) => return Err(Error::new("Bağlantı kapandı")),
                Err(RecvTimeoutError::Timeout) => return Ok(false),
            }
        }
        Ok(true)
    }

    pub fn buffered(&self) -> &[u8] {
        &self.buffer
    }

    pub fn consume(&mut self, n: usize) {
        self.buffer.drain(..n);
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.writer.close();
    }
}

/// `status` hizmetinin yanıtı (sunucunun `GET /_mqtt`'iyle aynı).
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Status {
    pub enabled: bool,
    pub listening: bool,
    pub devices: Vec<String>,
    pub clients: Vec<Client>,
    pub scenes: Vec<String>,
    pub recent: Vec<Recent>,
    pub received: u64,
    pub delivered: u64,
    pub failed: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Client {
    pub id: String,
    pub address: String,
    pub user: Option<String>,
    pub tls: bool,
    pub connected_at: String,
    pub subscriptions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Recent {
    pub at: String,
    pub topic: String,
    pub bytes: u64,
    pub result: String,
}
