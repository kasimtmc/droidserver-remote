//! "Alanım" sekmesi: sunucunun alanındaki bölümler ve öğeleri (termostat kartı, anahtarlar, sensör değerleri, alarmlar).
//! Öğeler Home Assistant keşfinden, DroidServer'da tanımlananlardan (onlar da keşif olarak yayınlanır) ya da konu adından
//! gelir. Adlar kullanıcınındır; simge ve metin yalnız öğenin türünden ve sınıfından seçilir.

use crate::session::{Link, Session, Snapshot};
use crate::ui::slot;
use droidserver_remote_core::controls::{Action, Item, ItemKind, format_number};
use kompoz::prelude::*;
use std::rc::Rc;

/// Termostat kiplerinin Türkçesi.
fn mode_label(m: &str) -> String {
    match m {
        "off" => "Kapalı",
        "heat" => "Isıtma",
        "cool" => "Soğutma",
        "auto" => "Otomatik",
        "heat_cool" => "Isıt/soğut",
        "dry" => "Nem alma",
        "fan_only" => "Fan",
        other => other,
    }
    .to_string()
}

fn action_label(a: &str) -> String {
    match a {
        "heating" => "ısıtıyor",
        "cooling" => "soğutuyor",
        "idle" => "beklemede",
        "off" => "kapalı",
        other => other,
    }
    .to_string()
}

fn sensor_icon(class: Option<&str>) -> ImageVector {
    match class {
        Some("temperature") => Icons::Filled::DeviceThermostat(),
        Some("humidity" | "moisture") => Icons::Filled::WaterDrop(),
        _ => Icons::Filled::Sensors(),
    }
}

