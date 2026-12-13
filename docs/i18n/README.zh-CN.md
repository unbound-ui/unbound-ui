<div align="center">

# Unbound UI

**高性能、GPU 驱动的 Rust 桌面 UI 与无限画布框架。**

*核心设计原则：把每一帧的成本压到与场景规模无关。*

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](../../LICENSE-MIT)
[![Rust](https://img.shields.io/badge/rust-1.85%2B%20(Edition%202024)-orange.svg)](../../Cargo.toml)
[![Vulkan](https://img.shields.io/badge/Vulkan-1.3-red.svg)](../architecture/README.md)
[![Widgets](https://img.shields.io/badge/widgets-232%20implemented-brightgreen.svg)](../winui3-control-inventory.md)
[![Gate](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml/badge.svg)](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml)

[English](../../README.md) · **简体中文** · [繁體中文](./README.zh-TW.md) · [日本語](./README.ja.md) · [한국어](./README.ko.md) · [Español](./README.es.md) · [Deutsch](./README.de.md) · [Français](./README.fr.md)

</div>

> **当前状态（`v0.1.0`）**：Unbound UI 处于活跃演进阶段，尚未在 crates.io 发布稳定版本，API 可能随提交持续迭代。

## 项目简介

Unbound UI 将**声明式 UI 的开发直觉**与**原生 Vulkan 1.3 GPU 渲染管线的确定性性能**结合在一起：静止时 0-FPS 零空转功耗、交互时微秒级响应，原生深度集成 Windows 10/11 Fluent 体验，同时提供无限画布与亚毫秒级无头自动化验证能力。

## 核心特性

- **全链路 GPU 驱动渲染管线**：基于 Vulkan 1.3 计算着色器实现视口粗筛、64 位基数排序与间接绘制（MDI），核心热路径零每帧堆分配，支持静止零功耗调度、声明式动画保活与零布局局部重绘。
- **面向数据设计（DOD）**：基于 `SlotMap` 扁平保留模式拓扑树与侵入式链表，结合 Taffy Flexbox/Grid/Block 布局与增量边界重排隔离。
- **232 款标准与高阶组件**：
  - **110 款 WinUI 3 官方基准对齐控件**（100% 基准路线图覆盖，配套真机 1:1 像素差分工具链）。
  - **72 款社区生态扩展控件**（涵盖 Windows Community Toolkit 控件与完整 Windows 11 设置页设计体系）。
  - **50 款 Unbound 自有工作台控件**（节点图、时间轴、ANSI 终端、代码/数据表格、虚拟瀑布流/网格、IDE 停靠工作区）。
- **Windows 10/11 原生集成与跨平台支持**：无边框 DWM Acrylic/Mica/Tabbed 背景材质与内置自绘标题栏、Snap Layouts 贴靠菜单（`HTMAXBUTTON`）、圆角阴影、IME 预编辑流、原生文件对话框、富剪贴板、跨窗口拖拽、WebView2 嵌入与 Vulkan `DeviceLost` 自愈；同时支持 Linux 桌面与 Mesa Lavapipe 无头渲染。
- **解析矢量、文本与零版权风险图标体系**：`cosmic-text` 双级排版缓存与 GPU MTSDF 字形渲染、解析 SDF 二/三次贝塞尔曲线与圆弧描边原语，以及三层图标体系（`unbound-icons`：MIT Fluent UI System Icons + 运行时 DirectWrite `Segoe Fluent Icons` + Windows Shell 系统图标，非 Windows 平台自动确定性回退）。
- **无限画布与节点图引擎**：松散线性四叉树空间索引、分块相对坐标、临界阻尼物理弹簧动效、浮层智能避让与空闲自动隐藏、事务化撤销/重做。
- **内置 DevTools、热重载与无头自检**：内置零拷贝 GPU 显存（VRAM）检视器与 DevTools、宿主/客体插件热重载、MCP 协议集成，以及脱离窗口/GPU 即可完成排版与几何体检的纯内存无头闭环。

## 极简上手

外部桌面应用直接依赖顶层 Facade crate `unbound-ui`，实现 `UnboundApp` trait 并调用 `run_app` 即可运行。`AppConfig::default()` 默认启用无边框自绘标题栏、跟随系统主题与 Mica 云母材质（完整源码见 [`crates/unbound-ui/examples/hello_window.rs`](../../crates/unbound-ui/examples/hello_window.rs)）：

```rust
use unbound_ui::{AppConfig, AppContext, Rect, Token, UiCanvas, UnboundApp, Vec2, run_app};

struct HelloApp {
    clicks: u32,
}

impl UnboundApp for HelloApp {
    fn title(&self) -> &str {
        "Hello Unbound UI"
    }

    fn draw(&mut self, ctx: &AppContext, canvas: &mut UiCanvas<'_>) {
        let content = ctx.content_rect();
        if !ctx.is_backdrop_active() {
            canvas.rect(content, 0.0, Token::SURFACE);
        }

        let card = Rect::new(24.0, content.origin.y + 24.0, 400.0, 124.0);
        canvas.outlined(card, 8.0, Token::SURFACE_RAISED, Token::OUTLINE, 1.0);
        canvas.text(
            Vec2::new(card.origin.x + 16.0, card.origin.y + 20.0),
            "Unbound UI Default Stack Ready",
            18.0,
            Token::TEXT_PRIMARY,
        );
        canvas.text(
            Vec2::new(card.origin.x + 16.0, card.origin.y + 56.0),
            &format!("Clicks: {} (click card to toggle theme)", self.clicks),
            14.0,
            Token::TEXT_SECONDARY,
        );
    }

    fn on_click(&mut self, ctx: &mut AppContext, x: f32, y: f32) {
        let content = ctx.content_rect();
        if (24.0..=424.0).contains(&x)
            && (content.origin.y + 24.0..=content.origin.y + 148.0).contains(&y)
        {
            self.clicks += 1;
            ctx.toggle_theme();
        }
    }
}

fn main() {
    let config = AppConfig {
        title: String::from("Hello Unbound UI"),
        ..AppConfig::default()
    };
    if let Err(err) = run_app(config, HelloApp { clicks: 0 }) {
        eprintln!("error: {err}");
    }
}
```

## 运行展台、压测与测试

### 环境要求

- **Rust**：`1.85+`（Edition 2024）
- **GPU**：支持 Vulkan `1.3` 的驱动（无 Vulkan 设备时 GPU 集成测试会自动跳过）
- **任务入口**：推荐使用 [`just`](https://github.com/casey/just)（内置跨工作树编译排队与防卡顿调度）

```bash
# 启动交互式组件展台
just showcase

# 运行全链路演示与 KPI 验收计量报告
just gallery -- --kpi

# 运行 4K UHD 压测演示
just gallery -- --kpi --4k

# 运行 10 大渐进式标杆示例 (01 ~ 10)
just example 01_hello_counter
just example 10_win11_native_desktop_shell

# 运行所有示例的无头自检套件
just test-examples

# 运行全工作区单元测试与 GPU 集成测试
just test
```

临时执行原生 Cargo 命令时，统一通过排队入口转交：

```bash
just q-run cargo run -p showcase
just q-run cargo run -p gallery -- --kpi
just q-run cargo nextest run --workspace
just q-bench <command>
```

## 工作区架构（31 Crates + 2 Apps）

| 分层 | Crates | 核心职责 |
| --- | --- | --- |
| **Facade 与应用运行时** | `unbound-ui`、`unbound-app`、`unbound-platform`、`unbound-workspace`、`unbound-webview`、`unbound-updater` | 统一应用入口（`UnboundApp`）、Win32/Linux 窗口集成、停靠工作区、WebView2 宿主与自更新支持 |
| **渲染与图形管线** | `unbound-gpu`、`unbound-backdrop`、`unbound-vector`、`unbound-text`、`unbound-icons`、`unbound-asset` | Vulkan 1.3 GPU 管线、Acrylic/Mica/毛玻璃合成、解析 SDF 矢量、`cosmic-text` MTSDF 文本、三层 Fluent 图标、异步资产流送 |
| **核心引擎与交互** | `unbound-math`、`unbound-world`、`unbound-layout`、`unbound-input`、`unbound-anim`、`unbound-a11y`、`unbound-theme` | 数学原语、`SlotMap` 保留世界、Taffy 布局、空间拾取与事件路由、物理弹簧动效、AccessKit 无障碍、语义主题令牌 |
| **组件与无限画布** | `unbound-widgets`、`unbound-settings`、`unbound-canvas`、`unbound-graph` | 232 款标准/社区/自有组件、Win11 设置页设计体系、无限画布四叉树索引与事务化节点图 |
| **DevTools、热重载与 QA** | `unbound-devtools`、`unbound-headless`、`unbound-agent`、`unbound-mcp`、`unbound-host`、`app-guest`、`unbound-abi`、`unbound-kpi` | 应用内 DevTools 与 VRAM 显存检视器、无头几何验证、Agent/MCP 接口、插件 ABI 与热重载、KPI 遥测 |
| **官方应用与工具** | `apps/showcase`、`apps/gallery`、`tools/uipi-probe` | 交互式组件展台、4K KPI 压测演示程序、Windows UIPI 诊断工具 |

## 生态项目

[`unbound-ui`](https://github.com/unbound-ui) 组织下的其他开源项目：

- [**unbound-3d**](https://github.com/unbound-ui/unbound-3d) — 面向 Unbound UI 生态的跨平台 Rust + Vulkan 1.3 PBR 3D 渲染引擎与 3D UI 控件工作区。
- [**unbound-installer**](https://github.com/unbound-ui/unbound-installer) — 基于 Unbound UI 构建的声明式、双模式（Win11 Fluent 图形向导 + 静默 CLI）自包含 Windows 安装框架。

## 技术文档

- **架构主索引**：[`docs/architecture/README.md`](../architecture/README.md) — 三层架构总览、帧生命周期、性能模型与各子系统专题
- **组件与 WinUI 3 对齐清单**：[`docs/winui3-control-inventory.md`](../winui3-control-inventory.md) — 232 款已实现组件全量统计与真机对照覆盖情况
- **图标色彩与分层指南**：[`docs/icon-style-guide.md`](../icon-style-guide.md) — 单色、双色与彩色图标使用规范
- **状态持久化指南**：[`docs/persistence-guide.md`](../persistence-guide.md) — 滚动区域与控件状态持久化契约
- **领域术语表与 ADR**：[`GLOSSARY.md`](../../GLOSSARY.md) 与 [`docs/adr/`](../adr/)（107 份架构决策记录）
- **贡献指南**：[`CONTRIBUTING.md`](../../CONTRIBUTING.md)
- **第三方许可声明**：[`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md)

## 开源许可

本项目采用以下任一协议进行双许可授权：

- **MIT License**（见 [`LICENSE-MIT`](../../LICENSE-MIT) 或 <https://opensource.org/licenses/MIT>）
- **Apache License, Version 2.0**（见 [`LICENSE-APACHE`](../../LICENSE-APACHE) 或 <https://www.apache.org/licenses/LICENSE-2.0>）

你可以任选其一遵守。

除非另有明确声明，任何有意提交以纳入本仓库的贡献（按 Apache-2.0 协议定义）均按上述方式双许可授权，不附带额外条款或条件。
