//! Alanım: bir sunucunun alanındaki bölümler ve öğeler (anahtar, lamba, sensör, alarm, termostat), MQTT mesajlarından.
//! Alanın adı sunucunun adıdır; bölümlerin adı kullanıcınındır (salon, kat, depo, sera…). Burada hiçbir ad varsayılmaz.
//!
//! İki kaynak:
//! 1. **Controls Assistant keşfi:** cihaz `homeassistant/<tür>/[<düğüm>/]<id>/config` konusuna (tutulan) bir JSON yayınlar;
//!    tür (`switch`, `light`, `sensor`, `binary_sensor`, `climate`), ad, bölüm (`device.suggested_area`), birim ve konular
//!    buradadır. ESPHome ve Tasmota'nın kısaltmalı anahtarları (`stat_t`, `cmd_t`, `~` …) da okunur.
//! 2. **Konu adından tahmin:** keşfi olmayan `<…>/<bölüm>/<öğe>` konuları; ad konudaki gibi kalır. `on`/`off` anahtar (komut `<konu>/set`'e),
//!    sayı sensör; duman, hareket, kapı gibi adlar alarm. Birim addan tahmin edilir (sıcaklık → °C, nem → %).
//!
//! Durum her konunun son içeriğinden okunur; keşif ve durum hangi sırayla gelirse gelsin aynı sonuç çıkar.

use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};

const DISCOVERY: &str = "homeassistant/";
/// Tahmin edilen anahtarlara komut bu ekle gider.
pub const SET_SUFFIX: &str = "/set";
/// Bölümü olmayan öğeler.
const UNSECTIONED: &str = "Bölümsüz";

