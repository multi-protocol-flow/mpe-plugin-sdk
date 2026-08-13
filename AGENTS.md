# mpe-plugin-sdk

Public repo for the MPE plugin wire protocol + Rust plugin SDK (single crate
`mpe-plugin-sdk`). Plugin authors link against it; the MPE host consumes the
wire types with `default-features = false`.

## Layout

```
src/
├── lib.rs          # crate root: `protocol` module + feature-gated SDK layer
├── protocol/       # wire protocol (host-agnostic; serde only)
│   ├── describe.rs # NodeDescription / PortDescription / FrontendDescription
│   ├── manifest.rs # PluginManifest / PluginEntry / PluginCapabilities
│   ├── request.rs  # JSON-RPC 2.0 request/notification/response/error types
│   ├── ui.rs       # uiCall RPC types
│   └── mod.rs      # module root: framing constants (MAX_LINE_BYTES, …)
├── context.rs      # ExecuteContext (per-execution handle)
├── pool.rs         # ConnectionPool (keyed connection reuse)
├── prelude.rs      # recommended `use mpe_plugin_sdk::prelude::*;`
├── runtime.rs      # async JSON-RPC event loop over stdio
├── runtime/        # dispatch + line framing
├── types.rs        # ExecuteResult + re-exported wire describe types
└── bin/
    └── demo_plugin.rs  # sample plugin (mpe_demo_plugin binary)
tests/roundtrip.rs  # integration test driving the demo plugin over stdio
docs/               # plugin authoring guide (EN + zh-CN) + wire protocol spec
scripts/release-tag.sh  # version bump + tag (also run by release.yml)
.github/workflows/  # CI + tag-on-merge release
```

## Commands

```bash
cargo build                      # default features (runtime SDK + demo bin)
cargo build --no-default-features  # wire protocol types only (host view)
cargo test                       # unit + roundtrip integration tests
cargo clippy --all-targets
cargo fmt --check
```

## Release flow

Every merge to `main` publishes a new tag + GitHub Release (see
`.github/workflows/release.yml`). The release script bumps the patch version
when the current `Cargo.toml` version already has a tag; a version bumped in a
PR (e.g. `0.2.0`) is tagged as-is. Consumers update their tag pin to consume
new releases; see `README.md` for the versioning contract and
`min_host_version` guidance.
