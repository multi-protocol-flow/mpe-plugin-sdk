//! Datasource plugin wire contract — shared between host and plugins.
//!
//! A datasource plugin exposes read-only platform resources (e.g. an API
//! management platform's projects and APIs) as browsable trees. The host
//! relays `browse`/`get_item`/`get_templates`/`validate_config` requests
//! from the frontend to the plugin process; every request carries the
//! connection `config` so plugins stay stateless. This module is strictly
//! host-agnostic — it depends only on `serde`/`serde_json` — so the SDK and
//! the host share the exact wire contract.
//!
//! Output contract: the only way a platform entry becomes a canvas node is
//! [`NodeTemplate`] (`get_templates`), whose `data` is used verbatim as the
//! dropped node's `data` and whose `type_id` must be a host-known node type.

use serde::{Deserialize, Serialize};

/// Wire method name of the browse RPC (list children of a resource).
pub const BROWSE_METHOD: &str = "browse";
/// Wire method name of the `get_item` RPC (fetch one item's full detail).
pub const GET_ITEM_METHOD: &str = "get_item";
/// Wire method name of the `get_templates` RPC (platform entries → canvas
/// node templates).
pub const GET_TEMPLATES_METHOD: &str = "get_templates";
/// Wire method name of the `validate_config` RPC (connection config check).
pub const VALIDATE_CONFIG_METHOD: &str = "validate_config";

/// The protocol family a data item maps to; corresponds to the host node
/// families. `other` covers platforms the host cannot map directly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DataItemProtocol {
    /// HTTP(S) — maps to the host `http` node.
    Http,
    /// WebSocket — maps to the host `ws` node family.
    WebSocket,
    /// Server-Sent Events — maps to the host `sse` node family.
    Sse,
    /// TCP — maps to the host `tcp` node family.
    Tcp,
    /// GraphQL — maps to the host `graphql` node family.
    Graphql,
    /// MQTT — maps to the host `mqtt` plugin node family.
    Mqtt,
    /// Kafka — maps to the host `kafka` plugin node family.
    Kafka,
    /// Unmapped platform entry; host renders it without a protocol badge.
    Other,
}

/// One registered datasource, returned by the `describe` handshake.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatasourceDescription {
    /// Unique datasource id (e.g. `"eolink"`); the host indexes registrations
    /// by this id.
    pub id: String,
    /// Human-readable display name shown in the left sidebar.
    pub display_name: String,
    /// Connection auth flavor (`"api_key"` / `"oauth2"` / `"none"`).
    pub auth: DatasourceAuth,
    /// JSON Schema for the connection config form (drives the host's inline
    /// config UI); `None` = free-form config, no schema validation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_schema: Option<serde_json::Value>,
    /// Top-level browseable resources (e.g. project list, api list).
    pub resources: Vec<DatasourceResource>,
}

/// Connection auth flavor; the wire member is `"type"`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatasourceAuth {
    /// `"api_key"` | `"oauth2"` | `"none"`.
    #[serde(rename = "type")]
    pub r#type: String,
}

/// One browseable resource level in a datasource tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatasourceResource {
    /// Resource id, e.g. `"project"` / `"api"`.
    pub id: String,
    /// Human-readable label, e.g. `"项目"` / `"接口"`.
    pub label: String,
    /// Child resource id to browse when a parent entry is expanded; `None` =
    /// no children.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<String>,
    /// `true` = entries of this resource are draggable leaf items; `false` =
    /// entries are expandable groups.
    #[serde(default)]
    pub leaf: bool,
}

/// One browsable platform entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataItem {
    /// Item id; for leaf entries this is what `get_item`/`get_templates`
    /// receive (may embed parent ids, e.g. `"project:api"`).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Protocol family hint.
    pub protocol: DataItemProtocol,
    /// HTTP method (HTTP-family items).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Path or endpoint (HTTP-family items).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// One-line description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Platform-specific display fields rendered as key-value pairs.
    #[serde(default)]
    pub extra: Vec<KeyValue>,
    /// The original platform object; the host forwards it verbatim to
    /// `get_item`/`get_templates` so plugins never lose fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<serde_json::Value>,
}

/// A display key-value pair (platform-specific fields).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyValue {
    /// Display label, e.g. `"项目 ID"`.
    pub label: String,
    /// Display value.
    pub value: String,
}

/// Params of the browse RPC. Every request carries the connection `config`:
/// the host stores it per datasource and forwards it, keeping plugins
/// stateless.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrowseParams {
    /// Connection config as saved by the host (e.g. `{"api_key": "..."}`).
    pub config: serde_json::Value,
    /// Resource id being browsed (e.g. `"project"` / `"api"`).
    pub resource_id: String,
    /// Parent item id (e.g. a project id when browsing its APIs); `None` for
    /// top-level resources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    /// 1-based page number; defaults to 1.
    #[serde(default = "default_page")]
    pub page: u32,
    /// Page size; defaults to 100.
    #[serde(default = "default_size")]
    pub size: u32,
}

fn default_page() -> u32 {
    1
}

fn default_size() -> u32 {
    100
}

/// Params of the `get_item` RPC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GetItemParams {
    /// Connection config.
    pub config: serde_json::Value,
    /// Resource id the item lives under.
    pub resource_id: String,
    /// Item id (as returned by browse).
    pub item_id: String,
}

