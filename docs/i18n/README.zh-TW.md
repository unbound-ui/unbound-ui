<div align="center">

# Unbound UI

**高效能、GPU 驅動的 Rust 桌面 UI 與無限畫布框架。**

*核心設計原則：將每一幀的成本壓至與場景規模無關。*

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](../../LICENSE-MIT)
[![Rust](https://img.shields.io/badge/rust-1.85%2B%20(Edition%202024)-orange.svg)](../../Cargo.toml)
[![Vulkan](https://img.shields.io/badge/Vulkan-1.3-red.svg)](../architecture/README.md)
[![Widgets](https://img.shields.io/badge/widgets-232%20implemented-brightgreen.svg)](../winui3-control-inventory.md)
[![Gate](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml/badge.svg)](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml)

[English](../../README.md) · [简体中文](./README.zh-CN.md) · **繁體中文** · [日本語](./README.ja.md) · [한국어](./README.ko.md) · [Español](./README.es.md) · [Deutsch](./README.de.md) · [Français](./README.fr.md)

</div>

> **目前狀態（`v0.1.0`）**：Unbound UI 正處於活躍開發階段，尚未於 crates.io 發布穩定版本，API 可能隨提交持續演進。

## 專案簡介

Unbound UI 將**宣告式 UI 的開發直覺**與**原生 Vulkan 1.3 GPU 繪製管線的確定性效能**結合在一起：靜止時 0-FPS 零空轉功耗、互動時微秒級回應，原生深度整合 Windows 10/11 Fluent 體驗，同時提供無限畫布與次毫秒級無頭自動化驗證能力。

## 核心特色

- **全鏈路 GPU 驅動繪製管線**：基於 Vulkan 1.3 計算著色器實現視口粗篩、64 位元基數排序與間接繪製（MDI），核心熱路徑零每幀堆積配置，支援靜止零功耗排程、宣告式動畫保活與零排版局部重繪。
- **資料導向設計（DOD）**：基於 `SlotMap` 扁平保留模式拓撲樹與侵入式鏈結串列，結合 Taffy Flexbox/Grid/Block 排版與增量邊界重排隔離。
- **232 款標準與高階元件**：
  - **110 款 WinUI 3 官方基準對齊控制項**（100% 基準路線圖覆蓋，配套實機 1:1 像素差分工具鏈）。
  - **72 款社群生態擴充控制項**（涵蓋 Windows Community Toolkit 元件與完整 Windows 11 設定頁設計體系）。
  - **50 款 Unbound 自有工作台控制項**（節點圖、時間軸、ANSI 終端機、程式碼/資料表格、虛擬瀑布流/網格、IDE 停靠工作區）。
- **Windows 10/11 原生整合與跨平台支援**：無邊框 DWM Acrylic/Mica/Tabbed 背景材質與內建自繪標題列、Snap Layouts 貼齊選單（`HTMAXBUTTON`）、圓角陰影、IME 預編輯流、原生檔案對話框、富剪貼簿、跨視窗拖放、WebView2 嵌入與 Vulkan `DeviceLost` 自癒；同時支援 Linux 桌面與 Mesa Lavapipe 無頭繪製。
- **解析向量、文字與零版權風險圖示架構**：`cosmic-text` 雙層排版快取與 GPU MTSDF 字形繪製、解析 SDF 二/三次貝茲曲線與圓弧描邊原語，以及三層圖示系統（`unbound-icons`：MIT Fluent UI System Icons + 執行期 DirectWrite `Segoe Fluent Icons` + Windows Shell 系統圖示，非 Windows 平台自動確定性回退）。
- **無限畫布與節點圖引擎**：鬆散線性四元樹空間索引、分塊相對座標、臨界阻尼物理彈簧動效、浮層智慧避讓與閒置自動隱藏、交易式復原/重做。
- **內建 DevTools、熱重載與無頭自檢**：內建零拷貝 GPU 視訊記憶體（VRAM）檢視器與 DevTools、宿主/客體外掛熱重載、MCP 協定整合，以及脫離視窗/GPU 即可完成排版與幾何體檢的純記憶體無頭閉環。

## 極簡快速上手

外部桌面應用直接依賴頂層 Facade crate `unbound-ui`，實作 `UnboundApp` trait 並呼叫 `run_app` 即可執行。`AppConfig::default()` 預設啟用無邊框自繪標題列、跟隨系統主題與 Mica 雲母材質（完整原始碼見 [`crates/unbound-ui/examples/hello_window.rs`](../../crates/unbound-ui/examples/hello_window.rs)）：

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

## 執行展台、壓測與測試

### 環境需求

- **Rust**：`1.85+`（Edition 2024）
- **GPU**：支援 Vulkan `1.3` 的驅動程式（無 Vulkan 裝置時 GPU 整合測試會自動略過）
- **任務入口**：推薦使用 [`just`](https://github.com/casey/just)（內建跨工作樹編譯排隊與防卡頓排程）

```bash
# 啟動互動式元件展台
just showcase

# 執行全鏈路展示與 KPI 驗收計量報告
just gallery -- --kpi

# 執行 4K UHD 壓測展示
just gallery -- --kpi --4k

# 執行 10 大漸進式標竿範例 (01 ~ 10)
just example 01_hello_counter
just example 10_win11_native_desktop_shell

# 執行所有範例的無頭自檢套件
just test-examples

# 執行全工作區單元測試與 GPU 整合測試
just test
```

臨時執行原生 Cargo 指令時，統一透過排隊入口轉交：

```bash
just q-run cargo run -p showcase
just q-run cargo run -p gallery -- --kpi
just q-run cargo nextest run --workspace
just q-bench <command>
```

## 工作區架構（31 Crates + 2 Apps）

| 分層 | Crates | 核心職責 |
| --- | --- | --- |
| **Facade 與應用執行期** | `unbound-ui`、`unbound-app`、`unbound-platform`、`unbound-workspace`、`unbound-webview`、`unbound-updater` | 統一應用入口（`UnboundApp`）、Win32/Linux 視窗整合、停靠工作區、WebView2 宿主與自動更新支援 |
| **繪製與圖形管線** | `unbound-gpu`、`unbound-backdrop`、`unbound-vector`、`unbound-text`、`unbound-icons`、`unbound-asset` | Vulkan 1.3 GPU 管線、Acrylic/Mica/毛玻璃合成、解析 SDF 向量、`cosmic-text` MTSDF 文字、三層 Fluent 圖示、非同步資產串流 |
| **核心引擎與互動** | `unbound-math`、`unbound-world`、`unbound-layout`、`unbound-input`、`unbound-anim`、`unbound-a11y`、`unbound-theme` | 數學原語、`SlotMap` 保留世界、Taffy 排版、空間拾取與事件路由、物理彈簧動效、AccessKit 無障礙、語意主題權杖 |
| **元件與無限畫布** | `unbound-widgets`、`unbound-settings`、`unbound-canvas`、`unbound-graph` | 232 款標準/社群/自有元件、Win11 設定頁設計體系、無限畫布四元樹索引與交易式節點圖 |
| **DevTools、熱重載與 QA** | `unbound-devtools`、`unbound-headless`、`unbound-agent`、`unbound-mcp`、`unbound-host`、`app-guest`、`unbound-abi`、`unbound-kpi` | 應用內 DevTools 與 VRAM 顯存檢視器、無頭幾何驗證、Agent/MCP 介面、外掛 ABI 與熱重載、KPI 遙測 |
| **官方應用與工具** | `apps/showcase`、`apps/gallery`、`tools/uipi-probe` | 互動式元件展台、4K KPI 壓測展示程式、Windows UIPI 診斷工具 |

## 生態專案

[`unbound-ui`](https://github.com/unbound-ui) 組織下的其他開源專案：

- [**unbound-3d**](https://github.com/unbound-ui/unbound-3d) — 面向 Unbound UI 生態的跨平台 Rust + Vulkan 1.3 PBR 3D 繪製引擎與 3D UI 控制項工作區。
- [**unbound-installer**](https://github.com/unbound-ui/unbound-installer) — 基於 Unbound UI 建構的宣告式、雙模式（Win11 Fluent 圖形精靈 + 靜默 CLI）自包含 Windows 安裝框架。

## 技術文件

- **架構主索引**：[`docs/architecture/README.md`](../architecture/README.md) — 三層架構總覽、幀生命週期、效能模型與各子系統專題
- **元件與 WinUI 3 對齊清單**：[`docs/winui3-control-inventory.md`](../winui3-control-inventory.md) — 232 款已實作元件全量統計與實機對照覆蓋情況
- **圖示色彩與分層指南**：[`docs/icon-style-guide.md`](../icon-style-guide.md) — 單色、雙色與彩色圖示使用規範
- **狀態持久化指南**：[`docs/persistence-guide.md`](../persistence-guide.md) — 捲動區域與控制項狀態持久化契約
- **領域術語表與 ADR**：[`GLOSSARY.md`](../../GLOSSARY.md) 與 [`docs/adr/`](../adr/)（107 份架構決策紀錄）
- **貢獻指南**：[`CONTRIBUTING.md`](../../CONTRIBUTING.md)
- **第三方授權聲明**：[`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md)

## 開源授權

本專案採用以下任一授權條款進行雙重授權：

- **MIT License**（見 [`LICENSE-MIT`](../../LICENSE-MIT) 或 <https://opensource.org/licenses/MIT>）
- **Apache License, Version 2.0**（見 [`LICENSE-APACHE`](../../LICENSE-APACHE) 或 <https://www.apache.org/licenses/LICENSE-2.0>）

您可以任選其一遵守。

除非另有明確聲明，任何有意提交以納入本儲存庫的貢獻（依 Apache-2.0 授權條款定義）均依上述方式雙重授權，不附帶額外條款或條件。
