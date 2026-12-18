//! Bir sunucu: bağlantı durumu, MQTT cihazları (bağlı olanlar işaretli), canlı mesajlar ve komut gönderme.

use crate::session::{Link, Session, Snapshot};
use crate::store::Server;
use crate::ui::{Bar, slot};
use droidserver_remote_core::channel::Identity;
use kompoz::prelude::*;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Controls,
    Devices,
    Live,
    Send,
}

#[kompozable]
pub fn ServerScreen(server: Server, identity: Identity, on_back: Option<Rc<dyn Fn()>>, on_forget: impl Fn() + 'static) {
    let key = server.key.clone();
    let session = remember_keyed(key, {
        let (server, identity) = (server.clone(), identity.clone());
        move || Rc::new(Session::new(server.clone(), identity.clone()))
    });
    let mut snapshot = remember(|| mutable_state_of(session.snapshot()));
    let s1 = session.clone();
    // Arka plandaki oturum değiştikçe ekran yenilenir.
    LaunchedEffect(Rc::as_ptr(&session) as usize, {
        let session = s1.clone();
        loop {
            delay(300).await;
            if session.version() != snapshot.version {
                snapshot = session.snapshot();
            }
        }
    });
    let mut tab = remember(mutable_state_of(Tab::Controls));
    let mut confirm = remember(mutable_state_of(false));
    let on_forget: Rc<dyn Fn()> = Rc::new(on_forget);
    let snap = snapshot.clone();
    Column(
        modifier = Modifier.fill_max_size().ime_padding(),
        content = {
            Bar(server.name.clone(), on_back.clone(), move || {
                IconButton(
                    on_click = { confirm = true },
                    content = { VectorIcon(Icons::Filled::Delete(), Some("Sunucuyu kaldır".to_string())) },
                );
            });
            LinkLine(snap.link.clone());
            Row(
                modifier = Modifier.padding_hv(16.dp(), 4.dp()),
                horizontal_arrangement = Arrangement::spaced_by(8.dp()),
                content = {
                    for (t, label) in [
                        (Tab::Controls, "Alanım"),
                        (Tab::Devices, "Bağlantılar"),
                        (Tab::Live, "Canlı"),
                        (Tab::Send, "Gönder"),
                    ] {
                        FilterChip(selected = tab == t, on_click = { tab = t }, label = { Text(label) });
                    }
                },
            );
            match tab {
                Tab::Controls => crate::controls_view::ControlsView(snap.clone(), session.clone()),
                Tab::Devices => Devices(snap.clone()),
                Tab::Live => Live(snap.clone(), session.clone()),
                Tab::Send => SendPanel(session.clone(), snap.clone()),
            }
        },
    );
    if confirm {
        let on_forget = on_forget.clone();
        let name = server.name.clone();
        AlertDialog(
            on_dismiss_request = { confirm = false },
            title = slot(kompozable_lambda!(|| Text("Sunucu kaldırılsın mı?"))),
            text = slot(kompozable_lambda!(move || Text(format!(
                "{name} bu cihazdan kaldırılır. Telefondaki eşleştirme kalır; tamamen kesmek için telefonda bu istemciyi iptal edin."
            )))),
            confirm_button = {
                let on_forget = on_forget.clone();
                TextButton(
                    on_click = {
                        confirm = false;
                        on_forget()
                    },
                    content = { Text("Kaldır") },
                );
            },
            dismiss_button = slot(kompozable_lambda!(move || TextButton(
                on_click = { confirm.set(false) },
                content = { Text("Vazgeç") }
            ))),
        );
    }
}

#[kompozable]
fn LinkLine(link: Link) {
    let (text, error) = match link {
        Link::Connecting => ("Bağlanıyor…".to_string(), false),
        Link::Connected(address) => (format!("Bağlı · uçtan uca şifreli · {address}"), false),
        Link::Failed(e) => (format!("Bağlanamadı: {e}\n5 saniye sonra yeniden denenecek."), true),
    };
    Text(
        text,
        modifier = Modifier.padding_hv(16.dp(), 4.dp()),
        style = MaterialTheme::typography().body_small,
        color = if error { MaterialTheme::color_scheme().error } else { MaterialTheme::color_scheme().primary },
    );
}

