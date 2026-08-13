# mpe-plugin-sdk

面向 **MPE 插件**开发的 Rust SDK 与共享 wire 协议 —— 插件是边车进程，为
[MPE](https://github.com/multi-protocol-flow/multi-protocol-flow-executor)
流程引擎添加新的节点类型。

单 crate、两层结构：

- **`mpe_plugin_sdk::protocol`** —— 共享 wire 契约：JSON-RPC 2.0 子集
  （请求、通知、响应、错误）、插件清单 schema（`plugin.json`）、describe
  握手类型（`NodeDescription` / `PortDescription` /
  `FrontendDescription`）与 stdio 帧常量。宿主以 `default-features = false`
  编译该模块，因此宿主与插件之间的 wire 契约永远不会漂移。
- **SDK**（`prelude`、`runtime`、`context`、`pool`、`types`、宏）——
  stdio 事件循环、按请求生成任务（spawn-per-request）的流水线、
  `mpe_plugin_main!` 入口宏、`ExecuteContext`、`ExecuteResult` 与连接池。
  插件作者使用默认特性链接本 crate。

## 快速开始

用 **tag 固定**方式添加依赖：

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

然后在构建出的二进制旁放一个 `plugin.json` 清单，把目录放入宿主插件目录
即可 —— 完整清单、wire 契约、图标/颜色约定与端到端检查见
[开发指南](docs/plugin-guide.zh-CN.md)（英文版：[Author Guide](docs/plugin-guide.md)）。

## 针对本地 checkout 开发

开发 SDK 本身时，可用 `[patch]` 让消费者指向本地 checkout（覆盖任何使用
该 git 依赖的工作区）：

```toml
[patch."https://github.com/multi-protocol-flow/mpe-plugin-sdk.git"]
mpe-plugin-sdk = { path = "../mpe-plugin-sdk" }
```

## 版本与发布流程

- 每次合并到 `main` 都会发布**新 tag + GitHub Release**
  （`.github/workflows/release.yml`）：当前 `Cargo.toml` 版本已被打 tag 时
  脚本自动 bump patch 版本，否则按原版本打 tag（维护者可在 PR 中手动
  bump 版本）。
- **消费者按 tag 固定**（`tag = "v0.x.y"`），并在发布新版本后更新 pin ——
  tag 不可变，构建可复现。
- 插件应在 `plugin.json` 中声明 `min_host_version`，以对早于其依赖的
  wire 特性的宿主做门槛；宿主会跳过不满足门槛的插件。

## 仓库结构

```
src/
├── lib.rs          # crate 根：`protocol` 模块 + feature 门控的 SDK 层
├── protocol/       # wire 协议（宿主无关；仅 serde）
├── context.rs      # ExecuteContext
├── pool.rs         # ConnectionPool
├── prelude.rs      # 推荐 prelude
├── runtime.rs      # stdio 上的 async JSON-RPC 事件循环
├── types.rs        # ExecuteResult + 再导出的 wire describe 类型
└── bin/demo_plugin.rs  # 示例插件（mpe_demo_plugin 二进制）
tests/roundtrip.rs  # 驱动 demo 插件 over stdio 的集成测试
docs/               # 开发指南（中英双版）+ wire 协议规范
```

## 构建与测试

```bash
cargo build                        # 默认特性（runtime SDK + demo 二进制）
cargo build --no-default-features  # 仅 wire 协议类型（宿主视角）
cargo test                         # 单元 + roundtrip 集成测试
cargo clippy --all-targets
cargo fmt --check
```

需要 Rust 1.82.0+。`runtime` 特性（默认）引入 `tokio`；宿主以不带该特性的
方式消费本 crate。

## 许可证

与 MPE 宿主仓库相同。
