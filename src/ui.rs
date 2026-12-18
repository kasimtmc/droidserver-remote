//! Ekranların ortak parçaları.

use kompoz::coroutines::{Dispatchers, with_context_background};
use kompoz::prelude::*;
use std::future::Future;
use std::rc::Rc;

/// Engelleyen işi (ağ, dosya) arka plandaki iş parçacığında yapar; arayüz beklemez.
pub fn io<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> impl Future<Output = T> {
    with_context_background(Dispatchers::IO, move || async move { f() })
}

/// İsteğe bağlı yuva (`label`, `supporting_content` …).
pub fn slot(f: impl Fn() + 'static) -> Option<Rc<dyn Fn()>> {
    Some(Rc::new(f))
}

/// Ekranın üst çubuğu; [`on_back`] varsa geri düğmesiyle.
#[kompozable]
pub fn Bar(title: String, on_back: Option<Rc<dyn Fn()>>, actions: impl Fn() + 'static) {
    TopAppBar(
        title = { Text(title.clone(), max_lines = 1, overflow = TextOverflow::Ellipsis) },
        navigation_icon = {
            if let Some(back) = on_back.clone() {
                IconButton(
                    on_click = { back() },
                    content = { VectorIcon(Icons::AutoMirrored::Filled::ArrowBack(), Some("Geri".to_string())) },
                );
            }
        },
        actions = { actions() },
    );
}
