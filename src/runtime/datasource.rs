//! Async JSON-RPC event loop for datasource plugins.
//!
//! Mirrors [`super::run_with_streams`] with a method set specific to
//! datasource plugins: the host relays `browse`/`get_item`/`get_templates`/
//! `validate_config` requests (each carrying the connection `config`, so
//! plugins stay stateless) plus the shared `describe` handshake. Framing,
//! the single-writer task, malformed-frame skipping and
//! spawn-per-request pipelining are all reused from the protocol runtime —
//! only the method dispatch and the [`DatasourcePlugin`] trait differ.
//!
//! Error mapping (aligned with `ui_call_task` in `super::dispatch`):
//! - params fail to parse → JSON-RPC `-32602` (Invalid params);
//! - the plugin returns `Err(message)` → JSON-RPC `-32601` carrying the
//!   plugin's message;
//! - an unknown method → JSON-RPC `-32601` (Method not found).

use std::future::Future;
use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;

use crate::protocol::datasource::{
    BrowseParams, DataItem, DatasourceDescription, GetItemParams, GetTemplatesParams,
    NodeTemplate, ValidateConfigParams, ValidateConfigResult,
};
use crate::protocol::error::JsonRpcError;
use crate::protocol::request::Request;
use crate::protocol::response::Response;

use super::{RuntimeError, FRAME_CHANNEL_CAPACITY};

/// Result of one datasource RPC; `Err(String)` becomes a JSON-RPC error.
pub type DatasourceResult<T> = Result<T, String>;

/// The datasource plugin contract: describe the datasources this plugin
/// provides and answer host-relayed browse/template/config RPCs. The
/// runtime owns all I/O; implementations are pure handlers and stateless —
/// every request carries the connection `config`.
///
/// `browse`/`get_item`/`get_templates`/`validate_config` return
/// `impl Future + Send`: the runtime awaits them inside spawned tasks
/// (spawn-per-request pipelining), so the futures must be `Send`. A plain
/// `async fn` cannot express a `Send` bound on stable, hence the RPITIT
/// shape (same as [`super::Plugin`]).
pub trait DatasourcePlugin: Send + Sync + 'static {
    /// Returns the datasources this plugin provides.
    fn describe(&self) -> Vec<DatasourceDescription>;

    /// Lists the children of a resource (or the top level of a resource).
    /// The default rejects the call.
    fn browse(
        &self,
        _ctx: &DatasourceContext,
    ) -> impl Future<Output = DatasourceResult<Vec<DataItem>>> + Send {
        async move { Err("browse not implemented".to_string()) }
    }

    /// Fetches one item's full detail. The default rejects the call.
    fn get_item(
        &self,
        _ctx: &DatasourceContext,
    ) -> impl Future<Output = DatasourceResult<DataItem>> + Send {
        async move { Err("get_item not implemented".to_string()) }
    }

    /// Converts platform items into canvas node templates. The default
    /// rejects the call.
    fn get_templates(
        &self,
        _ctx: &DatasourceContext,
    ) -> impl Future<Output = DatasourceResult<Vec<NodeTemplate>>> + Send {
        async move { Err("get_templates not implemented".to_string()) }
    }

    /// Validates a connection config. The default rejects the call.
    fn validate_config(
        &self,
        _ctx: &DatasourceContext,
    ) -> impl Future<Output = DatasourceResult<ValidateConfigResult>> + Send {
        async move { Err("validate_config not implemented".to_string()) }
    }
}

/// Per-request context handed to a [`DatasourcePlugin`] handler. Fields are
/// filled per method (`browse`/`get_item`/`get_templates`/`validate` each use their
/// own subset); untouched fields are at their default value.
#[derive(Debug, Clone, Default)]
pub struct DatasourceContext {
    /// Connection config as saved by the host (e.g. `{"api_key": "..."}`).
    pub config: serde_json::Value,
    /// Resource id being browsed / the item lives under.
    pub resource_id: Option<String>,
    /// Parent item id (browse of a child resource).
    pub parent_id: Option<String>,
    /// 1-based page number (browse).
    pub page: u32,
    /// Page size (browse).
    pub size: u32,
    /// Item id (`get_item`).
    pub item_id: Option<String>,
    /// Item ids to convert (`get_templates`).
    pub item_ids: Vec<String>,
}