/// Params of the `get_templates` RPC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GetTemplatesParams {
    /// Connection config.
    pub config: serde_json::Value,
    /// Item ids to convert into node templates.
    pub item_ids: Vec<String>,
}

/// Params of the `validate_config` RPC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidateConfigParams {
    /// Connection config to validate.
    pub config: serde_json::Value,
}

/// Result of the `validate_config` RPC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidateConfigResult {
    /// Whether the config is usable (e.g. the API key authenticates).
    pub valid: bool,
    /// Human-readable rejection reason; present when `valid` is `false`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// The unique output contract (D2): a platform entry converted into a
/// draggable canvas node. Returned by the `get_templates` RPC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeTemplate {
    /// Host-known node `type_id` (built-in, e.g. `"http"`, or a plugin
    /// node, e.g. `"kafka:produce"`).
    pub type_id: String,
    /// Display name for the dropped node.
    pub name: String,
    /// Node `data` used verbatim when the node is dropped on the canvas.
    pub data: serde_json::Value,
    /// Provenance link back to the source platform item (host-side
    /// traceability; optional).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_ref: Option<SourceRef>,
}

/// Provenance of a template: which datasource/item it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceRef {
    /// Datasource id the item belongs to.
    pub datasource: String,
    /// Source item id.
    pub item_id: String,
    /// Last-fetched timestamp (ISO 8601; optional).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datasource_description_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        let description = DatasourceDescription {
            id: "eolink".to_string(),
            display_name: "Eolink".to_string(),
            auth: DatasourceAuth {
                r#type: "api_key".to_string(),
            },
            config_schema: Some(serde_json::json!({
                "type": "object",
                "properties": {"api_key": {"type": "string", "format": "password"}},
                "required": ["api_key"]
            })),
            resources: vec![
                DatasourceResource {
                    id: "project".to_string(),
                    label: "项目".to_string(),
                    children: Some("api".to_string()),
                    leaf: false,
                },
                DatasourceResource {
                    id: "api".to_string(),
                    label: "接口".to_string(),
                    children: None,
                    leaf: true,
                },
            ],
        };
        let json = serde_json::to_string(&description)?;
        let back: DatasourceDescription = serde_json::from_str(&json)?;
        assert_eq!(back, description);
        let parsed: serde_json::Value = serde_json::from_str(&json)?;
        assert_eq!(parsed["auth"]["type"], "api_key");
        assert_eq!(parsed["resources"][0]["children"], "api");
        Ok(())
    }

    #[test]
    fn data_item_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        let item = DataItem {
            id: "42:77".to_string(),
            name: "Get user".to_string(),
            protocol: DataItemProtocol::Http,
            method: Some("GET".to_string()),
            path: Some("/users/{id}".to_string()),
            summary: Some("Fetch one user".to_string()),
            extra: vec![KeyValue {
                label: "分组".to_string(),
                value: "用户".to_string(),
            }],
            raw: Some(serde_json::json!({"uri": "/users/{id}"})),
        };
        let json = serde_json::to_string(&item)?;
        assert_eq!(json, r#"{"id":"42:77","name":"Get user","protocol":"http","method":"GET","path":"/users/{id}","summary":"Fetch one user","extra":[{"label":"分组","value":"用户"}],"raw":{"uri":"/users/{id}"}}"#);
        let back: DataItem = serde_json::from_str(&json)?;
        assert_eq!(back, item);
        Ok(())
    }

    #[test]
    fn browse_params_defaults_page_and_size() {
        // page/size absent on the wire → defaults apply.
        let params: BrowseParams = serde_json::from_str(
            r#"{"config":{"api_key":"k"},"resource_id":"api","parent_id":"42"}"#,
        )
        .unwrap_or_else(|e| panic!("browse params without page/size should parse: {e}"));
        assert_eq!(params.page, 1);
        assert_eq!(params.size, 100);
        assert_eq!(params.parent_id.as_deref(), Some("42"));
        // Explicit values round-trip.
        let explicit: BrowseParams = serde_json::from_str(
            r#"{"config":{},"resource_id":"api","parent_id":"42","page":3,"size":50}"#,
        )
        .unwrap_or_else(|e| panic!("browse params with page/size should parse: {e}"));
        assert_eq!(explicit.page, 3);
        assert_eq!(explicit.size, 50);
    }

    #[test]
    fn node_template_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        let template = NodeTemplate {
            type_id: "http".to_string(),
            name: "GET /users".to_string(),
            data: serde_json::json!({"method": "GET", "url": "/users", "headers": {}}),
            source_ref: Some(SourceRef {
                datasource: "eolink".to_string(),
                item_id: "42:77".to_string(),
                updated_at: Some("2026-08-05T00:00:00Z".to_string()),
            }),
        };
        let json = serde_json::to_string(&template)?;
        let back: NodeTemplate = serde_json::from_str(&json)?;
        assert_eq!(back, template);
        Ok(())
    }

    #[test]
    fn validate_config_result_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        let ok = ValidateConfigResult {
            valid: true,
            message: None,
        };
        let json = serde_json::to_string(&ok)?;
        assert_eq!(json, r#"{"valid":true}"#);
        let back: ValidateConfigResult = serde_json::from_str(&json)?;
        assert_eq!(back, ok);

        let bad = ValidateConfigResult {
            valid: false,
            message: Some("invalid api key".to_string()),
        };
        let back: ValidateConfigResult = serde_json::from_str(&serde_json::to_string(&bad)?)?;
        assert_eq!(back, bad);
        Ok(())
    }
}
