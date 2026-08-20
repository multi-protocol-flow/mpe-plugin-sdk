//! MPE plugin SDK — the crate plugin authors link against.
//!
//! One crate, two layers:
//!
//! - [`protocol`] — the shared wire contract (JSON-RPC 2.0 subset, plugin
//!   manifest schema, describe handshake types, framing constants). The host
//!   depends on this crate with `default-features = false` to consume the
//!   wire types without pulling in the runtime.
//! - the SDK proper (`context`/`runtime`/`pool`/`types`/`macros`) — the
//!   runtime, entry-point macro and model types plugin authors build against.
//!
//! The crate deliberately does NOT depend on `flow-engine-core` or
//! `flow-engine-plugin` (host types): plugins are sidecar subprocesses that
//! speak JSON-RPC 2.0 over stdio, and must never inherit host internals.
//!
//! # Quick start
//!
//! ```ignore
//! use mpe_plugin_sdk::prelude::*;
//!
//! #[derive(Default)]
//! struct MyPlugin;
//!
//! impl Plugin for MyPlugin {
//!     fn describe(&self) -> Vec<NodeDescription> {
//!         vec![NodeDescription::new("vendor:my-node", "My Node")]
//!     }
//!     fn execute(&self, ctx: &mut ExecuteContext) -> impl Future<Output = ExecuteResult> + Send {
//!         async move { ExecuteResult::ok(ctx.config().clone()) }
//!     }
//! }
//!
//! mpe_plugin_main!(MyPlugin);
//! ```
//!
//! `mpe_plugin_main!` generates `fn main`, which runs the async event loop:
//! framed requests/notifications from stdin, framed responses to stdout.
//! The plugin process is hosted by `flow-engine-plugin` (host side).

pub mod protocol;

#[cfg(feature = "runtime")]
pub mod context;
#[cfg(feature = "runtime")]
pub mod macros;
#[cfg(feature = "runtime")]
pub mod pool;
#[cfg(feature = "runtime")]
pub mod prelude;
#[cfg(feature = "runtime")]
pub mod runtime;
#[cfg(feature = "runtime")]
pub mod types;

#[cfg(feature = "runtime")]
use crate::runtime::Plugin;

/// The plugin's effective UI language as a BCP-47 tag (e.g. `en-US`).
///
/// Read from the `MPE_LOCALE` environment variable, which the host injects
/// at spawn: the host's current language when it matches the plugin manifest's
/// `locales`, otherwise the manifest's `default_locale`. `None` when the
/// plugin declared neither (it keeps its hard-coded default).
///
/// The value is fixed for the process lifetime — restarting or reloading the
/// plugin is required for a language change to take effect.
#[cfg(feature = "runtime")]
pub fn locale() -> Option<String> {
    std::env::var(protocol::LOCALE_ENV).ok()
}

/// Builds a multi-threaded tokio runtime and runs the plugin event loop,
/// returning the process exit code (`0` = clean shutdown). Invoked by
/// [`mpe_plugin_main!`]; hidden from the public API surface. The plugin
/// type must implement [`Plugin`] and `Default`.
#[cfg(feature = "runtime")]
#[doc(hidden)]
pub fn __plugin_main<P: Plugin + Default>() -> i32 {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("mpe-plugin-sdk: failed to build tokio runtime: {err}");
            return 1;
        }
    };
    match runtime.block_on(runtime::run(P::default())) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("mpe-plugin-sdk: runtime error: {err}");
            1
        }
    }
}

/// Builds a multi-threaded tokio runtime and runs the datasource plugin
/// event loop, returning the process exit code (`0` = clean shutdown).
/// Invoked by [`datasource_main!`]; hidden from the public API surface.
/// The plugin type must implement [`runtime::datasource::DatasourcePlugin`]
/// and `Default`.
#[cfg(feature = "runtime")]
#[doc(hidden)]
pub fn __datasource_main<P: runtime::datasource::DatasourcePlugin + Default>() -> i32 {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("mpe-plugin-sdk: failed to build tokio runtime: {err}");
            return 1;
        }
    };
    match runtime.block_on(runtime::datasource::run_datasource(P::default())) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("mpe-plugin-sdk: runtime error: {err}");
            1
        }
    }
}