impl DatasourceContext {
    /// Builds a browse context from [`BrowseParams`].
    pub fn from_browse(params: BrowseParams) -> Self {
        Self {
            config: params.config,
            resource_id: Some(params.resource_id),
            parent_id: params.parent_id,
            page: params.page,
            size: params.size,
            ..Self::default()
        }
    }

    /// Builds a `get_item` context from [`GetItemParams`].
    pub fn from_get_item(params: GetItemParams) -> Self {
        Self {
            config: params.config,
            resource_id: Some(params.resource_id),
            item_id: Some(params.item_id),
            ..Self::default()
        }
    }

    /// Builds a `get_templates` context from [`GetTemplatesParams`].
    pub fn from_get_templates(params: GetTemplatesParams) -> Self {
        Self {
            config: params.config,
            item_ids: params.item_ids,
            ..Self::default()
        }
    }

    /// Builds a `validate_config` context from [`ValidateConfigParams`].
    pub fn from_validate_config(params: ValidateConfigParams) -> Self {
        Self {
            config: params.config,
            ..Self::default()
        }
    }
}

/// Runs the datasource plugin event loop against the real process stdio
/// until a clean EOF or a `shutdown` message. The plugin must implement
/// [`DatasourcePlugin`].
pub async fn run_datasource<P: DatasourcePlugin>(plugin: P) -> Result<(), RuntimeError> {
    run_datasource_with_streams(plugin, tokio::io::stdin(), tokio::io::stdout()).await
}

/// The datasource event loop, generic over the streams so tests can drive it
/// with in-memory duplex pairs. The output stream must be `Send` because the
/// writer task owns it.
pub(crate) async fn run_datasource_with_streams<P: DatasourcePlugin>(
    plugin: P,
    input: impl AsyncRead + Unpin,
    output: impl AsyncWrite + Unpin + Send + 'static,
) -> Result<(), RuntimeError> {
    let plugin = Arc::new(plugin);
    let (frame_tx, frame_rx) = mpsc::channel(FRAME_CHANNEL_CAPACITY);
    let writer_task = tokio::spawn(super::writer_loop(output, frame_rx));
    let mut reader = super::frame::FrameReader::new(input);

    loop {
        let line = match reader.next_frame().await {
            Ok(Some(line)) => line,
            Ok(None) => break, // clean EOF: the host closed stdin.
            Err(super::frame::FrameError::UnexpectedEof) => break,
            Err(super::frame::FrameError::Io(err)) => return Err(RuntimeError::Io(err)),
            Err(err) => {
                eprintln!("mpe-plugin-sdk: skipping malformed frame: {err}");
                continue;
            }
        };
        match super::dispatch::demux(&line) {
            Some(super::dispatch::Message::Request(request)) => {
                let action = handle_request(&plugin, request, frame_tx.clone()).await?;
                if action == super::dispatch::Action::Shutdown {
                    break;
                }
            }
            Some(super::dispatch::Message::Notification(notification)) => {
                if handle_notification(&notification) {
                    break;
                }
            }
            None => eprintln!("mpe-plugin-sdk: frame is neither request nor notification"),
        }
    }

    drop(frame_tx); // signal the writer to drain and exit.
    let _ = writer_task.await;
    Ok(())
}

/// Handles one request; `browse`/`get_item`/`get_templates`/
/// `validate_config` are spawned per request (pipelining), `describe` and
/// `shutdown` are answered inline. Returns the next loop action.
async fn handle_request<P: DatasourcePlugin>(
    plugin: &Arc<P>,
    request: Request,
    frame_tx: mpsc::Sender<Vec<u8>>,
) -> Result<super::dispatch::Action, RuntimeError> {
    match request.method.as_str() {
        crate::protocol::describe::DESCRIBE_METHOD => {
            let datasources = plugin.describe();
            let result = serde_json::to_value(datasources).map_err(RuntimeError::Serialize)?;
            send_response(
                &frame_tx,
                &Response::Success {
                    id: request.id,
                    result,
                },
            )
            .await?;
            Ok(super::dispatch::Action::Continue)
        }
        crate::protocol::datasource::BROWSE_METHOD => {
            tokio::spawn(browse_task(Arc::clone(plugin), request, frame_tx));
            Ok(super::dispatch::Action::Continue)
        }
        crate::protocol::datasource::GET_ITEM_METHOD => {
            tokio::spawn(get_item_task(Arc::clone(plugin), request, frame_tx));
            Ok(super::dispatch::Action::Continue)
        }
        crate::protocol::datasource::GET_TEMPLATES_METHOD => {
            tokio::spawn(get_templates_task(Arc::clone(plugin), request, frame_tx));
            Ok(super::dispatch::Action::Continue)
        }
        crate::protocol::datasource::VALIDATE_CONFIG_METHOD => {
            tokio::spawn(validate_config_task(Arc::clone(plugin), request, frame_tx));
            Ok(super::dispatch::Action::Continue)
        }
        "shutdown" => {
            send_response(
                &frame_tx,
                &Response::Success {
                    id: request.id,
                    result: serde_json::Value::Null,
                },
            )
            .await?;
            Ok(super::dispatch::Action::Shutdown)
        }
        _ => {
            send_response(
                &frame_tx,
                &Response::Error {
                    id: request.id,
                    error: JsonRpcError::method_not_found(),
                },
            )
            .await?;
            Ok(super::dispatch::Action::Continue)
        }
    }
}

