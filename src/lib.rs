//! DroidServer Remote: telefondaki DroidServer'a evin dışından uçtan uca şifreli kanalla bağlanan istemci. Önce
//! MQTT: cihazları görür, canlı mesajları izler, komut gönderir. Masaüstünün programı (main.rs) ve Android'in etkinliği
//! (`android_app!`) aynı arayüzü gösterir.

#![allow(non_snake_case)]

mod controls_view;
mod pair_screen;
mod server_screen;
mod session;
mod store;
mod ui;

use kompoz::prelude::*;
use std::rc::Rc;
use store::Settings;

/// Uygulamanın adı: penceresinin başlığı.
pub const TITLE: &str = "DroidServer Remote";

#[derive(Clone, PartialEq, Debug)]
pub enum Screen {
    Servers,
    Pair,
    Server(usize),
}

/// Sistemin renkleri (Android 12+ duvar kâğıdı), yoksa DroidServer'ın yeşilinden Material You paleti.
fn color_scheme(dark: bool) -> ColorScheme {
    let palette = LocalDynamicTonalPalette.current().unwrap_or_else(|| {
        kompoz::graphics::material_color::palettes::DynamicTonalPalette::from_seed(Color(0xFF2E7D32_i64))
    });
    if dark { dynamic_dark_color_scheme_of(&palette) } else { dynamic_light_color_scheme_of(&palette) }
}

#[kompozable]
pub fn App() {
    let settings = remember(|| mutable_state_of(Settings::load()));
    let first = if settings.get().servers.is_empty() { Screen::Pair } else { Screen::Servers };
    let stack = remember(|| mutable_state_of(vec![first]));
    MaterialTheme(
        color_scheme = color_scheme(is_system_in_dark_theme()),
        content = {
            Surface(
                modifier = Modifier.fill_max_size(),
                content = {
                    let screens = stack.get();
                    let top = screens.last().cloned().unwrap_or(Screen::Servers);
                    let pop: Rc<dyn Fn()> = {
                        let stack = stack.clone();
                        Rc::new(move || {
                            let mut v = stack.get();
                            if v.len() > 1 {
                                v.pop();
                                stack.set(v);
                            }
                        })
                    };
                    let push: Rc<dyn Fn(Screen)> = {
                        let stack = stack.clone();
                        Rc::new(move |s: Screen| {
                            let mut v = stack.get();
                            v.push(s);
                            stack.set(v);
                        })
                    };
                    let back = if screens.len() > 1 { Some(pop.clone()) } else { None };
                    BackHandler(enabled = screens.len() > 1, on_back = { pop() });
                    match top {
                        Screen::Servers => ServersScreen(settings.get(), push.clone()),
                        Screen::Pair => {
                            let (settings, stack) = (settings.clone(), stack.clone());
                            pair_screen::PairScreen(settings.get(), back.clone(), move |s: Settings, index: usize| {
                                settings.set(s);
                                stack.set(vec![Screen::Servers, Screen::Server(index)]);
                            });
                        }
                        Screen::Server(i) => {
                            let current = settings.get();
                            if let Some(server) = current.servers.get(i).cloned() {
                                let (settings, stack) = (settings.clone(), stack.clone());
                                server_screen::ServerScreen(
                                    server,
                                    current.identity.clone(),
                                    back.clone(),
                                    move || {
                                        let mut s = settings.get();
                                        if i < s.servers.len() {
                                            s.servers.remove(i);
                                        }
                                        s.save();
                                        let empty = s.servers.is_empty();
                                        settings.set(s);
                                        stack.set(vec![if empty { Screen::Pair } else { Screen::Servers }]);
                                    },
                                );
                            }
                        }
                    }
                },
            );
        },
    );
}

/// Eşleştirilmiş sunucular.
#[kompozable]
fn ServersScreen(settings: Settings, push: Rc<dyn Fn(Screen)>) {
    Column(
        modifier = Modifier.fill_max_size(),
        content = {
            ui::Bar(TITLE.to_string(), None, {
                let push = push.clone();
                move || {
                    let push = push.clone();
                    IconButton(
                        on_click = { push(Screen::Pair) },
                        content = { VectorIcon(Icons::Filled::Add(), Some("Sunucu ekle".to_string())) },
                    );
                }
            });
            LazyColumn(
                modifier = Modifier.fill_max_size(),
                content = |list: &mut LazyListScope| {
                    for (i, s) in settings.servers.iter().enumerate() {
                        let (push, name, address) = (push.clone(), s.name.clone(), s.addresses.join(" · "));
                        list.item(
                            content = {
                                let (push, name, address) = (push.clone(), name.clone(), address.clone());
                                ListItem(
                                    headline_content = { Text(name.clone()) },
                                    supporting_content = ui::slot(kompozable_lambda!(move || Text(
                                        address.clone(),
                                        max_lines = 2,
                                        overflow = TextOverflow::Ellipsis
                                    ))),
                                    leading_content =
                                        ui::slot(kompozable_lambda!(|| VectorIcon(Icons::Filled::Dns(), None))),
                                    modifier = Modifier.clickable(on_click = { push(Screen::Server(i)) }),
                                );
                            },
                        );
                    }
                },
            );
        },
    );
}

kompoz::android_app!(kompoz::platform::App::new(TITLE), App);
