//! NovaBar plugin SDK.
//!
//! Implement [`Plugin`] for a type and call [`export_plugin!`]; build with
//! `cargo build --release --target wasm32-unknown-unknown` (or
//! `cargo xtask plugin <dir>`, which also packages `plugin.json`).
//!
//! The plugin runs in a sandbox with **no host functions**: no files, network,
//! clock or randomness. Time and (with the `system` permission) metrics arrive
//! in [`Update`]; HTTPS data arrives in [`Plugin::data`] after the plugin asks
//! for it with [`Plugin::fetch`] (hosts must be listed in `plugin.json`).

pub use serde_json::{json, Value};
use serde::Serialize;

/// Context for [`Plugin::update`].
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    /// Unix time in milliseconds.
    pub now_ms: i64,
    /// Local time zone offset from UTC, in minutes.
    pub utc_offset_min: i32,
    /// Current system readings if the plugin has the `system` permission
    /// (`cpu_percent`, `memory`, `network`, `battery`, `gpu_percent`, ...;
    /// a reading the machine does not expose is `null`).
    pub system: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Health {
    #[default]
    Normal,
    Warning,
    Critical,
    Pending,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Item {
    pub text: String,
    pub secondary: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Button {
    pub id: String,
    /// SVG path data, 24x24 viewbox.
    pub icon: String,
    pub label: String,
    pub primary: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Body {
    #[default]
    Metric,
    List { items: Vec<Item>, placeholder: String },
    Controls { headline: String, subline: String, caption: String, buttons: Vec<Button>, level: Option<f32> },
}

/// What the card shows. Strings are trimmed to sensible lengths by the host.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct View {
    /// Text in the collapsed dock.
    pub compact: String,
    pub title: String,
    pub value: String,
    pub detail: String,
    /// 0..=1 progress bar.
    pub progress: Option<f32>,
    pub health: Health,
    pub body: Body,
}

/// Ask the host to GET JSON over HTTPS (host must be in `permissions.http`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fetch {
    pub url: String,
    pub interval_secs: u64,
}

pub trait Plugin: Sized {
    /// Create the instance from its validated settings and saved user data.
    fn init(config: &Value, state: Option<&Value>) -> Self;
    /// Settings changed (already validated against `plugin.json`).
    fn configure(&mut self, _config: &Value) -> Result<(), String> {
        Ok(())
    }
    fn update(&mut self, _ctx: &Update) {}
    /// A button in a `Controls` body was clicked.
    fn action(&mut self, _id: &str) {}
    /// Reply to [`Plugin::fetch`]: the JSON document or an error message.
    fn data(&mut self, _result: Result<&Value, &str>) {}
    fn view(&self) -> View;
    /// User data to persist (returned after every event; `None` = stateless).
    fn state(&self) -> Option<Value> {
        None
    }
    fn fetch(&self) -> Option<Fetch> {
        None
    }
    /// A notification to show once (title, body).
    fn take_notification(&mut self) -> Option<(String, String)> {
        None
    }
}

#[doc(hidden)]
pub mod __rt {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static REPLY: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }

    pub fn alloc(len: i32) -> i32 {
        let buf = vec![0u8; len.max(0) as usize].into_boxed_slice();
        Box::into_raw(buf) as *mut u8 as usize as i32
    }

    /// # Safety
    /// `ptr`/`len` must come from [`alloc`] (the host writes the message there).
    pub unsafe fn take(ptr: i32, len: i32) -> Vec<u8> {
        let slice = std::ptr::slice_from_raw_parts_mut(ptr as usize as *mut u8, len.max(0) as usize);
        // SAFETY: allocated by `alloc` with exactly this length.
        unsafe { Box::from_raw(slice) }.into_vec()
    }

    pub fn reply(v: &Value) -> i64 {
        REPLY.with(|r| {
            let mut r = r.borrow_mut();
            *r = serde_json::to_vec(v).unwrap_or_else(|_| b"{}".to_vec());
            ((r.as_ptr() as usize as i64) << 32) | r.len() as i64
        })
    }

    pub fn handle<P: Plugin>(slot: &RefCell<Option<P>>, msg: &[u8]) -> Value {
        let Ok(msg) = serde_json::from_slice::<Value>(msg) else { return json!({"error": "bad message"}) };
        let mut slot = slot.borrow_mut();
        let mut error = None;
        match msg.get("event").and_then(Value::as_str).unwrap_or("") {
            "init" => {
                let state = msg.get("state").filter(|s| !s.is_null());
                *slot = Some(P::init(msg.get("config").unwrap_or(&Value::Null), state));
            }
            event => {
                let Some(p) = slot.as_mut() else { return json!({"error": "not initialised"}) };
                match event {
                    "configure" => error = p.configure(msg.get("config").unwrap_or(&Value::Null)).err(),
                    "update" => p.update(&Update {
                        now_ms: msg.get("now_ms").and_then(Value::as_i64).unwrap_or(0),
                        utc_offset_min: msg.get("utc_offset_min").and_then(Value::as_i64).unwrap_or(0) as i32,
                        system: msg.get("system").filter(|s| !s.is_null()).cloned(),
                    }),
                    "action" => p.action(msg.get("id").and_then(Value::as_str).unwrap_or("")),
                    "data" => match (msg.get("ok"), msg.get("error").and_then(Value::as_str)) {
                        (Some(v), _) => p.data(Ok(v)),
                        (None, Some(e)) => p.data(Err(e)),
                        _ => {}
                    },
                    _ => error = Some(format!("unknown event `{event}`")),
                }
            }
        }
        let p = slot.as_mut().expect("initialised above");
        json!({
            "view": p.view(),
            "state": p.state(),
            "fetch": p.fetch(),
            "notify": p.take_notification().map(|(t, b)| json!({"title": t, "body": b})),
            "error": error,
        })
    }
}

/// Export the ABI functions for a [`Plugin`] type.
#[macro_export]
macro_rules! export_plugin {
    ($t:ty) => {
        thread_local! {
            static __NOVABAR_PLUGIN: ::std::cell::RefCell<Option<$t>> = const { ::std::cell::RefCell::new(None) };
        }

        #[no_mangle]
        pub extern "C" fn nb_alloc(len: i32) -> i32 {
            $crate::__rt::alloc(len)
        }

        /// # Safety
        /// Called by the host with a buffer from `nb_alloc`.
        #[no_mangle]
        pub unsafe extern "C" fn nb_call(ptr: i32, len: i32) -> i64 {
            // SAFETY: the host passes back the buffer it got from nb_alloc.
            let msg = unsafe { $crate::__rt::take(ptr, len) };
            let reply = __NOVABAR_PLUGIN.with(|slot| $crate::__rt::handle::<$t>(slot, &msg));
            $crate::__rt::reply(&reply)
        }
    };
}
