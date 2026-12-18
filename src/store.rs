//! Uygulamanın kalıcı verisi (`settings.json`): bu cihazın anahtar çifti, adı ve eşleştirilmiş sunucular; ayrıca
//! el sıkışma damgası (`stamp.json`). Android'de uygulamanın kendi klasörü, masaüstünde XDG veri klasörü. Özel anahtar
//! içerdiği için dosyalar masaüstünde yalnızca kullanıcıya açıktır.

use droidserver_remote_core::channel::Identity;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn data_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = if cfg!(target_os = "android") {
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
        } else {
            let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
            let base = if cfg!(windows) {
                var("APPDATA")
            } else if cfg!(target_os = "macos") {
                var("HOME").map(|h| h.join("Library/Application Support"))
            } else {
                var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share")))
            };
            base.unwrap_or_else(|| PathBuf::from(".")).join("droidserver-remote")
        };
        let _ = std::fs::create_dir_all(&dir);
        dir
    })
    .clone()
}

fn read<T: for<'de> Deserialize<'de>>(name: &str) -> Option<T> {
    std::fs::read(data_dir().join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

/// Atomik yazar; masaüstünde yalnızca kullanıcıya açık.
fn write<T: Serialize>(name: &str, value: &T) {
    let dir = data_dir();
    let tmp = dir.join(format!("{name}.tmp"));
    let Ok(bytes) = serde_json::to_vec_pretty(value) else { return };
    if std::fs::write(&tmp, bytes).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        let _ = std::fs::rename(tmp, dir.join(name));
    }
}

/// Eşleştirilmiş sunucu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    pub name: String,
    /// Sunucunun açık anahtarı (base64url).
    pub key: String,
    pub addresses: Vec<String>,
    /// Bu cihazın sunucudaki adı.
    pub client_name: String,
}

impl Server {
    pub fn key_bytes(&self) -> Option<[u8; 32]> {
        droidserver_remote_core::pairing::decode_key(&self.key)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub identity: Identity,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub servers: Vec<Server>,
}

impl Settings {
    /// Kayıtlı ayarlar; ilk açılışta anahtar çifti üretilir ve kaydedilir.
    pub fn load() -> Self {
        if let Some(s) = read::<Settings>("settings.json") {
            return s;
        }
        let s = Settings {
            identity: Identity::generate().expect("anahtar çifti"),
            device_name: default_device_name(),
            servers: Vec::new(),
        };
        s.save();
        s
    }

    pub fn save(&self) {
        write("settings.json", self)
    }
}

fn default_device_name() -> String {
    if cfg!(target_os = "android") {
        return "Android".into();
    }
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "Bilgisayar".into())
}

#[derive(Default, Serialize, Deserialize)]
struct Stamp {
    last: u64,
}

/// El sıkışma için [`n`] artan damga ayırır (ilkini döner). Sunucu her anahtar için önceki damgadan büyüğünü ister:
/// saat geri gitse de damga geri gitmez.
pub fn take_stamps(n: u64) -> u64 {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap();
    let mut s: Stamp = read("stamp.json").unwrap_or_default();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let first = now.max(s.last + 1);
    s.last = first + n.max(1) - 1;
    write("stamp.json", &s);
    first
}
