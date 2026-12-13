//! Browser entry point: hydrates the server-rendered page.
//!
//! The crate is empty on native targets, see `Cargo.toml`.

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn hydrate() {
    console_error_panic_hook::set_once();
    leptos::mount::hydrate_body(scopeboard_app::App);
}
