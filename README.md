# mpe-plugin-sdk

Rust SDK + shared wire protocol for building **MPE plugins** — sidecar
processes that add new node types to the [MPE](https://github.com/multi-protocol-flow/multi-protocol-flow-executor)
flow engine.

One crate, two layers:

- **`mpe_plugin_sdk::protocol`** — the shared wire contract: JSON-RPC 2.0
  subset (requests, notifications, responses, errors), the plugin manifest
  schema (`plugin.json`), the describe handshake types
  (`NodeDescription` / `PortDescription` / `FrontendDescription`), and the
  stdio framing constants. The host compiles against this module with
  `default-features = false`, so the wire contract can never drift between
  host and plugins.
- **the SDK** (`prelude`, `runtime`, `context`, `pool`, `types`, macros) —
  the event loop over stdio, spawn-per-request pipelining, the
  `mpe_plugin_main!` entry-point macro, `ExecuteContext`, `ExecuteResult`,
  and the connection pool. Plugin authors link against the crate with
  default features.

## Quick start

Add the dependency with a **tag pin**:

```toml
[dependencies]
mpe-plugin-sdk = { git = "https://github.com/multi-protocol-flow/mpe-plugin-sdk.git", tag = "v0.1.0" }
```

```rust
use std::future::Future;
use mpe_plugin_sdk::prelude::*;

#[derive(Default)]
struct MyPlugin;

impl Plugin for MyPlugin {
    fn describe(&self) -> Vec<NodeDescription> {
        vec![NodeDescription::new("vendor:my-node", "My Node")]
    }
    fn execute(&self, ctx: &mut ExecuteContext) -> impl Future<Output = ExecuteResult> + Send {
        async move { ExecuteResult::ok(ctx.config().clone()) }
    }
}

mpe_plugin_main!(MyPlugin);
```

Then add a `plugin.json` manifest next to the built binary and drop the
directory into the host's plugins dir — see the [Author Guide](docs/plugin-guide.md)
for the full manifest, wire contract, icon/color conventions, and an
end-to-end check. Chinese: [开发指南](docs/plugin-guide.zh-CN.md).

## Local development against a checkout

While developing the SDK itself, point consumers at a local checkout with
`[patch]` (overrides the git dependency for any workspace that uses it):

```toml
[patch."https://github.com/multi-protocol-flow/mpe-plugin-sdk.git"]
mpe-plugin-sdk = { path = "../mpe-plugin-sdk" }
```

## Versioning and release flow

- Every merge to `main` publishes a **new tag + GitHub Release**
  (`.github/workflows/release.yml`): the release script bumps the patch
  version when the current `Cargo.toml` version is already tagged, otherwise
  tags the version as-is (maintainers may bump the version in a PR).
- **Consumers pin by tag** (`tag = "v0.x.y"`) and update the pin to consume
  new releases — a tag is immutable, so builds are reproducible.
- Plugins should declare `min_host_version` in `plugin.json` to gate against
  hosts that predate the wire features they use; the host skips plugins whose
  gate is not satisfied.

## Repository layout

```
src/
├── lib.rs          # crate root: `protocol` module + feature-gated SDK layer
├── protocol/       # wire protocol (host-agnostic; serde only)
├── context.rs      # ExecuteContext
├── pool.rs         # ConnectionPool
├── prelude.rs      # recommended prelude
├── runtime.rs      # async JSON-RPC event loop over stdio
├── types.rs        # ExecuteResult + re-exported wire describe types
└── bin/demo_plugin.rs  # sample plugin (mpe_demo_plugin binary)
tests/roundtrip.rs  # integration test driving the demo plugin over stdio
docs/               # author guide (EN + zh-CN) + wire protocol spec
```

## Building and testing

```bash
cargo build                        # default features (runtime SDK + demo bin)
cargo build --no-default-features  # wire protocol types only (host view)
cargo test                         # unit + roundtrip integration tests
cargo clippy --all-targets
cargo fmt --check
```

Requires Rust 1.82.0+. The `runtime` feature (default) pulls `tokio`; the
host consumes the crate without it.

## License

Same terms as the MPE host repository.
