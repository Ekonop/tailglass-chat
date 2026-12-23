//! Browser transport + wire glue for Tailglass Chat.
//!
//! Exposes two globals consumed by `web/src/app.js`, mirroring the native
//! `chat-core` behaviour:
//!   - `tgListen(opts)` -> Promise<{ addr, privateKeyJSON, close }>
//!   - `tgDial(opts)`   -> Promise<Connection>
//!
//! The `TCH1` envelope is produced by `chat-core`'s `wire` module (the exact
//! codec the native app and `tailcatchat` use), so framing stays identical.

use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, future_to_promise};

use chat_core::wire::{self, Meta};

/// A connection exposed to JS: `read()`, `write(bytes)`, `closeWrite()`, `close()`.
#[wasm_bindgen]
pub struct Connection {
    inner: tailcat_web::BrowserConn,
}

#[wasm_bindgen]
impl Connection {
    #[wasm_bindgen(js_name = read)]
    pub async fn read(&self) -> Result<JsValue, JsValue> {
        self.inner.read().await
    }
    pub async fn write(&self, data: js_sys::Uint8Array) -> Result<(), JsValue> {
        self.inner.write(data).await
    }
    #[wasm_bindgen(js_name = closeWrite)]
    pub async fn close_write(&self) -> Result<(), JsValue> {
        self.inner.close_write().await
    }
    pub fn close(&self) {
        self.inner.close();
    }
    /// The Tailcat port this connection arrived on (listen side).
    pub fn port(&self) -> u16 {
        self.inner.port
    }
}

#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();

    let listen = Closure::<dyn Fn(JsValue) -> js_sys::Promise>::new(|opts| {
        future_to_promise(async move {
            let promise = tailcat_web::listen_promise(&opts)?;
            let value = JsFuture::from(promise).await?;
            Ok(value)
        })
    });
    let dial = Closure::<dyn Fn(JsValue) -> js_sys::Promise>::new(|opts| {
        future_to_promise(async move {
            let promise = tailcat_web::dial_promise(&opts)?;
            let value = JsFuture::from(promise).await?;
            Ok(value)
        })
    });
    let global = js_sys::global();
    js_sys::Reflect::set(&global, &"tgListen".into(), &listen.into_js_value())?;
    js_sys::Reflect::set(&global, &"tgDial".into(), &dial.into_js_value())?;
    Ok(())
}

fn js_err(e: impl std::fmt::Display) -> JsValue {
    js_sys::Error::new(&e.to_string()).into()
}

// ---- Envelope helpers, callable from JS -----------------------------------

/// Packs a text message envelope: returns the exact `TCH1` bytes.
#[wasm_bindgen(js_name = packText)]
pub fn pack_text(text: &str) -> Vec<u8> {
    wire::encode(&Meta::Text, text.as_bytes())
}

/// Packs a hello handshake envelope with our listener address.
#[wasm_bindgen(js_name = packHello)]
pub fn pack_hello(reply_to: &str) -> Vec<u8> {
    wire::encode(
        &Meta::Hello {
            reply_to: reply_to.to_owned(),
        },
        &[],
    )
}

/// Packs a file envelope.
#[wasm_bindgen(js_name = packFile)]
pub fn pack_file(name: &str, mime: &str, data: Vec<u8>) -> Vec<u8> {
    wire::encode(
        &Meta::File {
            name: name.to_owned(),
            mime: mime.to_owned(),
        },
        &data,
    )
}

/// Unpacks an envelope to `{ type, payload: Uint8Array, meta: object }`.
#[wasm_bindgen(js_name = unpackEnvelope)]
pub fn unpack_envelope(bytes: &[u8]) -> Result<JsValue, JsValue> {
    let limits = wire::Limits::default();
    let (meta, payload) = wire::decode(bytes, &limits).map_err(js_err)?;
    let obj = js_sys::Object::new();
    let type_name = meta.type_name();
    js_sys::Reflect::set(&obj, &"type".into(), &type_name.into())?;
    let arr = js_sys::Uint8Array::new_from_slice(&payload);
    js_sys::Reflect::set(&obj, &"payload".into(), &arr.into())?;
    if let Meta::File { name, mime } = &meta {
        js_sys::Reflect::set(&obj, &"name".into(), &name.as_str().into())?;
        js_sys::Reflect::set(&obj, &"mime".into(), &mime.as_str().into())?;
    }
    if let Meta::Voice { mime, duration } = &meta {
        js_sys::Reflect::set(&obj, &"mime".into(), &mime.as_str().into())?;
        js_sys::Reflect::set(&obj, &"duration".into(), &((*duration) as f64).into())?;
    }
    Ok(obj.into())
}

/// The port numbers, so JS uses the same constants as the core.
#[wasm_bindgen(js_name = ports)]
pub fn ports() -> JsValue {
    let obj = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&obj, &"legacy".into(), &(wire::LEGACY_PORT as f64).into());
    let _ = js_sys::Reflect::set(&obj, &"control".into(), &(wire::CONTROL_PORT as f64).into());
    let _ = js_sys::Reflect::set(&obj, &"text".into(), &(wire::CHAT_PORT as f64).into());
    let _ = js_sys::Reflect::set(&obj, &"file".into(), &(wire::FILE_PORT as f64).into());
    let _ = js_sys::Reflect::set(&obj, &"voice".into(), &(wire::VOICE_PORT as f64).into());
    obj.into()
}