#[derive(Debug, Clone, PartialEq)]
pub enum ItemKind {
    /// Aç/kapa. `light`: keşifte lamba (`light`) olarak tanımlı. `on`: bilinmiyorsa `None`.
    Switch { on: Option<bool>, light: bool },
    /// Değer okuyan sensör.
    Sensor { value: Option<String>, unit: Option<String>, class: Option<String> },
    /// Açık/kapalı sensör (duman, hareket, kapı). `on`: alarm durumu.
    Binary { on: Option<bool>, class: Option<String> },
    /// Termostat.
    Climate {
        current: Option<f64>,
        target: Option<f64>,
        mode: Option<String>,
        modes: Vec<String>,
        action: Option<String>,
        min: f64,
        max: f64,
        step: f64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub key: String,
    pub name: String,
    pub kind: ItemKind,
    /// Komut gönderilebilir mi.
    pub controllable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub name: String,
    pub items: Vec<Item>,
}

/// Arayüzden gelen komut.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Switch(bool),
    Target(f64),
    Mode(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Component {
    Switch,
    Light,
    Sensor,
    Binary,
    Climate,
}

/// Keşifle tanımlanmış öğe.
#[derive(Debug, Clone, PartialEq)]
struct Entity {
    component: Component,
    name: String,
    section: String,
    state_topic: Option<String>,
    value_template: Option<String>,
    command_topic: Option<String>,
    payload_on: String,
    payload_off: String,
    state_on: String,
    state_off: String,
    json_schema: bool,
    unit: Option<String>,
    class: Option<String>,
    // termostat
    current_topic: Option<String>,
    current_template: Option<String>,
    target_topic: Option<String>,
    target_template: Option<String>,
    target_command: Option<String>,
    mode_topic: Option<String>,
    mode_template: Option<String>,
    mode_command: Option<String>,
    modes: Vec<String>,
    action_topic: Option<String>,
    action_template: Option<String>,
    min: f64,
    max: f64,
    step: f64,
}

impl Entity {
    fn topics(&self) -> impl Iterator<Item = &String> {
        [
            &self.state_topic,
            &self.command_topic,
            &self.current_topic,
            &self.target_topic,
            &self.target_command,
            &self.mode_topic,
            &self.mode_command,
            &self.action_topic,
        ]
        .into_iter()
        .flatten()
    }
}

/// Bilinen MQTT konularından bölümler ve öğeler.
#[derive(Debug, Default, Clone)]
pub struct Controls {
    /// Keşif konusu → öğe.
    entities: BTreeMap<String, Entity>,
    /// Her konunun son içeriği.
    last: HashMap<String, Vec<u8>>,
}

impl Controls {
    pub fn new() -> Controls {
        Controls::default()
    }

    /// Gelen mesajı işler; görünüm değiştiyse `true`.
    pub fn ingest(&mut self, topic: &str, payload: &[u8]) -> bool {
        if topic.starts_with(DISCOVERY) && topic.ends_with("/config") {
            if payload.is_empty() {
                return self.entities.remove(topic).is_some();
            }
            let Some(e) = parse_discovery(topic, payload) else { return false };
            let changed = self.entities.get(topic) != Some(&e);
            self.entities.insert(topic.to_string(), e);
            return changed;
        }
        if topic.starts_with('$') {
            return false;
        }
        if payload.is_empty() {
            return self.last.remove(topic).is_some();
        }
        if self.last.get(topic).map(Vec::as_slice) == Some(payload) {
            return false;
        }
        self.last.insert(topic.to_string(), payload.to_vec());
        true
    }

    fn text(&self, topic: &Option<String>, template: &Option<String>) -> Option<String> {
        let raw = self.last.get(topic.as_ref()?)?;
        render(template.as_deref(), raw)
    }

    fn number(&self, topic: &Option<String>, template: &Option<String>) -> Option<f64> {
        self.text(topic, template)?.trim().parse().ok()
    }

    /// Bölümler (ada göre, "Bölümsüz" en sonda) ve içindeki öğeler (termostat, anahtarlar, sensörler, alarmlar).
    pub fn sections(&self) -> Vec<Section> {
        let mut sections: BTreeMap<String, Vec<Item>> = BTreeMap::new();
        let mut claimed: Vec<&String> = Vec::new();
        for (key, e) in &self.entities {
            claimed.extend(e.topics());
            sections.entry(e.section.clone()).or_default().push(self.resolve(key, e));
        }
        for (topic, payload) in &self.last {
            if topic.starts_with(DISCOVERY) || topic.ends_with(SET_SUFFIX) || claimed.contains(&topic) {
                continue;
            }
            if let Some((section, item)) = guess(topic, payload) {
                // "yatak_odasi" keşifteki "Yatak odası" bölümüne katılır.
                let section = sections.keys().find(|r| fold(r) == fold(&section)).cloned().unwrap_or(section);
                sections.entry(section).or_default().push(item);
            }
        }
        let mut out: Vec<Section> = sections
            .into_iter()
            .map(|(name, mut items)| {
                items.sort_by(|a, b| order(&a.kind).cmp(&order(&b.kind)).then_with(|| a.name.cmp(&b.name)));
                Section { name, items }
            })
            .collect();
        out.sort_by_key(|r| r.name == UNSECTIONED);
        out
    }

    fn resolve(&self, key: &str, e: &Entity) -> Item {
        let state = self.text(&e.state_topic, &e.value_template);
        let flag = |s: Option<String>| {
            s.and_then(|s| {
                let s = s.trim();
                if s == e.state_on {
                    Some(true)
                } else if s == e.state_off {
                    Some(false)
                } else {
                    truthy(s)
                }
            })
        };
        let kind = match e.component {
            Component::Switch | Component::Light => {
                let s = if e.json_schema {
                    self.text(&e.state_topic, &Some("{{ value_json.state }}".into()))
                } else {
                    state
                };
                ItemKind::Switch { on: flag(s), light: e.component == Component::Light }
            }
            Component::Binary => ItemKind::Binary { on: flag(state), class: e.class.clone() },
            Component::Sensor => ItemKind::Sensor { value: state, unit: e.unit.clone(), class: e.class.clone() },
            Component::Climate => ItemKind::Climate {
                current: self.number(&e.current_topic, &e.current_template),
                target: self.number(&e.target_topic, &e.target_template),
                mode: self.text(&e.mode_topic, &e.mode_template),
                modes: e.modes.clone(),
                action: self.text(&e.action_topic, &e.action_template),
                min: e.min,
                max: e.max,
                step: e.step,
            },
        };
        let controllable = match e.component {
            Component::Switch | Component::Light => e.command_topic.is_some(),
            Component::Climate => e.target_command.is_some() || e.mode_command.is_some(),
            _ => false,
        };
        Item { key: key.to_string(), name: e.name.clone(), kind, controllable }
    }

    /// Komutun yayını: (konu, içerik). Öğe yoksa ya da komut almıyorsa `None`.
    pub fn command(&self, key: &str, action: &Action) -> Option<(String, String)> {
        let Some(e) = self.entities.get(key) else {
            // Tahmin edilen öğenin anahtarı konusudur.
            return match action {
                Action::Switch(on) if self.last.contains_key(key) => {
                    Some((format!("{key}{SET_SUFFIX}"), if *on { "on" } else { "off" }.into()))
                }
                _ => None,
            };
        };
        match (action, &e.component) {
            (Action::Switch(on), Component::Switch | Component::Light) => {
                let p = if *on { &e.payload_on } else { &e.payload_off };
                let p = if e.json_schema { format!("{{\"state\":\"{p}\"}}") } else { p.clone() };
                Some((e.command_topic.clone()?, p))
            }
            (Action::Target(t), Component::Climate) => {
                let t = (t / e.step).round() * e.step;
                Some((e.target_command.clone()?, format_number(t.clamp(e.min, e.max))))
            }
            (Action::Mode(m), Component::Climate) => Some((e.mode_command.clone()?, m.clone())),
            _ => None,
        }
    }
}

fn order(k: &ItemKind) -> u8 {
    match k {
        ItemKind::Climate { .. } => 0,
        ItemKind::Switch { .. } => 1,
        ItemKind::Sensor { .. } => 2,
        ItemKind::Binary { .. } => 3,
    }
}

pub fn format_number(v: f64) -> String {
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.1}") }
}

fn truthy(s: &str) -> Option<bool> {
    match s.trim().to_lowercase().as_str() {
        "on" | "true" | "açık" | "acik" | "1" | "yes" | "detected" | "open" => Some(true),
        "off" | "false" | "kapalı" | "kapali" | "0" | "no" | "clear" | "closed" => Some(false),
        _ => None,
    }
}

/// `{{ value }}`, `{{ value_json.a.b }}`, `{{ value_json['a'] }}`; süzgeçler (`| float` …) yok sayılır. Bilinmeyen
/// şablonda içeriğin kendisi.
fn render(template: Option<&str>, raw: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(raw).into_owned();
    let Some(t) = template else { return Some(text) };
    let inner = t.trim().strip_prefix("{{").and_then(|t| t.strip_suffix("}}")).map(str::trim);
    let Some(inner) = inner else { return Some(text) };
    // `'ON' if value_json.x else 'OFF'` (DroidServer'ın evet/hayır sensörleri).
    if let Some((yes, rest)) = inner.split_once(" if ") {
        let (cond, no) = rest.split_once(" else ")?;
        let v = render(Some(&format!("{{{{ {} }}}}", cond.trim())), raw)?;
        let truth = !matches!(v.as_str(), "" | "false" | "0" | "null");
        return Some((if truth { yes } else { no }).trim().trim_matches(['\'', '"']).to_string());
    }
    let expr = inner.split('|').next().unwrap_or("").trim();
    if expr == "value" {
        return Some(text);
    }
    let Some(path) = expr.strip_prefix("value_json") else { return Some(text) };
    let mut v: Value = serde_json::from_slice(raw).ok()?;
    let mut rest = path;
    while !rest.is_empty() {
        let (key, next) = if let Some(r) = rest.strip_prefix('.') {
            let end = r.find(['.', '[']).unwrap_or(r.len());
            (&r[..end], &r[end..])
        } else if let Some(r) = rest.strip_prefix('[') {
            let end = r.find(']')?;
            (r[..end].trim_matches(['\'', '"']), &r[end + 1..])
        } else {
            return Some(text);
        };
        v = v.get(key)?.clone();
        rest = next;
    }
    Some(match v {
        Value::String(s) => s,
        other => other.to_string(),
    })
}

/// HA'nın kısaltmaları (yalnız kullandıklarımız).
fn expand(k: &str) -> &str {
    match k {
        "uniq_id" => "unique_id",
        "stat_t" => "state_topic",
        "cmd_t" => "command_topic",
        "pl_on" => "payload_on",
        "pl_off" => "payload_off",
        "stat_on" => "state_on",
        "stat_off" => "state_off",
        "unit_of_meas" => "unit_of_measurement",
        "dev_cla" => "device_class",
        "val_tpl" => "value_template",
        "dev" => "device",
        "sa" => "suggested_area",
        "curr_temp_t" => "current_temperature_topic",
        "curr_temp_tpl" => "current_temperature_template",
        "temp_cmd_t" => "temperature_command_topic",
        "temp_stat_t" => "temperature_state_topic",
        "temp_stat_tpl" => "temperature_state_template",
        "mode_cmd_t" => "mode_command_topic",
        "mode_stat_t" => "mode_state_topic",
        "mode_stat_tpl" => "mode_state_template",
        "act_t" => "action_topic",
        "act_tpl" => "action_template",
        "temp_step" => "temp_step",
        "schema" => "schema",
        other => other,
    }
}

fn parse_discovery(topic: &str, payload: &[u8]) -> Option<Entity> {
    let parts: Vec<&str> = topic.split('/').collect();
    let component = match *parts.get(1)? {
        "switch" => Component::Switch,
        "light" => Component::Light,
        "sensor" => Component::Sensor,
        "binary_sensor" => Component::Binary,
        "climate" => Component::Climate,
        _ => return None,
    };
    let Value::Object(raw) = serde_json::from_slice(payload).ok()? else { return None };
    let base = raw.get("~").and_then(Value::as_str).map(str::to_string);
    let mut c = Map::new();
    for (k, v) in raw {
        let v = match (v, &base) {
            (Value::String(s), Some(b)) if s.starts_with('~') => Value::String(format!("{b}{}", &s[1..])),
            (Value::String(s), Some(b)) if s.ends_with('~') => Value::String(format!("{}{b}", &s[..s.len() - 1])),
            (v, _) => v,
        };
        c.insert(expand(&k).to_string(), v);
    }
    let s = |k: &str| c.get(k).and_then(Value::as_str).map(str::to_string);
    let f = |k: &str, d: f64| c.get(k).and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok())).unwrap_or(d);
    let device = c.get("device").and_then(Value::as_object);
    let dev = |k: &str| {
        device
            .and_then(|d| d.get(k).or_else(|| d.get(if k == "suggested_area" { "sa" } else { k })))
            .and_then(Value::as_str)
    };
    let id = parts[parts.len() - 2].to_string();
    let name = s("name").or_else(|| dev("name").map(str::to_string)).unwrap_or_else(|| pretty(&id));
    let section = dev("suggested_area").map(str::to_string).unwrap_or_else(|| UNSECTIONED.to_string());
    let payload_on = s("payload_on").unwrap_or_else(|| "ON".into());
    let payload_off = s("payload_off").unwrap_or_else(|| "OFF".into());
    let modes = c
        .get("modes")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_else(|| vec!["off".into(), "heat".into()]);
    Some(Entity {
        state_on: s("state_on").unwrap_or_else(|| payload_on.clone()),
        state_off: s("state_off").unwrap_or_else(|| payload_off.clone()),
        payload_on,
        payload_off,
        json_schema: s("schema").as_deref() == Some("json"),
        state_topic: s("state_topic"),
        value_template: s("value_template"),
        command_topic: s("command_topic"),
        unit: s("unit_of_measurement"),
        class: s("device_class"),
        current_topic: s("current_temperature_topic"),
        current_template: s("current_temperature_template"),
        target_topic: s("temperature_state_topic"),
        target_template: s("temperature_state_template"),
        target_command: s("temperature_command_topic"),
        mode_topic: s("mode_state_topic"),
        mode_template: s("mode_state_template"),
        mode_command: s("mode_command_topic"),
        modes,
        action_topic: s("action_topic"),
        action_template: s("action_template"),
        min: f("min_temp", 7.0),
        max: f("max_temp", 35.0),
        step: f("temp_step", 0.5).max(0.1),
        component,
        name,
        section,
    })
}