/// Runs one browse request in its own task. Bad params → `-32602`; a
/// plugin-side `Err(String)` → `-32601` with the plugin's message.
async fn browse_task<P: DatasourcePlugin>(
    plugin: Arc<P>,
    request: Request,
    frame_tx: mpsc::Sender<Vec<u8>>,
) {
    let response = match serde_json::from_value::<BrowseParams>(request.params) {
        Err(err) => {
            eprintln!("mpe-plugin-sdk: browse params parse failed: {err}");
            Response::Error {
                id: request.id,
                error: JsonRpcError::invalid_params(),
            }
        }
        Ok(params) => {
            let ctx = DatasourceContext::from_browse(params);
            match plugin.browse(&ctx).await {
                Ok(items) => match serde_json::to_value(items) {
                    Ok(result) => Response::Success {
                        id: request.id,
                        result,
                    },
                    Err(err) => {
                        eprintln!("mpe-plugin-sdk: browse result serialization failed: {err}");
                        Response::Error {
                            id: request.id,
                            error: JsonRpcError::internal_error(),
                        }
                    }
                },
                Err(message) => Response::Error {
                    id: request.id,
                    error: JsonRpcError {
                        code: -32601,
                        message,
                        data: None,
                    },
                },
            }
        }
    };
    if let Err(err) = send_response(&frame_tx, &response).await {
        eprintln!("mpe-plugin-sdk: failed to send browse response: {err}");
    }
}

/// Runs one `get_item` request in its own task (error mapping as browse).
async fn get_item_task<P: DatasourcePlugin>(
    plugin: Arc<P>,
    request: Request,
    frame_tx: mpsc::Sender<Vec<u8>>,
) {
    let response = match serde_json::from_value::<GetItemParams>(request.params) {
        Err(err) => {
            eprintln!("mpe-plugin-sdk: get_item params parse failed: {err}");
            Response::Error {
                id: request.id,
                error: JsonRpcError::invalid_params(),
            }
        }
        Ok(params) => {
            let ctx = DatasourceContext::from_get_item(params);
            match plugin.get_item(&ctx).await {
                Ok(item) => match serde_json::to_value(item) {
                    Ok(result) => Response::Success {
                        id: request.id,
                        result,
                    },
                    Err(err) => {
                        eprintln!("mpe-plugin-sdk: get_item result serialization failed: {err}");
                        Response::Error {
                            id: request.id,
                            error: JsonRpcError::internal_error(),
                        }
                    }
                },
                Err(message) => Response::Error {
                    id: request.id,
                    error: JsonRpcError {
                        code: -32601,
                        message,
                        data: None,
                    },
                },
            }
        }
    };
    if let Err(err) = send_response(&frame_tx, &response).await {
        eprintln!("mpe-plugin-sdk: failed to send get_item response: {err}");
    }
}

