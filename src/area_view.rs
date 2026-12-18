//! "Alanım" sekmesi: DroidServer'da tanımlanan alan. Bölümler alt alta kart olarak (başlığa dokununca açılır/kapanır),
//! içlerinde cihazlar, her cihazın işlevlerinin kontrolleri kontrol şekline göre (anahtar, kaydırıcı, renk, seçenek,
//! düğme, metin, değer, durum). Bölüme eklenmemiş cihazlar sondaki kartta. Adlar ve tanımlar kullanıcınındır.

use crate::session::{Link, Session, Snapshot};
use crate::ui::slot;
use droidserver_remote_core::area::{ControlView, DeviceView, Input, Reading, SectionView, Widget, format_number, hsv_to_rgb, rgb_to_hs};
use kompoz::prelude::*;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

type Send = Rc<dyn Fn(String, Input)>;

fn type_icon(kind: &str) -> ImageVector {
    match kind {
        "light" | "led_strip" => Icons::Filled::Lightbulb(),
        "switch" => Icons::Filled::ToggleOn(),
        "outlet" => Icons::Filled::Power(),
        "sensor" | "binary_sensor" => Icons::Filled::Sensors(),
        "climate" | "water_heater" => Icons::Filled::Thermostat(),
        "cover" => Icons::Filled::Blinds(),
        "fan" => Icons::Filled::Air(),
        "lock" => Icons::Filled::Lock(),
        "valve" | "humidifier" => Icons::Filled::WaterDrop(),
        "vacuum" => Icons::Filled::CleaningServices(),
        "siren" => Icons::Filled::NotificationsActive(),
        "alarm_panel" => Icons::Filled::Shield(),
        "button" => Icons::Filled::TouchApp(),
        "camera" => Icons::Filled::Videocam(),
        "speaker" => Icons::Filled::Speaker(),
        "tv" => Icons::Filled::Tv(),
        "appliance" => Icons::Filled::Kitchen(),
        "gateway" => Icons::Filled::Router(),
        _ => Icons::Filled::Devices(),
    }
}

/// Adı verilmemiş kontrolün Türkçesi (DroidServer'ın kataloğu ad verir; bu yalnız yedek).
fn key_label(key: &str) -> String {
    match key {
        "power" => "Aç/kapa",
        "brightness" => "Parlaklık",
        "color" => "Renk",
        "color_temp" => "Renk sıcaklığı",
        "effect" => "Efekt",
        "speed" => "Hız",
        "target" => "Hedef",
        "current" => "Ölçülen",
        "mode" => "Kip",
        "position" => "Konum",
        "state" => "Durum",
        "value" => "Değer",
        "action" => "Çalışma durumu",
        "open" => "Aç",
        "close" => "Kapat",
        "stop" => "Durdur",
        "lock" => "Kilitle",
        "unlock" => "Kilidi aç",
        "press" => "Bas",
        "oscillation" => "Salınım",
        "tilt" => "Eğim",
        other => other,
    }
    .to_string()
}

fn label(c: &ControlView) -> String {
    c.label.clone().unwrap_or_else(|| key_label(&c.key))
}

/// Açık/kapalı durumun metni ve uyarı olup olmadığı; yalnız sınıfa bakılır.
fn state_text(on: Option<bool>, class: Option<&str>) -> (&'static str, bool) {
    let opening = matches!(class, Some("door" | "window" | "opening" | "garage_door" | "lock"));
    let alarm = matches!(
        class,
        Some("smoke" | "gas" | "carbon_monoxide" | "moisture" | "motion" | "safety" | "problem" | "tamper" | "heat" | "cold")
    );
    match on {
        None => ("bilinmiyor", false),
        Some(true) if opening => ("açık", true),
        Some(false) if opening => ("kapalı", false),
        Some(true) if alarm => ("algılandı!", true),
        Some(false) if alarm => ("normal", false),
        Some(true) => ("açık", false),
        Some(false) => ("kapalı", false),
    }
}

