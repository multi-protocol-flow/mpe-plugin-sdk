//! Shared plugin-facing model types.
//!
//! These describe what a plugin node IS (`NodeDescription`) and what an
//! `execute` call RETURNS (`ExecuteResult`). `NodeDescription` and
//! `PortDescription` are the authoritative wire shapes from
//! [`protocol::describe`](crate::protocol::describe) (re-exported here for
//! back-compat with the pre-merge SDK paths); `ExecuteResult` is
//! SDK-local. Optional fields serialize only when present, so minimal
//! plugin code stays clean on the wire.

use serde::{Deserialize, Serialize};

pub use crate::protocol::describe::{NodeDescription, PortDescription};

/// Port direction constant: input port (`"in"`).
pub const PORT_KIND_IN: &str = "in";
/// Port direction constant: output port (`"out"`).
pub const PORT_KIND_OUT: &str = "out";

/// The icon vocabulary the host's frontend can render
/// (`src/lib/nodeIcons.ts` `BACKEND_ICON_MAP` — **keep in sync**).
///
/// `NodeDescription.icon` is a free-form string; the host frontend resolves
/// it against this exact list and silently falls back to a placeholder for
/// anything unknown. The SDK warns on stderr at `describe` time when a node
/// declares an icon outside this list, so plugin authors get immediate
/// feedback instead of a mysteriously "lost" icon in the host UI.
///
/// Sorted byte-lexicographically; mirrors the frontend map keys exactly.
pub const CANONICAL_ICON_NAMES: &[&str] = &[
    "arrow-down-to-line",
    "box",
    "braces",
    "cable",
    "check",
    "check-circle",
    "circle-play",
    "code",
    "command",
    "copy",
    "database",
    "download",
    "ear",
    "eye",
    "eye-off",
    "file-code",
    "file-search",
    "file-text",
    "folder-plus",
    "git-branch",
    "globe",
    "hash",
    "inbox",
    "key",
    "layers",
    "link",
    "list",
    "mail",
    "message-square",
    "network",
    "phone-off",
    "phone-outgoing",
    "play",
    "plug",
    "plugin",
    "plus",
    "puzzle",
    "radio-tower",
    "refresh-cw",
    "rotate-ccw",
    "search",
    "send",
    "server",
    "settings",
    "shuffle",
    "terminal",
    "timer",
    "trash",
    "trash-2",
    "undo",
    "unplug",
    "wifi",
    "wrench",
    "x",
    "x-circle",
];

impl NodeDescription {
    /// Creates a node description with only the mandatory fields; everything
    /// else defaults to absent/empty.
    pub fn new(type_id: impl Into<String>, display_name: impl Into<String>) -> Self {
        Self {
            type_id: type_id.into(),
            display_name: display_name.into(),
            category: None,
            icon: None,
            color: None,
            ports: Vec::new(),
            default_config: serde_json::json!({}),
            config_schema: None,
            frontend: None,
            viewer: None,
            capabilities: crate::protocol::manifest::PluginCapabilities::default(),
        }
    }
}

/// The outcome of one `execute` call, serialized as the `execute` response
/// result. The runtime merges the context's `variable_updates` into the
/// response under a `variable_updates` member (flat top-level keys only,
/// per the locked A10 contract).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecuteResult {
    /// Whether the node execution succeeded; `false` routes to the `false`
    /// port (or aborts) per the node's `on_error` strategy.
    pub success: bool,
    /// Explicitly chosen next ports; empty lets the host apply its default
    /// routing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub next_ports: Vec<String>,
    /// Structured result data surfaced to the flow as `output_data`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_data: Option<serde_json::Value>,
    /// Human-readable error messages (included when `success` is `false`).
    ///
    /// Wire shape per `docs/plugin-protocol.md`: every entry serializes as a
    /// `{"message": "..."}` object (the optional `code` member is
    /// host-visible but the SDK has no code concept). The tolerant
    /// deserializer also accepts legacy plain-string entries (plugins built
    /// against pre-M5b SDK binaries).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "serialize_errors",
        deserialize_with = "deserialize_errors"
    )]
    pub errors: Vec<String>,
    /// Optional ≤ 1 MiB report payload surfaced to the host report as
    /// `plugin_data`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_data: Option<serde_json::Value>,
}