/// Runs one `get_templates` request in its own task (error mapping as browse).
async fn get_templates_task<P: DatasourcePlugin>(
    plugin: Arc<P>,
    request: Request,
    frame_tx: mpsc::Sender<Vec<u8>>,
) {
    let response = match serde_json::from_value::<GetTemplatesParams>(request.params) {
        Err(err) => {
            eprintln!("mpe-plugin-sdk: get_templates params parse failed: {err}");
            Response::Error {
                id: request.id,
                error: JsonRpcError::invalid_params(),
            }
        }
        Ok(params) => {
            let ctx = DatasourceContext::from_get_templates(params);
            match plugin.get_templates(&ctx).await {
                Ok(templates) => match serde_json::to_value(templates) {
                    Ok(result) => Response::Success {
                        id: request.id,
                        result,
                    },
                    Err(err) => {
                        eprintln!(
                            "mpe-plugin-sdk: get_templates result serialization failed: {err}"
                        );
                        Response::Error {
                            id: request.id,
                            error: JsonRpcError::internal_error(),
                        }
                    }
                },
                Err(message) => Response::Error {
                    id: request.id,
                    error: JsonRpcError {
                        code: -32601,
                        message,
                        data: None,
                    },
                },
            }
        }
    };
    if let Err(err) = send_response(&frame_tx, &response).await {
        eprintln!("mpe-plugin-sdk: failed to send get_templates response: {err}");
    }
}

/// Runs one `validate_config` request in its own task (error mapping as
/// browse).
async fn validate_config_task<P: DatasourcePlugin>(
    plugin: Arc<P>,
    request: Request,
    frame_tx: mpsc::Sender<Vec<u8>>,
) {
    let response = match serde_json::from_value::<ValidateConfigParams>(request.params) {
        Err(err) => {
            eprintln!("mpe-plugin-sdk: validate_config params parse failed: {err}");
            Response::Error {
                id: request.id,
                error: JsonRpcError::invalid_params(),
            }
        }
        Ok(params) => {
            let ctx = DatasourceContext::from_validate_config(params);
            match plugin.validate_config(&ctx).await {
                Ok(result) => match serde_json::to_value(result) {
                    Ok(result) => Response::Success {
                        id: request.id,
                        result,
                    },
                    Err(err) => {
                        eprintln!(
                            "mpe-plugin-sdk: validate_config result serialization failed: {err}"
                        );
                        Response::Error {
                            id: request.id,
                            error: JsonRpcError::internal_error(),
                        }
                    }
                },
                Err(message) => Response::Error {
                    id: request.id,
                    error: JsonRpcError {
                        code: -32601,
                        message,
                        data: None,
                    },
                },
            }
        }
    };
    if let Err(err) = send_response(&frame_tx, &response).await {
        eprintln!("mpe-plugin-sdk: failed to send validate_config response: {err}");
    }
}

/// Handles one notification; returns `true` when the loop must exit.
///
/// Datasource RPCs are short-lived host-relayed queries with no cancellation
/// hook, so `cancel`/`flowEnded` are ignored (matching a plugin that simply
/// never opted in) and `shutdown` stops the loop — same semantics as the
/// protocol runtime.
fn handle_notification(notification: &crate::protocol::notification::Notification) -> bool {
    match notification.method.as_str() {
        "shutdown" => true,
        "cancel" => {
            eprintln!(
                "mpe-plugin-sdk: datasource cancel notification ignored (no in-flight RPC to cancel)"
            );
            false
        }
        "flowEnded" => {
            // No per-execution resources to release.
            false
        }
        method => {
            eprintln!("mpe-plugin-sdk: ignoring unknown notification `{method}`");
            false
        }
    }
}