/// Açık/kapalı sensörün metni ve alarm olup olmadığı; yalnız sınıfa bakılır.
fn binary_text(on: Option<bool>, class: Option<&str>) -> (&'static str, bool) {
    let opening = matches!(class, Some("door" | "window" | "opening" | "garage_door" | "lock"));
    let alarm = matches!(
        class,
        Some("smoke" | "gas" | "carbon_monoxide" | "moisture" | "motion" | "safety" | "problem" | "tamper")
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

#[kompozable]
pub fn ControlsView(snap: Snapshot, session: Rc<Session>) {
    let connected = matches!(snap.link, Link::Connected(_));
    let error = remember(mutable_state_of(None::<String>));
    let send: Rc<dyn Fn(String, Action)> = {
        let (session, error) = (session.clone(), error.clone());
        Rc::new(move |key: String, action: Action| error.set(session.command(&key, &action).err()))
    };
    if snap.sections.is_empty() {
        Text(
            if connected {
                "Henüz öğe yok. Telefonda DroidServer → MQTT → Alanım'dan bölümler ve öğeler tanımlayın; Home Assistant keşfi yayınlayan cihazlar (ESPHome, Tasmota, Zigbee2MQTT) ve <bölüm>/<öğe> biçimindeki konular kendiliğinden görünür."
            } else {
                "Bağlanınca alanınızdaki öğeler burada görünür."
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
                let name = section.name.clone();
                list.item(
                    content = {
                        Text(
                            name.clone(),
                            style = MaterialTheme::typography().title_medium,
                            modifier = Modifier.padding_hv(16.dp(), 12.dp()),
                        );
                    },
                );
                for item in section.items {
                    let send = send.clone();
                    list.item(content = { ControlItem(item.clone(), connected, send.clone()) });
                }
            }
        },
    );
}

#[kompozable]
fn ControlItem(item: Item, connected: bool, send: Rc<dyn Fn(String, Action)>) {
    let name = item.name.clone();
    match item.kind.clone() {
        ItemKind::Switch { on, light } => {
            let (key, enabled) = (item.key.clone(), connected && item.controllable);
            let icon = if light { Icons::Filled::Lightbulb() } else { Icons::Filled::PowerSettingsNew() };
            ListItem(
                headline_content = { Text(name.clone()) },
                supporting_content = slot(kompozable_lambda!(move || Text(match on {
                    Some(true) => "açık",
                    Some(false) => "kapalı",
                    None => "bilinmiyor",
                }))),
                leading_content = slot(kompozable_lambda!(move || VectorIcon(icon.clone(), None))),
                trailing_content = slot(kompozable_lambda!(move || {
                    let (key, send) = (key.clone(), send.clone());
                    Switch(
                        on == Some(true),
                        Some(Rc::new(move |v: bool| send(key.clone(), Action::Switch(v))) as Rc<dyn Fn(bool)>),
                        enabled = enabled,
                    );
                })),
            );
        }
        ItemKind::Sensor { value, unit, class } => {
            let icon = sensor_icon(class.as_deref());
            let text = match (value, unit) {
                (Some(v), Some(u)) => format!("{v} {u}"),
                (Some(v), None) => v,
                (None, _) => "—".to_string(),
            };
            ListItem(
                headline_content = { Text(name.clone()) },
                leading_content = slot(kompozable_lambda!(move || VectorIcon(icon.clone(), None))),
                trailing_content = slot(kompozable_lambda!(move || Text(
                    text.clone(),
                    style = MaterialTheme::typography().title_medium
                ))),
            );
        }
        ItemKind::Binary { on, class } => {
            let (text, alarm) = binary_text(on, class.as_deref());
            let smoke = matches!(class.as_deref(), Some("smoke" | "gas"));
            ListItem(
                headline_content = { Text(name.clone()) },
                supporting_content = slot(kompozable_lambda!(move || Text(
                    text,
                    color = if alarm { MaterialTheme::color_scheme().error } else { Color::Unspecified }
                ))),
                leading_content = slot(kompozable_lambda!(move || VectorIcon(
                    if alarm {
                        Icons::Filled::Warning()
                    } else if smoke {
                        Icons::Filled::LocalFireDepartment()
                    } else {
                        Icons::Filled::Sensors()
                    },
                    None,
                    tint = if alarm { MaterialTheme::color_scheme().error } else { Color::Unspecified }
                ))),
            );
        }
        ItemKind::Climate { current, target, mode, modes, action, min, max, step } => {
            Climate(
                item.key.clone(),
                name,
                connected && item.controllable,
                current,
                target,
                mode,
                modes,
                action,
                min,
                max,
                step,
                send,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[kompozable]
fn Climate(
    key: String,
    name: String,
    enabled: bool,
    current: Option<f64>,
    target: Option<f64>,
    mode: Option<String>,
    modes: Vec<String>,
    action: Option<String>,
    min: f64,
    max: f64,
    step: f64,
    send: Rc<dyn Fn(String, Action)>,
) {
    ElevatedCard(
        modifier = Modifier.fill_max_width().padding_hv(16.dp(), 4.dp()),
        content = {
            Column(
                modifier = Modifier.padding(16.dp()),
                vertical_arrangement = Arrangement::spaced_by(8.dp()),
                content = {
                    Row(
                        vertical_alignment = Alignment::CenterVertically,
                        content = {
                            VectorIcon(Icons::Filled::Whatshot(), None);
                            Text(
                                name.clone(),
                                modifier = Modifier.padding_hv(8.dp(), 0.dp()).weight(1.0),
                                style = MaterialTheme::typography().title_medium,
                            );
                            if let Some(a) = action.clone() {
                                Text(action_label(&a), style = MaterialTheme::typography().body_small);
                            }
                        },
                    );
                    Text(
                        format!(
                            "Ölçülen: {}",
                            current.map(|c| format!("{} °C", format_number(c))).unwrap_or_else(|| "—".into())
                        ),
                        style = MaterialTheme::typography().body_medium,
                    );
                    Row(
                        vertical_alignment = Alignment::CenterVertically,
                        content = {
                            let (k1, s1) = (key.clone(), send.clone());
                            IconButton(
                                enabled = enabled && target.is_some_and(|t| t > min),
                                on_click = { s1(k1.clone(), Action::Target(target.unwrap_or(min) - step)) },
                                content = { VectorIcon(Icons::Filled::Remove(), Some("Hedefi düşür".to_string())) },
                            );
                            Text(
                                target.map(|t| format!("{} °C", format_number(t))).unwrap_or_else(|| "—".into()),
                                style = MaterialTheme::typography().headline_medium,
                                modifier = Modifier.padding_hv(12.dp(), 0.dp()),
                            );
                            let (k2, s2) = (key.clone(), send.clone());
                            IconButton(
                                enabled = enabled && target.is_some_and(|t| t < max),
                                on_click = { s2(k2.clone(), Action::Target(target.unwrap_or(min) + step)) },
                                content = { VectorIcon(Icons::Filled::Add(), Some("Hedefi yükselt".to_string())) },
                            );
                            Text("hedef", style = MaterialTheme::typography().body_small);
                        },
                    );
                    Row(
                        horizontal_arrangement = Arrangement::spaced_by(8.dp()),
                        content = {
                            for m in modes.clone() {
                                let (k, s, m2) = (key.clone(), send.clone(), m.clone());
                                FilterChip(
                                    selected = mode.as_deref() == Some(m.as_str()),
                                    enabled = enabled,
                                    on_click = { s(k.clone(), Action::Mode(m2.clone())) },
                                    label = { Text(mode_label(&m)) },
                                );
                            }
                        },
                    );
                },
            );
        },
    );
}
