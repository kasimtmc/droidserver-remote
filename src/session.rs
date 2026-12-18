//! Bir sunucuyla bağlantı: arka plandaki iş parçacığı kanalı açık tutar (düşerse yeniden bağlanır), bütün konulara
//! abone olur, gelen mesajları ve durumu biriktirir. Arayüz [`Session::snapshot`] ile okur, [`Session::publish`] ile
//! komut gönderir.

use crate::store::{self, Server};
use droidserver_remote_core::channel::Identity;
use droidserver_remote_core::area::{Area, Input, SectionView};
use droidserver_remote_core::mqtt::{Message, Mqtt, MqttWriter};
use droidserver_remote_core::remote::{Remote, Status};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const KEEP: usize = 200;
const STATUS_EVERY: Duration = Duration::from_secs(10);
const RETRY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    Connecting,
    Connected(String),
    Failed(String),
}

#[derive(Clone, PartialEq)]
pub struct Snapshot {
    pub version: u64,
    pub link: Link,
    pub status: Option<Status>,
    /// En yenisi başta.
    pub messages: Vec<Message>,
    /// Alanım: bölümler ve cihazları (bölümsüzler sonda).
    pub sections: Vec<SectionView>,
}

struct Shared {
    stop: AtomicBool,
    version: AtomicU64,
    link: Mutex<Link>,
    status: Mutex<Option<Status>>,
    messages: Mutex<VecDeque<Message>>,
    area: Mutex<Area>,
    writer: Mutex<Option<MqttWriter>>,
    remote: Mutex<Option<Remote>>,
}

impl Shared {
    fn changed(&self) {
        self.version.fetch_add(1, Ordering::SeqCst);
    }

    fn set_link(&self, l: Link) {
        *self.link.lock().unwrap() = l;
        self.changed();
    }
}

pub struct Session {
    shared: Arc<Shared>,
}

impl Session {
    pub fn new(server: Server, identity: Identity) -> Session {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            version: AtomicU64::new(1),
            link: Mutex::new(Link::Connecting),
            status: Mutex::new(None),
            messages: Mutex::new(VecDeque::new()),
            area: Mutex::new(Area::new()),
            writer: Mutex::new(None),
            remote: Mutex::new(None),
        });
        let s = shared.clone();
        std::thread::Builder::new()
            .name("session".into())
            .spawn(move || run(s, server, identity))
            .expect("iş parçacığı");
        Session { shared }
    }

    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::SeqCst)
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            version: self.version(),
            link: self.shared.link.lock().unwrap().clone(),
            status: self.shared.status.lock().unwrap().clone(),
            messages: self.shared.messages.lock().unwrap().iter().cloned().collect(),
            sections: self.shared.area.lock().unwrap().sections(),
        }
    }

    pub fn publish(&self, topic: &str, payload: &str) -> Result<(), String> {
        self.send(topic, payload, false)
    }

    fn send(&self, topic: &str, payload: &str, retain: bool) -> Result<(), String> {
        let w = self.shared.writer.lock().unwrap().clone().ok_or("Bağlı değil")?;
        w.publish(topic.trim(), payload.as_bytes(), retain).map_err(|e| e.to_string())
    }

    /// Alandaki bir kontrole komut (`<cihaz>/<işlev>/<kontrol>`).
    pub fn command(&self, path: &str, input: &Input) -> Result<(), String> {
        let (topic, payload, retain) =
            self.shared.area.lock().unwrap().command(path, input).ok_or("Bu kontrol komut almıyor")?;
        self.send(&topic, &payload, retain)
    }

    pub fn clear(&self) {
        self.shared.messages.lock().unwrap().clear();
        self.shared.changed();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(r) = self.shared.remote.lock().unwrap().take() {
            r.close();
        }
    }
}

fn run(shared: Arc<Shared>, server: Server, identity: Identity) {
    let Some(key) = server.key_bytes() else {
        shared.set_link(Link::Failed("Sunucunun anahtarı bozuk; yeniden eşleştirin".into()));
        return;
    };
    while !shared.stop.load(Ordering::SeqCst) {
        shared.set_link(Link::Connecting);
        let stamp = store::take_stamps(Remote::stamps_used(&server.addresses));
        match Remote::connect(&server.addresses, &identity, &key, stamp, None) {
            Ok(remote) => {
                *shared.remote.lock().unwrap() = Some(remote.clone());
                let reason = serve(&shared, &remote);
                remote.close();
                shared.remote.lock().unwrap().take();
                shared.writer.lock().unwrap().take();
                if shared.stop.load(Ordering::SeqCst) {
                    return;
                }
                shared.set_link(Link::Failed(reason));
            }
            Err(e) => shared.set_link(Link::Failed(e.to_string())),
        }
        let until = Instant::now() + RETRY;
        while Instant::now() < until && !shared.stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// Bağlıyken: durum ve canlı mesajlar; kopunca nedeni.
fn serve(shared: &Shared, remote: &Remote) -> String {
    match remote.status() {
        Ok(s) => *shared.status.lock().unwrap() = Some(s),
        Err(e) => return e.to_string(),
    }
    let id = format!("remote-{}", remote.client_name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>());
    let mut mqtt = match Mqtt::connect(remote, &id) {
        Ok(m) => m,
        Err(e) => return e.to_string(),
    };
    if let Err(e) = mqtt.writer.subscribe("#") {
        return e.to_string();
    }
    *shared.writer.lock().unwrap() = Some(mqtt.writer.clone());
    shared.set_link(Link::Connected(remote.address.clone()));
    let mut last_status = Instant::now();
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            return String::new();
        }
        match mqtt.poll(Duration::from_millis(500)) {
            Ok(Some(m)) => {
                shared.area.lock().unwrap().ingest(&m.topic, &m.payload);
                let mut q = shared.messages.lock().unwrap();
                q.push_front(m);
                q.truncate(KEEP);
                drop(q);
                shared.changed();
            }
            Ok(None) => {}
            Err(e) => return e.to_string(),
        }
        if last_status.elapsed() >= STATUS_EVERY {
            last_status = Instant::now();
            match remote.status() {
                Ok(s) => {
                    *shared.status.lock().unwrap() = Some(s);
                    shared.changed();
                }
                Err(e) => return e.to_string(),
            }
        }
    }
}