/// Serializes and enqueues one response frame, awaiting backpressure.
async fn send_response(
    frame_tx: &mpsc::Sender<Vec<u8>>,
    response: &Response,
) -> Result<(), RuntimeError> {
    let bytes = serde_json::to_vec(response).map_err(RuntimeError::Serialize)?;
    frame_tx
        .send(bytes)
        .await
        .map_err(|_| RuntimeError::StdoutClosed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::datasource::{DataItemProtocol, KeyValue, SourceRef};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A fake datasource plugin: one `demo` datasource with a `project`
    /// resource; browse returns a fixed project list, `get_templates` maps
    /// each item to an `http` node template.
    #[derive(Default)]
    struct FakeDatasource;

    impl DatasourcePlugin for FakeDatasource {
        fn describe(&self) -> Vec<DatasourceDescription> {
            vec![DatasourceDescription {
                id: "demo".to_string(),
                display_name: "Demo".to_string(),
                auth: crate::protocol::datasource::DatasourceAuth {
                    r#type: "api_key".to_string(),
                },
                config_schema: None,
                resources: vec![crate::protocol::datasource::DatasourceResource {
                    id: "project".to_string(),
                    label: "项目".to_string(),
                    children: None,
                    leaf: true,
                }],
            }]
        }

        #[allow(clippy::manual_async_fn)]
        fn browse(
            &self,
            ctx: &DatasourceContext,
        ) -> impl Future<Output = DatasourceResult<Vec<DataItem>>> + Send {
            let config = ctx.config.clone();
            async move {
                if config.get("api_key").is_none() {
                    return Err("missing api_key".to_string());
                }
                Ok(vec![DataItem {
                    id: "42".to_string(),
                    name: "Demo project".to_string(),
                    protocol: DataItemProtocol::Other,
                    method: None,
                    path: None,
                    summary: None,
                    extra: vec![KeyValue {
                        label: "ID".to_string(),
                        value: "42".to_string(),
                    }],
                    raw: Some(serde_json::json!({"id": 42})),
                }])
            }
        }

        #[allow(clippy::manual_async_fn)]
        fn validate_config(
            &self,
            ctx: &DatasourceContext,
        ) -> impl Future<Output = DatasourceResult<ValidateConfigResult>> + Send {
            let config = ctx.config.clone();
            async move {
                if config.get("api_key").is_some() {
                    Ok(ValidateConfigResult {
                        valid: true,
                        message: None,
                    })
                } else {
                    Ok(ValidateConfigResult {
                        valid: false,
                        message: Some("missing api_key".to_string()),
                    })
                }
            }
        }

        #[allow(clippy::manual_async_fn)]
        fn get_templates(
            &self,
            ctx: &DatasourceContext,
        ) -> impl Future<Output = DatasourceResult<Vec<NodeTemplate>>> + Send {
            let item_ids = ctx.item_ids.clone();
            async move {
                Ok(item_ids
                    .into_iter()
                    .map(|id| NodeTemplate {
                        type_id: "http".to_string(),
                        name: format!("GET /api/{id}"),
                        data: serde_json::json!({"method": "GET", "url": format!("/api/{id}")}),
                        source_ref: Some(SourceRef {
                            datasource: "demo".to_string(),
                            item_id: id,
                            updated_at: None,
                        }),
                    })
                    .collect())
            }
        }
    }

    /// Spawns the datasource event loop over in-memory duplex pairs; returns
    /// the host's write half, read half, and the loop task.
    async fn spawn_in_memory() -> (
        tokio::io::DuplexStream,
        tokio::io::DuplexStream,
        tokio::task::JoinHandle<Result<(), RuntimeError>>,
    ) {
        let (host_tx, plugin_rx) = tokio::io::duplex(64 * 1024);
        let (plugin_tx, host_rx) = tokio::io::duplex(64 * 1024);
        let task = tokio::spawn(run_datasource_with_streams(FakeDatasource, plugin_rx, plugin_tx));
        (host_tx, host_rx, task)
    }

    /// Reads one `LF`-delimited frame from the host's read half.
    async fn read_response(
        rx: &mut tokio::io::DuplexStream,
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut frame = Vec::new();
        loop {
            let mut byte = [0u8; 1];
            let n = rx.read(&mut byte).await?;
            if n == 0 {
                return Err("stream closed before a complete frame".into());
            }
            frame.push(byte[0]);
            if byte[0] == b'\n' {
                return Ok(frame);
            }
        }
    }

    #[tokio::test]
    async fn run_datasource_roundtrips_rpcs_in_memory() -> Result<(), Box<dyn std::error::Error>> {
        let (mut host_tx, mut host_rx, task) = spawn_in_memory().await;
        host_tx
            .write_all(
                b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"describe\",\"params\":{}}\n",
            )
            .await?;
        host_tx
            .write_all(
                b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"browse\",\"params\":{\"config\":{\"api_key\":\"k\"},\"resource_id\":\"project\"}}\n",
            )
            .await?;
        host_tx
            .write_all(
                b"{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"get_templates\",\"params\":{\"config\":{\"api_key\":\"k\"},\"item_ids\":[\"42\"]}}\n",
            )
            .await?;

        let frames = [
            read_response(&mut host_rx).await?,
            read_response(&mut host_rx).await?,
            read_response(&mut host_rx).await?,
        ];
        let responses: Vec<serde_json::Value> = frames
            .iter()
            .map(|f| serde_json::from_slice::<serde_json::Value>(f))
            .collect::<Result<_, _>>()?;

        let describe = responses
            .iter()
            .find(|r| r["id"] == 1)
            .ok_or_else(|| "missing describe response".to_string())?;
        let datasources: Vec<DatasourceDescription> =
            serde_json::from_value(describe["result"].clone())?;
        assert_eq!(datasources.len(), 1);
        assert_eq!(datasources[0].id, "demo");

        let browse = responses
            .iter()
            .find(|r| r["id"] == 2)
            .ok_or_else(|| "missing browse response".to_string())?;
        let items: Vec<DataItem> = serde_json::from_value(browse["result"].clone())?;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "42");
        assert_eq!(items[0].name, "Demo project");

        let templates = responses
            .iter()
            .find(|r| r["id"] == 3)
            .ok_or_else(|| "missing get_templates response".to_string())?;
        let templates: Vec<NodeTemplate> =
            serde_json::from_value(templates["result"].clone())?;
        assert_eq!(templates.len(), 1);
        assert_eq!(templates[0].type_id, "http");
        assert_eq!(templates[0].data["url"], "/api/42");
        assert_eq!(
            templates[0].source_ref.as_ref().map(|s| s.item_id.as_str()),
            Some("42")
        );

        host_tx.shutdown().await?;
        task.await??;
        Ok(())
    }

    /// A plugin-side `Err(String)` becomes a `-32601` error carrying the
    /// plugin's message.
    #[tokio::test]
    async fn run_datasource_plugin_error_is_relayed() -> Result<(), Box<dyn std::error::Error>> {
        let (mut host_tx, mut host_rx, task) = spawn_in_memory().await;
        host_tx
            .write_all(
                b"{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"browse\",\"params\":{\"config\":{},\"resource_id\":\"project\"}}\n",
            )
            .await?;
        let frame = read_response(&mut host_rx).await?;
        let response: serde_json::Value = serde_json::from_slice(&frame)?;
        assert_eq!(response["id"], 4);
        assert_eq!(response["error"]["code"], -32601);
        assert_eq!(response["error"]["message"], "missing api_key");
        host_tx.shutdown().await?;
        task.await??;
        Ok(())
    }

    /// An unknown method produces a JSON-RPC `-32601` error; bad params
    /// produce `-32602`.
    #[tokio::test]
    async fn run_datasource_bad_method_and_params() -> Result<(), Box<dyn std::error::Error>> {
        let (mut host_tx, mut host_rx, task) = spawn_in_memory().await;
        host_tx
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"nope\",\"params\":{}}\n")
            .await?;
        host_tx
            .write_all(
                b"{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"browse\",\"params\":\"not-an-object\"}\n",
            )
            .await?;
        let frames = [
            read_response(&mut host_rx).await?,
            read_response(&mut host_rx).await?,
        ];
        let responses: Vec<serde_json::Value> = frames
            .iter()
            .map(|f| serde_json::from_slice::<serde_json::Value>(f))
            .collect::<Result<_, _>>()?;
        let unknown = responses
            .iter()
            .find(|r| r["id"] == 5)
            .ok_or_else(|| "missing unknown-method response".to_string())?;
        assert_eq!(unknown["error"]["code"], -32601);
        assert_eq!(unknown["error"]["message"], "Method not found");
        let bad_params = responses
            .iter()
            .find(|r| r["id"] == 6)
            .ok_or_else(|| "missing bad-params response".to_string())?;
        assert_eq!(bad_params["error"]["code"], -32602);
        host_tx.shutdown().await?;
        task.await??;
        Ok(())
    }

    /// A malformed JSON frame is skipped (logged to stderr), not fatal; the
    /// loop keeps serving subsequent requests.
    #[tokio::test]
    async fn run_datasource_skips_malformed_frame() -> Result<(), Box<dyn std::error::Error>> {
        let (mut host_tx, mut host_rx, task) = spawn_in_memory().await;
        host_tx.write_all(b"this is not json\n").await?;
        host_tx
            .write_all(
                b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"validate_config\",\"params\":{\"config\":{\"api_key\":\"k\"}}}\n",
            )
            .await?;
        let frame = read_response(&mut host_rx).await?;
        let response: serde_json::Value = serde_json::from_slice(&frame)?;
        assert_eq!(response["id"], 7);
        assert_eq!(response["result"]["valid"], true);
        host_tx.shutdown().await?;
        task.await??;
        Ok(())
    }
}
