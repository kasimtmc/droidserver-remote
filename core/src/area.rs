//! "Alanım": DroidServer'ın yayınladığı alan bildirimi (`<önek>/area`, tutulan JSON) ve cihazların konularındaki
//! değerler. Bildirimde bölümler (sıralı) ve cihazlar vardır; her cihazın işlevleri, her işlevin kontrolleri (kontrol
//! şekli ve MQTT bağı). Remote yalnız bunu çizer: tanımları DroidServer'da kullanıcı yapar.

use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;

/// Konu başına saklanan en büyük içerik ve en çok konu sayısı.
const MAX_PAYLOAD: usize = 8 * 1024;
const MAX_TOPICS: usize = 4000;

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub v: u32,
    pub name: String,
    pub sections: Vec<String>,
    pub devices: Vec<Device>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Device {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub description: Option<String>,
    pub section: Option<String>,
    pub login: Option<String>,
    pub functions: Vec<Function>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Function {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: Option<String>,
    pub controls: Vec<Control>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Control {
    pub key: String,
    pub widget: Widget,
    pub label: Option<String>,
    pub state: Option<String>,
    pub field: Option<String>,
    pub command: Option<String>,
    pub payload: Option<String>,
    pub on: String,
    pub off: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<String>,
    pub options: Vec<String>,
    pub device_class: Option<String>,
    pub retain: bool,
}

impl Default for Control {
    fn default() -> Self {
        Control {
            key: String::new(),
            widget: Widget::Value,
            label: None,
            state: None,
            field: None,
            command: None,
            payload: None,
            on: "ON".into(),
            off: "OFF".into(),
            min: None,
            max: None,
            step: None,
            unit: None,
            options: Vec::new(),
            device_class: None,
            retain: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Widget {
    Toggle,
    Slider,
    Color,
    Select,
    Button,
    Text,
    Value,
    State,
    #[serde(other)]
    Unknown,
}

/// Kontrolün okunan değeri.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    None,
    Bool(bool),
    Number(f64),
    Color(u8, u8, u8),
    Text(String),
}

/// Kullanıcının verdiği komut.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Bool(bool),
    Number(f64),
    Text(String),
    Color(u8, u8, u8),
    Press,
}

/// Çizime hazır: bölümler sırasıyla, bölümsüz cihazlar sonda ([`SectionView::name`] `None`).
#[derive(Debug, Clone, PartialEq)]
pub struct SectionView {
    pub name: Option<String>,
    pub devices: Vec<DeviceView>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub description: Option<String>,
    pub login: Option<String>,
    pub functions: Vec<FunctionView>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FunctionView {
    pub name: Option<String>,
    pub kind: String,
    pub controls: Vec<ControlView>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ControlView {
    /// `<cihaz>/<işlev>/<kontrol>`: [`Area::command`] bununla bulur.
    pub path: String,
    pub key: String,
    pub label: Option<String>,
    pub widget: Widget,
    pub reading: Reading,
    pub controllable: bool,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub unit: Option<String>,
    pub options: Vec<String>,
    pub device_class: Option<String>,
}

#[derive(Default)]
pub struct Area {
    manifest: Option<Manifest>,
    manifest_topic: Option<String>,
    values: HashMap<String, Vec<u8>>,
}

impl Area {
    pub fn new() -> Area {
        Area::default()
    }

    /// Gelen mesaj; bildirim ya da bir konunun değeri. Görünümü değiştirebilecekse `true`.
    pub fn ingest(&mut self, topic: &str, payload: &[u8]) -> bool {
        if topic.ends_with("/area") && (self.manifest_topic.is_none() || self.manifest_topic.as_deref() == Some(topic)) {
            if payload.is_empty() {
                if self.manifest_topic.as_deref() == Some(topic) {
                    self.manifest = None;
                    return true;
                }
            } else if let Ok(m) = serde_json::from_slice::<Manifest>(payload)
                && m.v >= 1
            {
                self.manifest = Some(m);
                self.manifest_topic = Some(topic.to_string());
                return true;
            }
        }
        if payload.len() > MAX_PAYLOAD {
            return false;
        }
        if !self.values.contains_key(topic) && self.values.len() >= MAX_TOPICS {
            return false;
        }
        self.values.insert(topic.to_string(), payload.to_vec());
        self.manifest.as_ref().is_some_and(|m| uses(m, topic))
    }

    pub fn has_manifest(&self) -> bool {
        self.manifest.is_some()
    }

    pub fn sections(&self) -> Vec<SectionView> {
        let Some(m) = &self.manifest else { return Vec::new() };
        let mut out: Vec<SectionView> = m.sections.iter().map(|s| SectionView { name: Some(s.clone()), devices: Vec::new() }).collect();
        let mut free = Vec::new();
        for d in &m.devices {
            let view = self.device_view(d);
            match d.section.as_ref().and_then(|s| out.iter_mut().find(|x| x.name.as_ref() == Some(s))) {
                Some(sec) => sec.devices.push(view),
                None => free.push(view),
            }
        }
        if !free.is_empty() {
            out.push(SectionView { name: None, devices: free });
        }
        out
    }

    fn device_view(&self, d: &Device) -> DeviceView {
        DeviceView {
            id: d.id.clone(),
            name: d.name.clone(),
            kind: d.kind.clone().unwrap_or_else(|| "other".into()),
            description: d.description.clone(),
            login: d.login.clone(),
            functions: d
                .functions
                .iter()
                .map(|f| FunctionView {
                    name: f.name.clone(),
                    kind: f.kind.clone(),
                    controls: f
                        .controls
                        .iter()
                        .map(|c| ControlView {
                            path: format!("{}/{}/{}", d.id, f.id, c.key),
                            key: c.key.clone(),
                            label: c.label.clone(),
                            widget: c.widget,
                            reading: self.read(c),
                            controllable: c.command.is_some(),
                            min: c.min.unwrap_or(0.0),
                            max: c.max.unwrap_or(100.0),
                            step: c.step.filter(|s| *s > 0.0).unwrap_or(1.0),
                            unit: c.unit.clone(),
                            options: c.options.clone(),
                            device_class: c.device_class.clone(),
                        })
                        .collect(),
                })
                .collect(),
        }
    }

    fn read(&self, c: &Control) -> Reading {
        let Some(raw) = c.state.as_ref().and_then(|t| self.values.get(t)) else { return Reading::None };
        let text = String::from_utf8_lossy(raw);
        let value: Value = match &c.field {
            Some(f) => match serde_json::from_str::<Value>(&text).ok().and_then(|j| lookup(&j, f).cloned()) {
                Some(v) => v,
                None => return Reading::None,
            },
            None => serde_json::from_str::<Value>(&text)
                .ok()
                .filter(|v| v.is_object() || v.is_array())
                .unwrap_or_else(|| Value::String(text.trim().to_string())),
        };
        match c.widget {
            Widget::Toggle | Widget::State => bool_of(&value, &c.on, &c.off).map(Reading::Bool).unwrap_or(Reading::None),
            Widget::Slider => number_of(&value).map(Reading::Number).unwrap_or(Reading::None),
            Widget::Color => color_of(&value).map(|(r, g, b)| Reading::Color(r, g, b)).unwrap_or(Reading::None),
            _ => match &value {
                Value::Number(n) => n.as_f64().map(Reading::Number).unwrap_or(Reading::None),
                Value::String(s) if s.is_empty() => Reading::None,
                Value::String(s) => s.parse::<f64>().ok().filter(|_| c.widget == Widget::Value).map(Reading::Number).unwrap_or(Reading::Text(s.clone())),
                Value::Bool(b) => Reading::Bool(*b),
                Value::Null => Reading::None,
                other => Reading::Text(other.to_string()),
            },
        }
    }

    /// Komut: (konu, içerik, tutulsun mu). Kontrol komut almıyorsa ya da giriş uymuyorsa `None`.
    pub fn command(&self, path: &str, input: &Input) -> Option<(String, String, bool)> {
        let m = self.manifest.as_ref()?;
        let mut parts = path.splitn(3, '/');
        let (d, f, k) = (parts.next()?, parts.next()?, parts.next()?);
        let c = m.devices.iter().find(|x| x.id == d)?.functions.iter().find(|x| x.id == f)?.controls.iter().find(|x| x.key == k)?;
        let topic = c.command.clone()?;
        let payload = build(c, input)?;
        Some((topic, payload, c.retain))
    }
}

fn uses(m: &Manifest, topic: &str) -> bool {
    m.devices.iter().any(|d| d.functions.iter().any(|f| f.controls.iter().any(|c| c.state.as_deref() == Some(topic))))
}

fn lookup<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(v, |cur, p| match cur {
        Value::Object(o) => o.get(p),
        Value::Array(a) => p.parse::<usize>().ok().and_then(|i| a.get(i)),
        _ => None,
    })
}

fn bool_of(v: &Value, on: &str, off: &str) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_f64().map(|x| x != 0.0),
        Value::String(s) => {
            let s = s.trim();
            if s.eq_ignore_ascii_case(on) {
                Some(true)
            } else if s.eq_ignore_ascii_case(off) {
                Some(false)
            } else {
                match s.to_lowercase().as_str() {
                    "on" | "true" | "1" | "yes" | "open" | "detected" | "unlocked" => Some(true),
                    "off" | "false" | "0" | "no" | "closed" | "clear" | "locked" => Some(false),
                    _ => None,
                }
            }
        }
        _ => None,
    }
}

fn number_of(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn byte(v: Option<&Value>) -> Option<u8> {
    v.and_then(number_of).map(|x| x.clamp(0.0, 255.0).round() as u8)
}

/// `{"r":..,"g":..,"b":..}`, `[r,g,b]`, `"r,g,b"`, `"#rrggbb"`, `{"hue":..,"saturation":..}` / `{"h":..,"s":..}`.
fn color_of(v: &Value) -> Option<(u8, u8, u8)> {
    match v {
        Value::Object(o) => {
            if let (Some(r), Some(g), Some(b)) = (byte(o.get("r")), byte(o.get("g")), byte(o.get("b"))) {
                return Some((r, g, b));
            }
            let h = o.get("hue").or_else(|| o.get("h")).and_then(number_of)?;
            let s = o.get("saturation").or_else(|| o.get("s")).and_then(number_of)?;
            Some(hsv_to_rgb(h, s / 100.0, 1.0))
        }
        Value::Array(a) if a.len() >= 3 => Some((byte(a.first())?, byte(a.get(1))?, byte(a.get(2))?)),
        Value::String(s) => {
            let s = s.trim();
            if let Some(hex) = s.strip_prefix('#').filter(|h| h.len() == 6) {
                let p = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
                return Some((p(0)?, p(2)?, p(4)?));
            }
            let n: Vec<u8> = s.split(',').filter_map(|x| x.trim().parse::<f64>().ok()).map(|x| x.clamp(0.0, 255.0) as u8).collect();
            (n.len() >= 3).then(|| (n[0], n[1], n[2]))
        }
        _ => None,
    }
}

pub fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (u8, u8, u8) {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s.clamp(0.0, 1.0);
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let f = |u: f64| ((u + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (f(r), f(g), f(b))
}

/// Renk tonu (0-360) ve doygunluk (0-100).
pub fn rgb_to_hs(r: u8, g: u8, b: u8) -> (f64, f64) {
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max == 0.0 { 0.0 } else { d / max * 100.0 };
    (h, s)
}

pub fn format_number(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.0}")
    } else if (v * 10.0).fract().abs() < 1e-9 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

fn build(c: &Control, input: &Input) -> Option<String> {
    let template = c.payload.clone().unwrap_or_else(|| "{value}".into());
    let value = match (c.widget, input) {
        (Widget::Button, Input::Press) => return Some(c.payload.clone().unwrap_or_else(|| "PRESS".into())),
        (Widget::Toggle, Input::Bool(b)) => if *b { c.on.clone() } else { c.off.clone() },
        (Widget::Slider, Input::Number(n)) => {
            let (min, max) = (c.min.unwrap_or(0.0), c.max.unwrap_or(100.0));
            let step = c.step.filter(|s| *s > 0.0).unwrap_or(1.0);
            let snapped = (min + ((n - min) / step).round() * step).clamp(min, max);
            format_number(snapped)
        }
        (Widget::Select, Input::Text(t)) | (Widget::Text, Input::Text(t)) => t.clone(),
        (Widget::Color, Input::Color(r, g, b)) => {
            let (h, s) = rgb_to_hs(*r, *g, *b);
            return Some(
                template
                    .replace("{value}", &format!("{r},{g},{b}"))
                    .replace("{r}", &r.to_string())
                    .replace("{g}", &g.to_string())
                    .replace("{b}", &b.to_string())
                    .replace("{hex}", &format!("#{r:02x}{g:02x}{b:02x}"))
                    .replace("{h}", &format_number(h.round()))
                    .replace("{s}", &format_number(s.round())),
            );
        }
        _ => return None,
    };
    Some(template.replace("{value}", &value))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"{"v":1,"name":"Ev","sections":["Salon","Mutfak"],"devices":[
        {"id":"serit","name":"TV arkası","type":"led_strip","section":"Salon","login":"salon","functions":[{"id":"isik","type":"led_strip","controls":[
            {"key":"power","widget":"toggle","state":"ev/serit","field":"state","command":"ev/serit/set","payload":"{\"state\":\"{value}\"}"},
            {"key":"brightness","widget":"slider","state":"ev/serit","field":"bri","command":"ev/serit/set","payload":"{\"bri\":{value}}","min":0,"max":255},
            {"key":"color","widget":"color","state":"ev/serit","field":"col","command":"ev/serit/set","payload":"{\"col\":[{r},{g},{b}]}"},
            {"key":"effect","widget":"select","state":"ev/serit/fx","command":"ev/serit/fx/set","options":["Solid","Rainbow"]}]}]},
        {"id":"isi","name":"Isı","type":"sensor","section":"Mutfak","functions":[{"id":"value","type":"sensor","controls":[{"key":"value","widget":"value","state":"ev/mutfak/isi","unit":"°C"}]}]},
        {"id":"perde","name":"Perde","type":"cover","functions":[{"id":"cover","type":"cover","controls":[
            {"key":"open","widget":"button","command":"ev/perde/set","payload":"OPEN"},
            {"key":"position","widget":"slider","state":"ev/perde/position","command":"ev/perde/position/set","min":0,"max":100,"step":5,"retain":true},
            {"key":"x","widget":"gelecekte"}]}]}]}"#;

    fn area() -> Area {
        let mut a = Area::new();
        a.ingest("ev/serit", br#"{"state":"ON","bri":128,"col":{"r":255,"g":10,"b":0}}"#);
        assert!(a.ingest("droidserver/area", MANIFEST.as_bytes()));
        a
    }

    #[test]
    fn bildirim_bolumlere_ve_degerlere_cevrilir() {
        let mut a = area();
        a.ingest("ev/mutfak/isi", b"21.5");
        a.ingest("ev/serit/fx", b"Rainbow");
        let s = a.sections();
        assert_eq!(s.iter().map(|x| x.name.clone()).collect::<Vec<_>>(), vec![Some("Salon".into()), Some("Mutfak".into()), None]);
        let c = &s[0].devices[0].functions[0].controls;
        assert_eq!(c[0].reading, Reading::Bool(true));
        assert_eq!(c[1].reading, Reading::Number(128.0));
        assert_eq!(c[2].reading, Reading::Color(255, 10, 0));
        assert_eq!(c[3].reading, Reading::Text("Rainbow".into()));
        assert_eq!(s[1].devices[0].functions[0].controls[0].reading, Reading::Number(21.5));
        assert_eq!(s[2].devices[0].functions[0].controls[2].widget, Widget::Unknown);
        assert_eq!(s[2].devices[0].functions[0].controls[0].reading, Reading::None);
    }

    #[test]
    fn komutlar_sablonla_kurulur() {
        let a = area();
        assert_eq!(a.command("serit/isik/power", &Input::Bool(false)), Some(("ev/serit/set".into(), r#"{"state":"OFF"}"#.into(), false)));
        assert_eq!(a.command("serit/isik/brightness", &Input::Number(99.6)), Some(("ev/serit/set".into(), r#"{"bri":100}"#.into(), false)));
        assert_eq!(a.command("serit/isik/color", &Input::Color(1, 2, 3)), Some(("ev/serit/set".into(), r#"{"col":[1,2,3]}"#.into(), false)));
        assert_eq!(a.command("serit/isik/effect", &Input::Text("Solid".into())), Some(("ev/serit/fx/set".into(), "Solid".into(), false)));
        assert_eq!(a.command("perde/cover/open", &Input::Press), Some(("ev/perde/set".into(), "OPEN".into(), false)));
        assert_eq!(a.command("perde/cover/position", &Input::Number(43.0)), Some(("ev/perde/position/set".into(), "45".into(), true)));
        assert_eq!(a.command("isi/value/value", &Input::Number(1.0)), None);
        assert_eq!(a.command("serit/isik/power", &Input::Number(1.0)), None);
    }

    #[test]
    fn bos_bildirim_alani_kaldirir() {
        let mut a = area();
        assert!(a.has_manifest());
        a.ingest("baska/area", b"bozuk");
        assert!(a.has_manifest());
        assert!(a.ingest("droidserver/area", b""));
        assert!(!a.has_manifest());
        assert!(a.sections().is_empty());
    }

    #[test]
    fn renk_bicimleri() {
        assert_eq!(color_of(&Value::String("#ff8000".into())), Some((255, 128, 0)));
        assert_eq!(color_of(&Value::String("1, 2, 3".into())), Some((1, 2, 3)));
        assert_eq!(color_of(&serde_json::json!({"hue": 120, "saturation": 100})), Some((0, 255, 0)));
        let (h, s) = rgb_to_hs(0, 0, 255);
        assert_eq!((h.round(), s.round()), (240.0, 100.0));
        assert_eq!(format_number(21.25), "21.25");
        assert_eq!(format_number(21.5), "21.5");
    }
}