/// MQTT cihazları: tanımlı kimlikler ve şu an bağlı istemciler.
#[kompozable]
fn Devices(snap: Snapshot) {
    let Some(status) = snap.status.clone() else {
        Text("Durum bekleniyor…", modifier = Modifier.padding(16.dp()));
        return;
    };
    LazyColumn(
        modifier = Modifier.fill_max_size(),
        content = |list: &mut LazyListScope| {
            let summary =
                format!("{} mesaj alındı · {} iletildi · {} hata", status.received, status.delivered, status.failed);
            list.item(
                content = {
                    Text(
                        summary.clone(),
                        modifier = Modifier.padding_hv(16.dp(), 8.dp()),
                        style = MaterialTheme::typography().body_small,
                    );
                },
            );
            for d in status.devices.clone() {
                let online = status.clients.iter().any(|c| c.user.as_deref() == Some(d.as_str()));
                list.item(
                    content = {
                        let d = d.clone();
                        ListItem(
                            headline_content = { Text(d.clone()) },
                            supporting_content = slot(kompozable_lambda!(move || Text(if online {
                                "bağlı"
                            } else {
                                "bağlı değil"
                            }))),
                            leading_content = slot(kompozable_lambda!(move || VectorIcon(
                                if online { Icons::Filled::CheckCircle() } else { Icons::Filled::Sensors() },
                                None
                            ))),
                        );
                    },
                );
            }
            let others: Vec<_> = status
                .clients
                .iter()
                .filter(|c| c.user.as_ref().is_none_or(|u| !status.devices.contains(u)))
                .cloned()
                .collect();
            if !others.is_empty() {
                list.item(
                    content = {
                        Text(
                            "Diğer bağlantılar",
                            style = MaterialTheme::typography().title_small,
                            modifier = Modifier.padding_hv(16.dp(), 8.dp()),
                        );
                    },
                );
            }
            for c in others {
                list.item(
                    content = {
                        let (id, detail) =
                            (c.id.clone(), format!("{} · {}", c.user.clone().unwrap_or_default(), c.address));
                        ListItem(
                            headline_content = { Text(id.clone()) },
                            supporting_content = slot(kompozable_lambda!(move || Text(detail.clone()))),
                        );
                    },
                );
            }
            if status.devices.is_empty() && status.clients.is_empty() {
                list.item(
                    content = {
                        Text(
                            "Henüz cihaz yok. Telefonda MQTT → Cihazlar'dan kimlik ekleyin; cihazlar MQTT'ye yerel ağdan bağlanır.",
                            modifier = Modifier.padding(16.dp()),
                        );
                    },
                );
            }
        },
    );
}

/// Canlı mesajlar (bütün konular), en yenisi üstte.
#[kompozable]
fn Live(snap: Snapshot, session: Rc<Session>) {
    Column(
        modifier = Modifier.fill_max_size(),
        content = {
            Row(
                modifier = Modifier.padding_hv(16.dp(), 0.dp()),
                vertical_alignment = Alignment::CenterVertically,
                content = {
                    Text(
                        format!("Son {} mesaj", snap.messages.len()),
                        modifier = Modifier.weight(1.0),
                        style = MaterialTheme::typography().body_small,
                    );
                    let session = session.clone();
                    TextButton(on_click = { session.clear() }, content = { Text("Temizle") });
                },
            );
            LazyColumn(
                modifier = Modifier.fill_max_size(),
                content = |list: &mut LazyListScope| {
                    for m in snap.messages.clone() {
                        list.item(
                            content = {
                                let topic = m.topic.clone() + if m.retain { " (tutulan)" } else { "" };
                                let payload = String::from_utf8_lossy(&m.payload).into_owned();
                                ListItem(
                                    headline_content =
                                        { Text(topic.clone(), style = MaterialTheme::typography().label_large) },
                                    supporting_content = slot(kompozable_lambda!(move || Text(
                                        payload.clone(),
                                        max_lines = 4,
                                        overflow = TextOverflow::Ellipsis,
                                        font_family = FontFamily::Monospace
                                    ))),
                                );
                            },
                        );
                    }
                },
            );
        },
    );
}

/// Cihazlara komut: konu ve içerik.
#[kompozable]
fn SendPanel(session: Rc<Session>, snap: Snapshot) {
    let mut topic = remember(mutable_state_of("ev/salon/lamba".to_string()));
    let mut payload = remember(mutable_state_of("on".to_string()));
    let mut result = remember(mutable_state_of(None::<String>));
    let connected = matches!(snap.link, Link::Connected(_));
    Column(
        modifier = Modifier.fill_max_width().padding(16.dp()),
        vertical_arrangement = Arrangement::spaced_by(12.dp()),
        content = {
            StringOutlinedTextField(
                topic,
                { topic = it },
                modifier = Modifier.fill_max_width(),
                label = slot(kompozable_lambda!(|| Text("Konu"))),
                single_line = true,
            );
            StringOutlinedTextField(
                payload,
                { payload = it },
                modifier = Modifier.fill_max_width(),
                label = slot(kompozable_lambda!(|| Text("İçerik"))),
                single_line = true,
            );
            let session = session.clone();
            Button(
                enabled = connected && !topic.trim().is_empty(),
                on_click = {
                    result = Some(match session.publish(&topic, &payload) {
                        Ok(()) => format!("Gönderildi: {}", topic.trim()),
                        Err(e) => e,
                    });
                },
                content = { Text("Gönder") },
            );
            if let Some(r) = result.clone() {
                Text(r, style = MaterialTheme::typography().body_small);
            }
        },
    );
}
