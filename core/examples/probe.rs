//! Deneme: eşleştirme metniyle eşleşir (ya da kayıtlı anahtarla bağlanır), durumu okur, MQTT'de kendine mesaj
//! gönderip geri alır. DroidServer'ın birlikte çalışma testi (RemoteInteropTest) ve cihaz denemesi bunu kullanır.
//!
//! ```text
//! cargo run -p droidserver-remote-core --example probe -- <anahtar dosyası> <eşleştirme metni> [ad]
//! ```

use droidserver_remote_core::channel::Identity;
use droidserver_remote_core::mqtt::Mqtt;
use droidserver_remote_core::pairing;
use droidserver_remote_core::remote::{Pair, Remote};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (key_file, text) = (&args[1], &args[2]);
    let name = args.get(3).cloned().unwrap_or_else(|| "probe".into());
    let identity: Identity =
        std::fs::read(key_file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| {
            let id = Identity::generate().unwrap();
            std::fs::write(key_file, serde_json::to_vec(&id).unwrap()).unwrap();
            id
        });
    let p = pairing::parse(text).expect("eşleştirme metni");
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
    let pair = p.code.clone().map(|code| Pair { code, name: name.clone() });
    let remote = match Remote::connect(&p.addresses, &identity, &p.server_key, stamp, pair.as_ref()) {
        Ok(r) => r,
        Err(e) => {
            println!("REDDEDILDI {e}");
            return;
        }
    };
    println!("BAGLANDI {} {} {}", remote.client_name, remote.server_name, remote.address);
    let status = remote.status().expect("durum");
    println!("DURUM cihazlar={:?}", status.devices);
    let mut mqtt = Mqtt::connect(&remote, "probe").expect("mqtt");
    mqtt.writer.subscribe("probe/#").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    mqtt.writer.publish("probe/echo", b"merhaba", false).unwrap();
    while let Some(m) = mqtt.poll(Duration::from_secs(5)).expect("okuma") {
        if m.topic == "probe/echo" {
            println!("MQTT {} {}", m.topic, String::from_utf8_lossy(&m.payload));
            break;
        }
    }
    remote.close();
}