/// Karşılaştırma için: küçük harf, Türkçe harfler ve `_`/`-` sadeleşir.
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'ı' => 'i',
            'ş' => 's',
            'ğ' => 'g',
            'ü' => 'u',
            'ö' => 'o',
            'ç' => 'c',
            '_' | '-' => ' ',
            c => c,
        })
        .filter(|c| *c != '\u{307}')
        .collect()
}

/// `yatak_odasi` → `Yatak odasi`: yalnız ayraçlar boşluk, ilk harf büyük; sözcüklere dokunulmaz.
fn pretty(s: &str) -> String {
    let s = s.replace(['_', '-'], " ");
    let mut c = s.chars();
    match c.next() {
        Some('i') => format!("İ{}", c.as_str()),
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

/// Açık/kapalı sensör adları ve Controls Assistant sınıfları.
const ALARMS: &[(&str, &str)] = &[
    ("duman", "smoke"),
    ("smoke", "smoke"),
    ("gaz", "gas"),
    ("gas", "gas"),
    ("hareket", "motion"),
    ("motion", "motion"),
    ("kapi", "opening"),
    ("kapı", "opening"),
    ("door", "opening"),
    ("pencere", "opening"),
    ("window", "opening"),
    ("su", "moisture"),
    ("sizinti", "moisture"),
    ("sızıntı", "moisture"),
    ("leak", "moisture"),
    ("alarm", "safety"),
];

/// Addan birim ve sınıf.
fn unit_of(name: &str) -> (Option<&'static str>, Option<&'static str>) {
    let n = name.to_lowercase();
    let has = |ws: &[&str]| ws.iter().any(|w| n.contains(w));
    if has(&["sicaklik", "sıcaklık", "temp"]) {
        (Some("°C"), Some("temperature"))
    } else if has(&["nem", "humid"]) {
        (Some("%"), Some("humidity"))
    } else if has(&["pil", "batar", "battery"]) {
        (Some("%"), Some("battery"))
    } else if has(&["isik", "ışık", "lux"]) {
        (Some("lx"), Some("illuminance"))
    } else if has(&["basinc", "basınç", "pressure"]) {
        (Some("hPa"), Some("pressure"))
    } else if has(&["co2"]) {
        (Some("ppm"), Some("carbon_dioxide"))
    } else if has(&["guc", "güç", "power", "watt"]) {
        (Some("W"), Some("power"))
    } else {
        (None, None)
    }
}

/// Keşfi olmayan konudan öğe: `<…>/<bölüm>/<öğe>`.
fn guess(topic: &str, payload: &[u8]) -> Option<(String, Item)> {
    let parts: Vec<&str> = topic.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }
    let (section, item) = (parts[parts.len() - 2], parts[parts.len() - 1]);
    let text = String::from_utf8_lossy(payload).trim().to_string();
    // "balkon_kapisi", "mutfak_duman": parçalardan biri alarm adıyla başlıyorsa (kısa adlar yalnız tam eşleşir).
    let lower = item.to_lowercase();
    let alarm = lower.split(['_', '-']).find_map(|part| {
        ALARMS
            .iter()
            .find(|(a, _)| part == *a || (a.chars().count() >= 4 && part.starts_with(a)))
            .map(|(_, class)| class.to_string())
    });
    let (unit, class) = unit_of(item);
    let number = text.parse::<f64>().ok().or_else(|| {
        // {"c":21.5} gibi tek sayılı JSON.
        let Value::Object(o) = serde_json::from_str::<Value>(&text).ok()? else { return None };
        o.values().find_map(Value::as_f64)
    });
    let (kind, controllable) = match (truthy(&text), number) {
        (Some(on), _) if alarm.is_some() => (ItemKind::Binary { on: Some(on), class: alarm }, false),
        (Some(on), None) => (ItemKind::Switch { on: Some(on), light: false }, true),
        (_, Some(v)) if alarm.is_some() => (ItemKind::Binary { on: Some(v != 0.0), class: alarm }, false),
        (_, Some(v)) => (
            ItemKind::Sensor {
                value: Some(format_number(v)),
                unit: unit.map(str::to_string),
                class: class.map(str::to_string),
            },
            false,
        ),
        _ => (ItemKind::Sensor { value: Some(text), unit: None, class: None }, false),
    };
    Some((pretty(section), Item { key: topic.to_string(), name: pretty(item), kind, controllable }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(msgs: &[(&str, &str)]) -> Controls {
        let mut h = Controls::new();
        for (t, p) in msgs {
            h.ingest(t, p.as_bytes());
        }
        h
    }

    fn item<'a>(sections: &'a [Section], section: &str, name: &str) -> &'a Item {
        let r =
            sections.iter().find(|r| r.name == section).unwrap_or_else(|| panic!("bölüm yok: {section} {sections:?}"));
        r.items.iter().find(|i| i.name == name).unwrap_or_else(|| panic!("öğe yok: {name} {r:?}"))
    }

    #[test]
    fn discovery_switch_with_abbreviations_any_order() {
        // Durum keşiften önce gelse de okunur.
        let h = home(&[
            ("esp/salon/lamba/state", "ON"),
            (
                "homeassistant/switch/salon_lamba/config",
                r#"{"~":"esp/salon/lamba","name":"Tavan lambası","stat_t":"~/state","cmd_t":"~/set","dev":{"name":"Salon ESP","sa":"Salon"}}"#,
            ),
        ]);
        let sections = h.sections();
        let i = item(&sections, "Salon", "Tavan lambası");
        assert_eq!(i.kind, ItemKind::Switch { on: Some(true), light: false });
        assert!(i.controllable);
        assert_eq!(h.command(&i.key, &Action::Switch(false)), Some(("esp/salon/lamba/set".into(), "OFF".into())));
        // Keşfin durum konusu tahmin edilen öğe olarak ikinci kez görünmez.
        assert_eq!(sections.iter().map(|r| r.items.len()).sum::<usize>(), 1);
    }

    #[test]
    fn discovery_sensor_template_and_binary() {
        let h = home(&[
            (
                "homeassistant/sensor/banyo_nem/config",
                r#"{"name":"Nem","state_topic":"ev/banyo/iklim","value_template":"{{ value_json.nem | float }}","unit_of_measurement":"%","device_class":"humidity","device":{"suggested_area":"Banyo"}}"#,
            ),
            ("ev/banyo/iklim", r#"{"nem":71.5,"sicaklik":24}"#),
            (
                "homeassistant/binary_sensor/mutfak_duman/config",
                r#"{"name":"Duman","state_topic":"ev/mutfak/duman","payload_on":"1","payload_off":"0","device_class":"smoke","device":{"suggested_area":"Mutfak"}}"#,
            ),
            ("ev/mutfak/duman", "0"),
        ]);
        let sections = h.sections();
        assert_eq!(
            item(&sections, "Banyo", "Nem").kind,
            ItemKind::Sensor { value: Some("71.5".into()), unit: Some("%".into()), class: Some("humidity".into()) }
        );
        assert_eq!(
            item(&sections, "Mutfak", "Duman").kind,
            ItemKind::Binary { on: Some(false), class: Some("smoke".into()) }
        );
        assert!(!item(&sections, "Mutfak", "Duman").controllable);
    }

    #[test]
    fn discovery_climate_commands() {
        let h = home(&[
            (
                "homeassistant/climate/kombi/config",
                r#"{"name":"Kombi","modes":["off","heat"],"mode_cmd_t":"ev/kombi/mod/set","mode_stat_t":"ev/kombi/mod","temp_cmd_t":"ev/kombi/hedef/set","temp_stat_t":"ev/kombi/hedef","curr_temp_t":"ev/kombi/oda","min_temp":10,"max_temp":30,"temp_step":0.5,"act_t":"ev/kombi/durum","dev":{"sa":"Salon"}}"#,
            ),
            ("ev/kombi/mod", "heat"),
            ("ev/kombi/hedef", "21.5"),
            ("ev/kombi/oda", "19.8"),
            ("ev/kombi/durum", "heating"),
        ]);
        let sections = h.sections();
        let k = item(&sections, "Salon", "Kombi");
        assert_eq!(
            k.kind,
            ItemKind::Climate {
                current: Some(19.8),
                target: Some(21.5),
                mode: Some("heat".into()),
                modes: vec!["off".into(), "heat".into()],
                action: Some("heating".into()),
                min: 10.0,
                max: 30.0,
                step: 0.5,
            }
        );
        assert_eq!(h.command(&k.key, &Action::Target(22.0)), Some(("ev/kombi/hedef/set".into(), "22".into())));
        // Sınırlar ve adım.
        assert_eq!(h.command(&k.key, &Action::Target(40.0)), Some(("ev/kombi/hedef/set".into(), "30".into())));
        assert_eq!(h.command(&k.key, &Action::Target(21.3)), Some(("ev/kombi/hedef/set".into(), "21.5".into())));
        assert_eq!(h.command(&k.key, &Action::Mode("off".into())), Some(("ev/kombi/mod/set".into(), "off".into())));
    }

    #[test]
    fn discovery_removed_by_empty_config_and_json_light() {
        let mut h = home(&[
            (
                "homeassistant/light/yatak/config",
                r#"{"name":"Abajur","schema":"json","stat_t":"z2m/abajur","cmd_t":"z2m/abajur/set","dev":{"sa":"Yatak odası"}}"#,
            ),
            ("z2m/abajur", r#"{"state":"OFF","brightness":120}"#),
        ]);
        let sections = h.sections();
        let i = item(&sections, "Yatak odası", "Abajur");
        assert_eq!(i.kind, ItemKind::Switch { on: Some(false), light: true });
        assert_eq!(
            h.command(&i.key, &Action::Switch(true)),
            Some(("z2m/abajur/set".into(), r#"{"state":"ON"}"#.into()))
        );
        assert!(h.ingest("homeassistant/light/yatak/config", b""));
        // Keşif gidince durum konusu tahmine düşer (JSON, sayılı alanıyla sensör).
        let sections = h.sections();
        assert!(sections.iter().all(|r| r.name != "Yatak odası"));
        assert_eq!(
            item(&sections, "Z2m", "Abajur").kind,
            ItemKind::Sensor { value: Some("120".into()), unit: None, class: None }
        );
    }

    #[test]
    fn guessed_items() {
        let h = home(&[
            ("ev/salon/lamba", "on"),
            ("ev/salon/sicaklik", "22.4"),
            ("ev/yatak_odasi/nem", r#"{"v":48}"#),
            ("ev/mutfak/duman", "false"),
            ("ev/salon/balkon_kapisi", "on"),
            ("ev/salon/lamba/set", "on"),
            ("$SYS/broker", "x"),
            ("tek", "1"),
        ]);
        let sections = h.sections();
        assert_eq!(sections.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Mutfak", "Salon", "Yatak odasi"]);
        let l = item(&sections, "Salon", "Lamba");
        assert_eq!((l.kind.clone(), l.controllable), (ItemKind::Switch { on: Some(true), light: false }, true));
        assert_eq!(h.command(&l.key, &Action::Switch(false)), Some(("ev/salon/lamba/set".into(), "off".into())));
        assert_eq!(
            item(&sections, "Salon", "Sicaklik").kind,
            ItemKind::Sensor {
                value: Some("22.4".into()), unit: Some("°C".into()), class: Some("temperature".into())
            }
        );
        assert_eq!(
            item(&sections, "Yatak odasi", "Nem").kind,
            ItemKind::Sensor { value: Some("48".into()), unit: Some("%".into()), class: Some("humidity".into()) }
        );
        assert_eq!(
            item(&sections, "Mutfak", "Duman").kind,
            ItemKind::Binary { on: Some(false), class: Some("smoke".into()) }
        );
        assert_eq!(
            item(&sections, "Salon", "Balkon kapisi").kind,
            ItemKind::Binary { on: Some(true), class: Some("opening".into()) }
        );
        // Salon: önce anahtar, sonra sensör.
        let salon = sections.iter().find(|r| r.name == "Salon").unwrap();
        assert_eq!(
            salon.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
            ["Lamba", "Sicaklik", "Balkon kapisi"]
        );
    }

    #[test]
    fn guessed_room_joins_discovered_room() {
        let h = home(&[
            ("homeassistant/sensor/y/config", r#"{"name":"Sıcaklık","stat_t":"x/y","dev":{"sa":"Yatak odası"}}"#),
            ("x/y", "20"),
            ("ev/yatak_odasi/lamba", "off"),
        ]);
        let sections = h.sections();
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].name, "Yatak odası");
        assert_eq!(sections[0].items.len(), 2);
    }

    #[test]
    fn conditional_template() {
        let t = Some("{{ 'ON' if value_json.kapi else 'OFF' }}");
        assert_eq!(render(t, br#"{"kapi":true}"#).as_deref(), Some("ON"));
        assert_eq!(render(t, br#"{"kapi":false}"#).as_deref(), Some("OFF"));
    }

    #[test]
    fn ingest_reports_changes() {
        let mut h = Controls::new();
        assert!(h.ingest("ev/salon/lamba", b"on"));
        assert!(!h.ingest("ev/salon/lamba", b"on"));
        assert!(h.ingest("ev/salon/lamba", b"off"));
        assert!(!h.ingest("$SYS/x", b"1"));
    }
}