/// Seçenek ve durum metinlerinin Türkçesi (Home Assistant'ın sabit değerleri).
fn option_label(o: &str) -> String {
    match o {
        "off" => "Kapalı",
        "heat" => "Isıtma",
        "cool" => "Soğutma",
        "auto" => "Otomatik",
        "heat_cool" => "Isıt/soğut",
        "dry" => "Nem alma",
        "fan_only" => "Fan",
        "heating" => "ısıtıyor",
        "cooling" => "soğutuyor",
        "idle" => "beklemede",
        "open" | "OPEN" => "açık",
        "closed" | "CLOSED" => "kapalı",
        "opening" => "açılıyor",
        "closing" => "kapanıyor",
        "LOCKED" | "locked" => "kilitli",
        "UNLOCKED" | "unlocked" => "kilit açık",
        "disarmed" => "devre dışı",
        "armed_home" => "evde kurulu",
        "armed_away" => "dışarıda kurulu",
        "armed_night" => "gece kurulu",
        "triggered" => "alarm!",
        "cleaning" => "temizliyor",
        "docked" => "istasyonda",
        "returning" => "dönüyor",
        other => other,
    }
    .to_string()
}

fn reading_text(r: &Reading, unit: Option<&str>) -> String {
    let u = unit.map(|u| format!(" {u}")).unwrap_or_default();
    match r {
        Reading::None => "—".into(),
        Reading::Number(n) => format!("{}{u}", format_number(*n)),
        Reading::Text(t) => format!("{}{u}", option_label(t)),
        Reading::Bool(b) => if *b { "açık".into() } else { "kapalı".into() },
        Reading::Color(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
    }
}

#[kompozable]
pub fn AreaView(snap: Snapshot, session: Rc<Session>) {
    let connected = matches!(snap.link, Link::Connected(_));
    let error = remember(mutable_state_of(None::<String>));
    let closed = remember(mutable_state_of(HashSet::<String>::new()));
    let send: Send = {
        let (session, error) = (session.clone(), error.clone());
        Rc::new(move |path: String, input: Input| error.set(session.command(&path, &input).err()))
    };
    // Bağlı MQTT kimlikleri: kimliği verilmiş cihaz bağlı değilse işaretlenir.
    let online: Option<HashSet<String>> = snap.status.as_ref().map(|s| s.clients.iter().filter_map(|c| c.user.clone()).collect());
    if snap.sections.is_empty() {
        Text(
            if connected {
                "Alan tanımlı değil. Telefonda DroidServer → MQTT → Alanım'dan cihazlarınızı ekleyin, işlevlerini seçin ve bölümlere yerleştirin; burada görünür ve buradan kontrol edersiniz."
            } else {
                "Bağlanınca alanınız burada görünür."
            },
            modifier = Modifier.padding(16.dp()),
        );
        return;
    }
    LazyColumn(
        modifier = Modifier.fill_max_size(),
        content = |list: &mut LazyListScope| {
            if let Some(e) = error.get() {
                list.item(
                    content = {
                        Text(
                            e.clone(),
                            modifier = Modifier.padding_hv(16.dp(), 4.dp()),
                            color = MaterialTheme::color_scheme().error,
                        );
                    },
                );
            }
            for section in snap.sections.clone() {
                let (send, closed, online) = (send.clone(), closed.clone(), online.clone());
                list.item(content = { SectionCard(section.clone(), connected, online.clone(), closed.clone(), send.clone()) });
            }
        },
    );
}

#[kompozable]
fn SectionCard(
    section: SectionView,
    connected: bool,
    online: Option<HashSet<String>>,
    closed: MutableState<HashSet<String>>,
    send: Send,
) {
    let key = section.name.clone().unwrap_or_default();
    let open = !closed.get().contains(&key);
    let toggle = {
        let (closed, key) = (closed.clone(), key.clone());
        move || {
            let mut s = closed.get();
            if !s.remove(&key) {
                s.insert(key.clone());
            }
            closed.set(s);
        }
    };
    OutlinedCard(
        modifier = Modifier.fill_max_width().padding_hv(12.dp(), 6.dp()),
        content = {
            Column(
                modifier = Modifier.padding_hv(12.dp(), 4.dp()),
                content = {
                    let t1 = toggle.clone();
                    Row(
                        modifier = Modifier.fill_max_width().clickable(on_click = { t1() }),
                        vertical_alignment = Alignment::CenterVertically,
                        content = {
                            Column(
                                modifier = Modifier.weight(1.0),
                                content = {
                                    Text(
                                        section.name.clone().unwrap_or_else(|| "Bölüme eklenmemiş".into()),
                                        style = MaterialTheme::typography().title_medium,
                                    );
                                    Text(format!("{} cihaz", section.devices.len()), style = MaterialTheme::typography().body_small);
                                },
                            );
                            let t2 = toggle.clone();
                            IconButton(
                                on_click = { t2() },
                                content = {
                                    VectorIcon(
                                        if open { Icons::Filled::ExpandLess() } else { Icons::Filled::ExpandMore() },
                                        Some(if open { "Daralt" } else { "Genişlet" }.to_string()),
                                    );
                                },
                            );
                        },
                    );
                    if open {
                        for d in section.devices.clone() {
                            let offline = match (&d.login, &online) {
                                (Some(l), Some(users)) => !users.contains(l),
                                _ => false,
                            };
                            HorizontalDivider();
                            DeviceBlock(d.clone(), connected, offline, send.clone());
                        }
                    }
                },
            );
        },
    );
}

#[kompozable]
fn DeviceBlock(d: DeviceView, connected: bool, offline: bool, send: Send) {
    Column(
        modifier = Modifier.fill_max_width().padding_hv(0.dp(), 8.dp()),
        vertical_arrangement = Arrangement::spaced_by(4.dp()),
        content = {
            Row(
                vertical_alignment = Alignment::CenterVertically,
                content = {
                    VectorIcon(type_icon(&d.kind), None);
                    Column(
                        modifier = Modifier.padding_hv(8.dp(), 0.dp()).weight(1.0),
                        content = {
                            Text(d.name.clone(), style = MaterialTheme::typography().title_small);
                            if let Some(desc) = d.description.clone() {
                                Text(desc, style = MaterialTheme::typography().body_small);
                            }
                        },
                    );
                    if offline {
                        VectorIcon(Icons::Filled::CloudOff(), Some("Bağlı değil".to_string()), tint = MaterialTheme::color_scheme().error);
                        Text(
                            "bağlı değil",
                            style = MaterialTheme::typography().body_small,
                            color = MaterialTheme::color_scheme().error,
                            modifier = Modifier.padding_hv(4.dp(), 0.dp()),
                        );
                    }
                },
            );
            let many = d.functions.len() > 1;
            for f in d.functions.clone() {
                // Tek kontrollü adlı işlev tek satır: adı kontrolün adı olur (Nem 44 %).
                let single = f.controls.len() == 1 && f.name.is_some();
                if many && !single && let Some(n) = f.name.clone() {
                    Text(n, style = MaterialTheme::typography().label_large, modifier = Modifier.padding_hv(0.dp(), 4.dp()));
                }
                let mut f = f.clone();
                if single {
                    f.controls[0].label = f.name.clone();
                }
                // Art arda düğmeler yan yana.
                let mut buttons: Vec<ControlView> = Vec::new();
                for c in f.controls.clone() {
                    if c.widget == Widget::Button {
                        buttons.push(c);
                        continue;
                    }
                    if !buttons.is_empty() {
                        Buttons(std::mem::take(&mut buttons), connected, send.clone());
                    }
                    ControlRow(c.clone(), connected, send.clone());
                }
                if !buttons.is_empty() {
                    Buttons(buttons, connected, send.clone());
                }
            }
        },
    );
}

#[kompozable]
fn Buttons(buttons: Vec<ControlView>, connected: bool, send: Send) {
    FlowRow(
        horizontal_arrangement = Arrangement::spaced_by(8.dp()),
        content = {
            for c in buttons.clone() {
                let (path, send, name) = (c.path.clone(), send.clone(), label(&c));
                OutlinedButton(
                    enabled = connected && c.controllable,
                    on_click = { send(path.clone(), Input::Press) },
                    content = { Text(name.clone()) },
                );
            }
        },
    );
}

#[kompozable]
fn ControlRow(c: ControlView, connected: bool, send: Send) {
    let enabled = connected && c.controllable;
    let name = label(&c);
    match c.widget {
        Widget::Toggle => {
            let on = c.reading == Reading::Bool(true);
            let (path, send) = (c.path.clone(), send.clone());
            Row(
                vertical_alignment = Alignment::CenterVertically,
                content = {
                    Text(name.clone(), modifier = Modifier.weight(1.0));
                    let (path, send) = (path.clone(), send.clone());
                    Switch(
                        on,
                        Some(Rc::new(move |v: bool| send(path.clone(), Input::Bool(v))) as Rc<dyn Fn(bool)>),
                        enabled = enabled,
                    );
                },
            );
        }
        Widget::Slider => SliderRow(c.clone(), name, enabled, send),
        Widget::Color => ColorRow(c.clone(), name, enabled, send),
        Widget::Select => {
            let current = match &c.reading {
                Reading::Text(t) => Some(t.clone()),
                Reading::Number(n) => Some(format_number(*n)),
                _ => None,
            };
            Column(
                content = {
                    Text(name.clone(), style = MaterialTheme::typography().body_medium);
                    if !c.controllable || c.options.is_empty() {
                        Text(current.clone().map(|t| option_label(&t)).unwrap_or_else(|| "—".into()), style = MaterialTheme::typography().title_medium);
                    } else {
                        FlowRow(
                            horizontal_arrangement = Arrangement::spaced_by(6.dp()),
                            content = {
                                for o in c.options.clone() {
                                    let (path, send, o2) = (c.path.clone(), send.clone(), o.clone());
                                    FilterChip(
                                        selected = current.as_deref() == Some(o.as_str()),
                                        enabled = enabled,
                                        on_click = { send(path.clone(), Input::Text(o2.clone())) },
                                        label = { Text(option_label(&o)) },
                                    );
                                }
                            },
                        );
                    }
                },
            );
        }
        Widget::Button => {
            let (path, send) = (c.path.clone(), send.clone());
            OutlinedButton(enabled = enabled, on_click = { send(path.clone(), Input::Press) }, content = { Text(name.clone()) });
        }
        Widget::Text => TextRow(c.clone(), name, enabled, send),
        Widget::Value | Widget::Unknown => {
            Row(
                vertical_alignment = Alignment::CenterVertically,
                content = {
                    Text(name.clone(), modifier = Modifier.weight(1.0));
                    Text(reading_text(&c.reading, c.unit.as_deref()), style = MaterialTheme::typography().title_medium);
                },
            );
        }
        Widget::State => {
            let on = match c.reading {
                Reading::Bool(b) => Some(b),
                _ => None,
            };
            let (text, alarm) = state_text(on, c.device_class.as_deref());
            Row(
                vertical_alignment = Alignment::CenterVertically,
                content = {
                    if alarm {
                        VectorIcon(Icons::Filled::Warning(), None, tint = MaterialTheme::color_scheme().error);
                    }
                    Text(name.clone(), modifier = Modifier.weight(1.0).padding_hv(if alarm { 6.dp() } else { 0.dp() }, 0.dp()));
                    Text(
                        text,
                        style = MaterialTheme::typography().title_medium,
                        color = if alarm { MaterialTheme::color_scheme().error } else { Color::Unspecified },
                    );
                },
            );
        }
    }
}

/// Kaydırıcı: sürüklerken yerel değer gösterilir, bırakınca gönderilir; cihazdan yeni değer gelince ona döner.
#[kompozable]
fn SliderRow(c: ControlView, name: String, enabled: bool, send: Send) {
    let current = match c.reading {
        Reading::Number(n) => Some(n),
        _ => None,
    };
    let local = remember_keyed(current.map(f64::to_bits), || mutable_state_of(None::<f64>));
    let shown = local.get().or(current);
    let (min, max, step) = (c.min, c.max, c.step);
    let steps = (((max - min) / step).round() as i32 - 1).clamp(0, 1000);
    Column(
        content = {
            Row(
                vertical_alignment = Alignment::CenterVertically,
                content = {
                    Text(name.clone(), modifier = Modifier.weight(1.0));
                    Text(reading_text(&shown.map(Reading::Number).unwrap_or(Reading::None), c.unit.as_deref()), style = MaterialTheme::typography().title_medium);
                },
            );
            let (l1, l2, path, send) = (local.clone(), local.clone(), c.path.clone(), send.clone());
            Slider(
                shown.unwrap_or(min) as f32,
                move |v: f32| l1.set(Some(v as f64)),
                enabled = enabled,
                value_range = (min as f32)..=(max as f32),
                steps = if steps > 20 { 0 } else { steps },
                on_value_change_finished = Some(Rc::new(move || {
                    if let Some(v) = l2.get() {
                        send(path.clone(), Input::Number(v));
                    }
                }) as Rc<dyn Fn()>),
            );
        },
    );
}

/// Renk: örnek renk ve ton kaydırıcısı (tam doygun); hazır beyaz.
#[kompozable]
fn ColorRow(c: ControlView, name: String, enabled: bool, send: Send) {
    let current = match c.reading {
        Reading::Color(r, g, b) => Some((r, g, b)),
        _ => None,
    };
    let local = remember_keyed(current, || mutable_state_of(None::<f64>));
    let hue = local.get().or_else(|| current.map(|(r, g, b)| rgb_to_hs(r, g, b).0)).unwrap_or(0.0);
    let (r, g, b) = match (local.get(), current) {
        (Some(h), _) => hsv_to_rgb(h, 1.0, 1.0),
        (None, Some(rgb)) => rgb,
        (None, None) => (128, 128, 128),
    };
    Column(
        content = {
            Row(
                vertical_alignment = Alignment::CenterVertically,
                content = {
                    Text(name.clone(), modifier = Modifier.weight(1.0));
                    Box(
                        modifier = Modifier.size(28.dp()).background(
                            Color::from_argb(0xFF00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32),
                            Arc::new(CircleShape),
                        ),
                    );
                    let (path, send) = (c.path.clone(), send.clone());
                    TextButton(
                        enabled = enabled,
                        on_click = { send(path.clone(), Input::Color(255, 255, 255)) },
                        content = { Text("Beyaz") },
                    );
                },
            );
            let (l1, l2, path, send) = (local.clone(), local.clone(), c.path.clone(), send.clone());
            Slider(
                hue as f32,
                move |v: f32| l1.set(Some(v as f64)),
                enabled = enabled,
                value_range = 0.0..=359.0,
                on_value_change_finished = Some(Rc::new(move || {
                    if let Some(h) = l2.get() {
                        let (r, g, b) = hsv_to_rgb(h, 1.0, 1.0);
                        send(path.clone(), Input::Color(r, g, b));
                    }
                }) as Rc<dyn Fn()>),
            );
        },
    );
}

#[kompozable]
fn TextRow(c: ControlView, name: String, enabled: bool, send: Send) {
    let mut text = remember(mutable_state_of(String::new()));
    Row(
        vertical_alignment = Alignment::CenterVertically,
        content = {
            StringOutlinedTextField(
                text.clone(),
                { text = it },
                modifier = Modifier.weight(1.0),
                label = slot(kompozable_lambda!(move || Text(name.clone()))),
                placeholder = match &c.reading {
                    Reading::Text(t) => {
                        let t = t.clone();
                        slot(kompozable_lambda!(move || Text(t.clone())))
                    }
                    _ => None,
                },
                single_line = true,
            );
            let (path, send) = (c.path.clone(), send.clone());
            IconButton(
                enabled = enabled && !text.trim().is_empty(),
                on_click = {
                    send(path.clone(), Input::Text(text.trim().to_string()));
                    text = String::new();
                },
                content = { VectorIcon(Icons::AutoMirrored::Filled::Send(), Some("Gönder".to_string())) },
            );
        },
    );
}
