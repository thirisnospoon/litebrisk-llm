//! Saving the slot's cache to a file and reading it back (ADR 0019).

use net::{Cancel, Net};
use serde_json::json;

use crate::Server;
use crate::chat::ChatError;
use crate::context::post_json;

/// Has the server write slot 0 to `file` in its save folder.
pub fn save_reading(
    net: &Net,
    server: &Server,
    file: String,
    cancel: &Cancel,
) -> impl Future<Output = Result<(), ChatError>> + use<> {
    slot_action(net, server, "/slots/0?action=save", file, cancel)
}

/// Has the server read `file` from its save folder into slot 0.
pub fn restore_reading(
    net: &Net,
    server: &Server,
    file: String,
    cancel: &Cancel,
) -> impl Future<Output = Result<(), ChatError>> + use<> {
    slot_action(net, server, "/slots/0?action=restore", file, cancel)
}

fn slot_action(
    net: &Net,
    server: &Server,
    path: &'static str,
    file: String,
    cancel: &Cancel,
) -> impl Future<Output = Result<(), ChatError>> + use<> {
    let net = net.clone();
    let (port, key) = (server.port(), server.key().to_owned());
    let cancel = cancel.clone();
    async move {
        let body = serde_json::to_vec(&json!({ "filename": file })).unwrap_or_default();
        post_json(&net, port, &key, path, body, &cancel).await?;
        Ok(())
    }
}
