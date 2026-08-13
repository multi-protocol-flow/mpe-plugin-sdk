# MPE 插件 SDK — 开发指南

> **状态：** 规范（normative）。本指南介绍如何为 MPE 宿主编写插件：Rust SDK
> （一等公民）、Python 与 Node 模板（轻量）、`plugin.json` 清单与 wire 协议。
> 传输层规范见 `docs/plugin-protocol.md`；宿主整体架构见宿主仓库的
> `docs/plugin-architecture.md`。

## 1. 插件如何工作（30 秒）

插件是一个**边车进程（sidecar process）**，通过 stdin / stdout 讲
JSON-RPC 2.0，每行一个 JSON 值（LF 分隔，兼容 CRLF）。宿主
（`flow-engine-plugin`）启动该进程，执行 `describe` 握手以了解其提供的节点
类型，并将这些类型注册进共享的 `NodeRegistry` —— 因此插件节点对流程、执行器
与报告而言，与内置节点完全一样。

插件可以用任何语言编写；宿主只要求：

- stdio 为**二进制模式**（不做换行转换），
- **UTF-8** 载荷（宿主会为解释型插件注入 `PYTHONUTF8=1` /
  `PYTHONIOENCODING=utf-8`），
- 帧格式：每行一个 JSON 值，以 `\n` 结尾（容忍 `\n` 前的尾随 `\r`），
- 支持流水线（pipelining）：上一条请求仍在执行时读取下一条请求，按
  匹配的 `id` 返回响应。

## 2. 安装

插件是宿主插件目录下的一个**子目录**：

- 默认：`get_data_dir()/plugins`（Windows 为
  `%APPDATA%/multi-protocol-flow-executor/plugins`）。
- 覆盖：`MPE_PLUGIN_DIR` 环境变量。
- 每个子目录一个插件；每个子目录需要一个 `plugin.json` 清单。宿主在启动时
  同步扫描，对每个合法插件执行 describe，并**跳过（绝不因）**非法清单而
  崩溃。
- 连续 3 次 describe 失败的插件会被**隔离（quarantined）**至宿主生命周期
  结束（警告并跳过，绝不让宿主卡死）。

```
plugins/
└── myplugin/
    ├── plugin.json      # 必需
    ├── plugin.py        # 你的实现（任意语言）
    └── frontend/        # P1 占位 — P0 无 iframe
```

## 3. 清单（`plugin.json`）

```json
{
  "name": "myplugin",
  "version": "1.0.0",
  "description": "Adds two numbers",
  "min_host_version": "0.1.0",
  "entry": {
    "command": "python",
    "args": ["plugin.py"]
  },
  "env": { "MY_PLUGIN_MODE": "prod" },
  "permissions": [],
  "capabilities": { "streaming": false },
  "locales": ["zh-CN", "en-US"],
  "default_locale": "en-US"
}
```