impl Default for ExecuteResult {
    fn default() -> Self {
        Self {
            success: true,
            next_ports: Vec::new(),
            output_data: None,
            errors: Vec::new(),
            report_data: None,
        }
    }
}

impl ExecuteResult {
    /// A successful result carrying `output_data`.
    pub fn ok(output_data: serde_json::Value) -> Self {
        Self {
            output_data: Some(output_data),
            ..Self::default()
        }
    }

    /// A failed result carrying an error message.
    pub fn fail(message: impl Into<String>) -> Self {
        Self {
            success: false,
            errors: vec![message.into()],
            ..Self::default()
        }
    }
}

/// Wire shape of [`ExecuteResult::errors`] per `docs/plugin-protocol.md`:
/// an array of `{"message": ...}` objects (the `code` member is optional).
fn serialize_errors<S>(errors: &[String], serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    use serde::ser::SerializeSeq;
    let mut seq = serializer.serialize_seq(Some(errors.len()))?;
    for message in errors {
        seq.serialize_element(&serde_json::json!({ "message": message }))?;
    }
    seq.end()
}

/// Tolerant reader: accepts both the documented `{"message": ...}` objects
/// and legacy plain-string entries (pre-M5b SDK binaries).
fn deserialize_errors<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let items: Vec<serde_json::Value> = serde::Deserialize::deserialize(deserializer)?;
    Ok(items
        .into_iter()
        .filter_map(|entry| match entry {
            serde_json::Value::String(message) => Some(message),
            serde_json::Value::Object(map) => map
                .get("message")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            _ => None,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execute_result_defaults_success_true() {
        let result = ExecuteResult::default();
        assert!(result.success);
        assert!(result.next_ports.is_empty());
        assert!(result.output_data.is_none());
        assert!(result.errors.is_empty());
    }

    #[test]
    fn execute_result_serializes_minimally() -> Result<(), Box<dyn std::error::Error>> {
        let json = serde_json::to_string(&ExecuteResult::default())?;
        assert_eq!(json, r#"{"success":true}"#);
        let json = serde_json::to_string(&ExecuteResult::fail("boom"))?;
        assert_eq!(json, r#"{"success":false,"errors":[{"message":"boom"}]}"#);
        Ok(())
    }

    #[test]
    fn node_description_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        let node = NodeDescription::new("demo:echo", "Demo Echo");
        let json = serde_json::to_string(&node)?;
        let back: NodeDescription = serde_json::from_str(&json)?;
        assert_eq!(back, node);
        assert_eq!(back.type_id, "demo:echo");
        Ok(())
    }

    #[test]
    fn node_description_frontend_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        let mut node = NodeDescription::new("demo:echo", "Demo Echo");
        node.frontend = Some(crate::protocol::describe::FrontendDescription {
            kind: "iframe".to_string(),
            content: None,
            url: Some("http://demo.localhost/config-panel".to_string()),
        });
        let json = serde_json::to_string(&node)?;
        assert!(json.contains("\"frontend\""));
        let back: NodeDescription = serde_json::from_str(&json)?;
        let frontend = back
            .frontend
            .ok_or_else(|| "frontend missing after round trip".to_string())?;
        assert_eq!(frontend.kind, "iframe");
        assert_eq!(frontend.content, None);
        assert_eq!(
            frontend.url.as_deref(),
            Some("http://demo.localhost/config-panel")
        );
        Ok(())
    }

    /// The canonical icon list must stay sorted (byte-lexicographic, like the
    /// host's reserved-id list) and cover every icon the in-repo example
    /// plugins declare — otherwise a plugin ships an icon the host frontend
    /// silently renders as a fallback.
    #[test]
    fn canonical_icon_names_cover_in_repo_plugins() {
        assert!(CANONICAL_ICON_NAMES.windows(2).all(|w| w[0] < w[1]));
        for icon in [
            // plugins/redis describe() icons
            "database",
            "terminal",
            "plug",
            // plugins/mongo describe() icons
            "search",
            "plus",
            "refresh-cw",
            "trash-2",
            "layers",
        ] {
            assert!(
                CANONICAL_ICON_NAMES.contains(&icon),
                "icon `{icon}` must be renderable by the host frontend"
            );
        }
    }
}
