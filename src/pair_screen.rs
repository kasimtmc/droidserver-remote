//! Sunucu ekleme: telefondaki DroidServer → Sunucu → DroidServer Remote → "Eşleştirme kodu oluştur"un metni
//! yapıştırılır. Bu cihazın anahtarı tek kullanımlık kodla sunucuya tanıtılır.

use crate::store::{self, Server, Settings};
use crate::ui::{Bar, io, slot};
use droidserver_remote_core::pairing;
use droidserver_remote_core::remote::{Pair, Remote};
use kompoz::prelude::*;
use std::rc::Rc;

/// Eşleştirir; başarılıysa yeni ayar ve sunucunun sırası.
fn pair(settings: &Settings, text: &str, device: &str) -> Result<(Settings, usize), String> {
    let p = pairing::parse(text).map_err(|e| e.to_string())?;
    let code = p.code.clone().ok_or("Eşleştirme metninde kod yok: telefonda yeni bir kod oluşturun")?;
    let device = device.trim();
    if device.is_empty() {
        return Err("Bu cihaza bir ad verin".into());
    }
    let stamp = store::take_stamps(Remote::stamps_used(&p.addresses));
    let remote = Remote::connect(
        &p.addresses,
        &settings.identity,
        &p.server_key,
        stamp,
        Some(&Pair { code, name: device.to_string() }),
    )
    .map_err(|e| e.to_string())?;
    let server = Server {
        name: remote.server_name.clone(),
        key: pairing::encode_key(&p.server_key),
        addresses: p.addresses.clone(),
        client_name: remote.client_name.clone(),
    };
    remote.close();
    let mut s = settings.clone();
    s.device_name = device.to_string();
    // Aynı sunucu yeniden eşleştirildiyse adresleri güncellenir.
    let index = match s.servers.iter().position(|x| x.key == server.key) {
        Some(i) => {
            s.servers[i] = server;
            i
        }
        None => {
            s.servers.push(server);
            s.servers.len() - 1
        }
    };
    s.save();
    Ok((s, index))
}

#[kompozable]
pub fn PairScreen(settings: Settings, on_back: Option<Rc<dyn Fn()>>, on_paired: impl Fn(Settings, usize) + 'static) {
    let mut text = remember(mutable_state_of(String::new()));
    let mut device = remember(mutable_state_of(settings.device_name.clone()));
    let mut message = remember(mutable_state_of(None::<String>));
    let mut busy = remember(mutable_state_of(false));
    let scope = remember_coroutine_scope();
    let scroll = remember_scroll_state();
    let on_paired: Rc<dyn Fn(Settings, usize)> = Rc::new(on_paired);
    Column(
        modifier = Modifier.fill_max_size().ime_padding(),
        content = {
            Bar("Sunucu ekle".to_string(), on_back.clone(), || {});
            Column(
                modifier = Modifier.fill_max_size().vertical_scroll(&scroll).padding(16.dp()),
                vertical_arrangement = Arrangement::spaced_by(12.dp()),
                content = {
                    Text(
                        "Telefonda DroidServer → Sunucu → DroidServer Remote'u açın, \"Eşleştirme kodu oluştur\"a dokunun ve \"Metni kopyala\" ile aldığınız metni buraya yapıştırın. Kod 10 dakika geçerlidir.",
                        style = MaterialTheme::typography().body_medium,
                    );
                    Text(
                        "Bağlantı uçtan uca şifrelidir: aradaki Cloudflare ya da playit içeriği göremez. Bu cihazın anahtarı yalnız bu cihazda kalır; telefondan istediğiniz an iptal edebilirsiniz.",
                        style = MaterialTheme::typography().body_small,
                    );
                    // Önce ad, sonra metin: yapıştırınca klavye açıkken "Eşleştir" metnin hemen altında görünür.
                    StringOutlinedTextField(
                        device,
                        { device = it },
                        modifier = Modifier.fill_max_width(),
                        label = slot(kompozable_lambda!(|| Text("Bu cihazın adı"))),
                        single_line = true,
                    );
                    StringOutlinedTextField(
                        text,
                        { text = it },
                        modifier = Modifier.fill_max_width(),
                        label = slot(kompozable_lambda!(|| Text("Eşleştirme metni"))),
                        placeholder = slot(kompozable_lambda!(|| Text("dsremote://pair?…"))),
                        min_lines = 3,
                        max_lines = 3,
                    );
                    if let Some(m) = message.clone() {
                        Text(m, color = MaterialTheme::color_scheme().error);
                    }
                    Button(
                        enabled = !busy && !text.trim().is_empty(),
                        on_click = {
                            busy = true;
                            message = None;
                            let (s, t, d, on_paired) =
                                (settings.clone(), text.clone(), device.clone(), on_paired.clone());
                            scope.launch({
                                let r = io(move || pair(&s, &t, &d)).await;
                                busy = false;
                                match r {
                                    Ok((s, i)) => on_paired(s, i),
                                    Err(e) => message = Some(e),
                                }
                            });
                        },
                        content = { Text(if busy { "Eşleştiriliyor…" } else { "Eşleştir" }) },
                    );
                },
            );
        },
    );
}