| 字段 | 含义 |
|-------|---------|
| `name` | 唯一插件名（约定：目录名）。 |
| `version` | 语义化版本。 |
| `min_host_version` | 可选宿主版本门槛（不兼容 → 跳过）。 |
| `entry` | **命令 + 参数** —— 解释型插件是一等公民（`"python"` + `["plugin.py"]`）。参数相对宿主进程工作目录解析；宿主 cwd 未知时建议用绝对路径。 |
| `env` | 启动时注入的额外环境变量（宿主 UTF-8 环境始终在最上层）。 |
| `permissions` | 保留字段；P0 忽略。 |
| `capabilities.streaming` | `true` → 进程常驻（绝不空闲回收）；`false` → 按需启动 + 60 秒空闲回收。 |
| `capabilities.single_node` | 节点级（每个 `NodeDescription`）：`true` → 该节点可通过宿主单节点路径（`execute_single_node` / `mpe run node`）独立运行，用于连通性验证。连接类节点（如 `redis:connect`）应声明它。宿主的门禁读取该能力而非硬编码白名单，第三方连接节点无需宿主改代码。 |
| `locales` | **插件支持的 UI 语言**（BCP-47 标签，如 `["en-US"]`、`["zh-CN", "en-US"]`）。空/缺省 = 插件不参与语言注入。见下文[插件语言](#插件语言)。 |
| `default_locale` | 宿主当前语言不在 `locales` 时使用的**回退语言**。`None` = 插件回退到自身硬编码默认值。 |

## 4. Wire 协议（摘要）

完整规范：`docs/plugin-protocol.md`。共享 wire 类型位于
`mpe-plugin-sdk::protocol` —— 本 crate 的 `protocol` 模块；宿主以
`default-features = false` 编译同一 crate，因此契约不会漂移。

### 4.1 `describe` 握手

宿主在启动后立即对每个插件发送一次
`{"method":"describe","params":{}}`。接受两种响应形态：

1. **对象形态**（规范）：插件回显其清单及其节点描述：

```json
{
  "plugin": { "name": "myplugin", "version": "1.0.0",
              "entry": {"command": "python", "args": ["plugin.py"]},
              "capabilities": {"streaming": false} },
  "nodes": [
    { "type_id": "myplugin:add", "display_name": "Add",
      "category": "demo",
      "ports": [{"id": "in", "label": "In", "kind": "in"},
                {"id": "out", "label": "Out", "kind": "out"}],
      "default_config": {"a": 0, "b": 0},
      "config_schema": {"type": "object"},
      "frontend": {"type": "inline", "content": "<p>add</p>"},
      "capabilities": {"streaming": false} }
  ]
}
```

2. **数组形态**（SDK 旧版）：裸 JSON 数组，仅含节点描述、无清单回显 ——
   宿主回退到磁盘上的清单（两种都能加载）。

节点字段说明：

- `type_id` 必须唯一，建议带命名空间（`vendor:name`）。**内置宿主 id 保留**
  —— 与内置节点冲突会被拒绝并告警；插件间冲突先到先得。
- `ports` 默认为空；`kind` 为 `"in"`（左）或 `"out"`（右）。
- `frontend`：P0 仅支持 `{"type":"inline"}`；其他类型告警后丢弃（绝不
  崩溃）。P0 无 iframe。
- 每个节点的 `capabilities.streaming` 语义与清单一致。

### 4.2 `execute`

请求参数：

```json
{
  "config": { "a": 2, "b": 3 },
  "providers": {},
  "referenced_variables": ["initial_variables.host"],
  "execution_id": "exec-2f8a1c9e-9b3d-4e6f-8a1c-5d7e9f0a2b3c",
  "node_instance_id": "node-uuid"
}
```

- `config` 是**宿主完成变量解析后**的节点配置 —— 插件永远拿到最终值，
  绝无 `{{...}}` 占位符。
- `providers` 携带可 JSON 序列化的 provider（类型化协议 provider 无法
  编码；P1）。
- `execution_id` / `node_instance_id` 用于关联日志与事件；每条 `log` 风格
  通知都应回显它们。
- `execution_id` 是**每次执行的实例 id** —— 每次流程运行生成一个全新的
  `Uuid::new_v4()`，不是流程的稳定 uuid。插件必须把它当作不透明状态键
  （例如常驻进程内按运行分组的资源）使用，绝不能假设它等于 `flow.uuid`。
  宿主每次 `execute_flow` 调用生成一次，因此**同一次运行中的所有节点共享
  同一个 `execution_id`**（connect/find/close 可据此键控每次运行的连接池），
  而不同运行 —— 重复执行、压测虚拟用户、数据集行 —— 各得一个独立值。

响应结果：

```json
{
  "success": true,
  "next_ports": ["out"],
  "output_data": { "sum": 5 },
  "errors": [{ "code": "E_X", "message": "..." }],
  "report_data": { "plugin_name": "myplugin", "metric": 42 },
  "variable_updates": { "last_sum": 5 },
  "provider_updates": {}
}
```

- `success: false` 按节点的 `on_error` 策略路由。
- `next_ports` 是**端口 id**，由宿主包装层通过流程连线解析。
- `report_data`（≤ 1 MiB）作为节点报告的 `plugin_data` 呈现。
- **`variable_updates` 的键必须是扁平顶层变量名 —— 不能带点**（A10 契约
  锁定）。带点的键会被宿主告警并跳过；插件绝不应依赖它。
- `provider_updates` 按 JSON 值吸收；类型化 provider 为 P1。

### 4.3 `validate`、`cancel`、`flowEnded`、`shutdown`

- `validate`（请求）：以**成功结果**（而非 JSON-RPC 错误）返回
  `{"valid": true}` 或 `{"valid": false, "message": "..."}`。
- `cancel`（通知，`params: {"id": <request_id>}`）：P0 尽力而为钩子；
  空操作也可接受。
- `flowEnded`（通知，`params: {"execution_id": <id>}`）：宿主侧按执行
  释放资源的钩子（见 `docs/plugin-protocol.md` §2.1）。实现
  `Plugin::flow_ended(&self, _execution_id: &str)`（SDK 默认为空操作）来
  释放按运行分组的状态（如数据库连接池）；该值与本次运行每次 `execute` 的
  `execution_id` 一致。旧插件通过未知通知路径静默忽略。
- `shutdown`：宿主可发送请求（回答 `null` 后退出）或通知（直接退出）。
  shutdown 之后的干净 EOF 是干净退出；仍有未决请求时 EOF 视为崩溃。
- 未知方法 → JSON-RPC 错误 `-32601`。畸形帧 → 跳过 + stderr 日志，绝不
  退出。

### 4.4 图标与颜色

插件节点在宿主画布中渲染时带图标徽章和强调色。在 `describe()` 中声明两者
可获得更精致的 UI。它们是节点描述上的可选字段（不在清单中）。

```rust
use mpe_plugin_sdk::prelude::*;

fn demo_node() -> NodeDescription {
    let mut node = NodeDescription::new("demo:connect", "Demo Connect");
    node.icon = Some("database".to_string());
    node.color = Some("#10b981".to_string()); // emerald
    node
}
```

`NodeDescription::new(type_id, display_name)` 使两字段缺省；如上在构造后
赋值即可。仓库内示例插件（`src/bin/demo_plugin.rs`）是参考实现。

#### 支持的图标字符串

`icon` 是 kebab-case 字符串标识符，不是原始 SVG 或图片 URL。宿主前端按固定
白名单解析。白名单外的图标回退为通用图标，请从下表选取：

| 分组 | 图标字符串 |
|-------|--------------|
| 通用 / 动作 | `play`, `circle-play`, `check`, `check-circle`, `x`, `x-circle`, `plus`, `copy`, `undo`, `search`, `eye`, `eye-off`, `download`, `settings`, `timer`, `message-square`, `arrow-down-to-line`, `refresh-cw`, `rotate-ccw`, `command` |
| 网络 / 传输 | `globe`, `wifi`, `send`, `plug`, `unplug`, `cable`, `phone-outgoing`, `phone-off`, `radio-tower`, `shuffle`, `network`, `server` |
| 数据库 / 存储 | `database`, `hash`, `key`, `box` |
| 文件 / 代码 | `git-branch`, `code`, `file-search`, `file-text`, `file-code`, `braces`, `wrench`, `terminal` |
| UI / 其他 | `mail`, `layers`, `ear`, `trash`, `trash-2`, `list`, `link`, `inbox`, `folder-plus`, `puzzle`, `plugin` |

未知字符串渲染为与省略 `icon` 时相同的通用图标，不报错 —— **但 Rust SDK
会在 `describe` 时对白名单外的图标在 stderr 告警**（`src/types.rs` 中的
`CANONICAL_ICON_NAMES`，与宿主 `src/lib/nodeIcons.ts` 对应），因此拼错或
不支持的图标会在插件启动时被发现，而不是在宿主 UI 中静默显示回退图标。新增
图标时请保持两个列表同步。

#### 颜色

`color` 接受任意 `#rrggbb` 十六进制值，例如 `#10b981`。每个插件选一个强调色，
最好与协议品牌一致，并在所有节点上复用，保持色板连贯。

#### 缺省时的默认值

| 字段 | 默认 | 渲染 |
|-------|---------|-------------|
| `icon` | `"plugin"` | 通用 Puzzle 图标 |
| `color` | `"#64748b"` | 石板灰 |

## 5. Rust SDK（一等公民）

Crate：`mpe-plugin-sdk`（单 crate —— 共享 wire 协议（`protocol` 模块）加
SDK 运行时；仅依赖 `serde`、`serde_json`，以及 runtime feature 下的
`tokio`；**不含宿主类型**）。SDK 负责事件循环、帧、stdout 单写入任务与
按请求生成任务（spawn-per-request）的流水线；作者只需编写纯处理器。

```rust
use std::future::Future;
use mpe_plugin_sdk::prelude::*;

#[derive(Default)]
struct AddPlugin;

impl Plugin for AddPlugin {
    fn describe(&self) -> Vec<NodeDescription> {
        vec![NodeDescription::new("myplugin:add", "Add")]
    }

    // 运行时会对 execute future 做 spawn，因此 future 必须 Send；在 stable
    // 上 `async fn` 无法表达该约束。
    #[allow(clippy::manual_async_fn)]
    fn execute(&self, ctx: &mut ExecuteContext) -> impl Future<Output = ExecuteResult> + Send {
        async move {
            let a = ctx.config().get("a").and_then(serde_json::Value::as_f64).unwrap_or(0.0);
            let b = ctx.config().get("b").and_then(serde_json::Value::as_f64).unwrap_or(0.0);
            ctx.set_variable("last_sum", serde_json::json!(a + b)); // flat key (A10)
            ExecuteResult::ok(serde_json::json!({ "sum": a + b }))
        }
    }
}

mpe_plugin_main!(AddPlugin);
```

- `Plugin::execute` 使用 RPITIT（`-> impl Future + Send`），而非
  `async fn` —— 编译器无法在泛型运行时中证明 `async fn` 的 future 是
  `Send`。保留 `#[allow(clippy::manual_async_fn)]` 及注释。
- `ExecuteContext` 提供解析后的 `config()`、`providers()`、日志通道
  （`ctx.log(level, message)` —— 以带关联信息的通知发出）以及扁平键回写
  `set_variable`。
- `NodeDescription::new(type_id, display_name)` + 构建器式可选字段让最小
  插件保持简洁。
- 示例插件：`src/bin/demo_plugin.rs`（`mpe_demo_plugin` 二进制；在本仓库
  执行 `cargo build --bin mpe_demo_plugin` 构建）。
- 不依赖宿主即可自测：本仓库 `tests/roundtrip.rs` 会启动 demo 二进制并按
  JSON-RPC over stdio 通信；宿主一致性套件（`cargo test -p
  flow-engine-plugin --test conformance`）对构建出的二进制跑同一测试面 ——
  设置 `MPE_DEMO_PLUGIN_BIN` 环境变量指向构建好的 `mpe_demo_plugin` 路径
  即可启用 SDK 腿（未设置时该腿跳过并打日志）。

### 5.1 插件语言

插件的 UI 语言（标签、描述、错误消息）在**进程启动时固定**：宿主通过
`MPE_LOCALE` 环境变量注入一次，进程生命周期内不变。

解析（宿主侧，启动时）：

1. 宿主当前 UI 语言出现在插件 `locales` 中时使用它（例如宿主为 `zh-CN`，
   插件声明 `["zh-CN", "en-US"]` → `MPE_LOCALE=zh-CN`）；
2. 否则使用插件的 `default_locale`；
3. 两者都不声明的插件**不带** `MPE_LOCALE` 启动 —— 与 locale 之前的插件
   完全一样，保留自身硬编码默认值。

宿主语言切换**不影响**已加载插件；在下一次插件重启 / 重载（或应用重启）
时生效。宿主仅在插件声明 `locales` 时注入语言；未声明的插件完全不受影响。

Rust SDK 插件用 `locale()`（prelude 中）读取注入的语言：

```rust
use mpe_plugin_sdk::prelude::*;

let lang = locale().unwrap_or_else(|| "en-US".to_string());
let greeting = match lang.as_str() {
    "zh-CN" => "你好",
    _ => "Hello",
};
```

示例插件（`src/bin/demo_plugin.rs`）展示了语言感知字符串的写法：声明
`"locales": ["zh-CN", "en-US"], "default_locale": "en-US"`，并用一个小
`t(zh, en)` 辅助函数切换所有用户可见字符串。

## 6. Python 与 Node 模板（轻量）

宿主仓库在 `sdk-templates/` 中提供复制即改的模板（不属于本 SDK 仓库）：

- `sdk-templates/python/plugin.py` + `manifest.json` —— 一个节点类型
  `pyecho:add`（计算 `a` + `b`）。二进制 stdio、UTF-8（模板与宿主注入
  环境双重强制）、LF 帧 + CRLF 容忍、工作线程执行（流水线）、扁平
  `variable_updates`。
- `sdk-templates/node/plugin.js` + `manifest.json` —— 一个节点类型
  `nodedemo:echo`（回显解析后的配置）。二进制安全的手工缓冲帧、async
  execute 处理器（流水线、按 id 乱序返回）、CRLF 容忍。

手动冒烟：

```bash
echo '{"jsonrpc":"2.0","id":1,"method":"describe","params":{}}' |
  python sdk-templates/python/plugin.py
echo '{"jsonrpc":"2.0","id":2,"method":"execute","params":{"config":{"a":2,"b":3}}}' |
  node sdk-templates/node/plugin.js
```

宿主一致性套件会自动驱动两个模板
（`python_template_conformance`、`node_template_conformance`），解释器
不可用时跳过并打日志。

## 7. 已知限制（P0）

- `mpe run-node` 仍仅限内置节点；插件节点类型通过 `mpe run` 流程运行。
- 插件进程以**宿主的工作目录**启动；相对入口参数
  （`args: ["plugin.py"]`）相对它解析。
- 类型化 provider 无法跨 wire（P1）；`provider_updates` 仅为 JSON 值。
- 以 `windows_subsystem = "windows"` 编译的插件没有可用 stdio，无法使用
  本传输层。
- P1：iframe 前端、流式（`execute_stream`）、心跳、cancel RPC、市场、
  热重载。

## 8. 端到端检查

```bash
# 构建 SDK 示例插件（在本仓库内）
cargo build --bin mpe_demo_plugin

# 宿主侧一致性（echo mock + python + node + sdk；设置 MPE_DEMO_PLUGIN_BIN
# 以启用 SDK 腿）
MPE_DEMO_PLUGIN_BIN=/path/to/mpe_demo_plugin \
  cargo test -p flow-engine-plugin --test conformance

# 宿主 e2e：用 fixture 插件执行 mpe run
cargo test -p mpe-cli --test cli_tests

# 宿主流水线基准（echo mock + 真实 SDK 插件）
cargo bench -p flow-engine-plugin --bench pipelining
```
