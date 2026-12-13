<div align="center">

# Unbound UI

**A high-performance, GPU-driven Rust UI and infinite canvas framework.**

*Core design principle: keep per-frame cost independent of scene scale.*

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](LICENSE-MIT)
[![Rust](https://img.shields.io/badge/rust-1.85%2B%20(Edition%202024)-orange.svg)](Cargo.toml)
[![Vulkan](https://img.shields.io/badge/Vulkan-1.3-red.svg)](docs/architecture/README.md)
[![Widgets](https://img.shields.io/badge/widgets-232%20implemented-brightgreen.svg)](docs/winui3-control-inventory.md)
[![Gate](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml/badge.svg)](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml)

**English** · [简体中文](docs/i18n/README.zh-CN.md) · [繁體中文](docs/i18n/README.zh-TW.md) · [日本語](docs/i18n/README.ja.md) · [한국어](docs/i18n/README.ko.md) · [Español](docs/i18n/README.es.md) · [Deutsch](docs/i18n/README.de.md) · [Français](docs/i18n/README.fr.md)

</div>

> **Status (`v0.1.0`)**: Unbound UI is under active development and has not yet published a stable release on crates.io. APIs may evolve between commits.

## Overview

Unbound UI combines the ergonomics of **declarative UI** with the deterministic performance of a **native Vulkan 1.3 GPU rendering pipeline**—delivering 0-FPS idle power draw, microsecond-level input response, native Windows 10/11 Fluent integration, infinite canvas authoring, and sub-millisecond headless verification.

## Key Features

- **GPU-Driven Rendering Pipeline**: Vulkan 1.3 compute-driven viewport culling, 64-bit radix sorting, and multi-draw indirect (MDI) with zero per-frame heap allocation on hot paths, 0-FPS idle pacing, and declarative animation keepalive with partial redraw.
- **Data-Oriented Design (DOD)**: Flat `SlotMap` retained topology tree and intrusive linked lists paired with Taffy Flexbox/Grid/Block layout and incremental boundary layout isolation.
- **232 Standard & High-Level Widgets**:
  - **110 WinUI 3 Official Baseline Controls** (100% baseline roadmap coverage, backed by 1:1 reference pixel-parity tooling).
  - **72 Community Ecosystem Extensions** (Windows Community Toolkit controls and a full Windows 11 Settings design system).
  - **50 Unbound-Exclusive Workbench Widgets** (node graphs, timelines, ANSI terminal, code/data tables, virtual waterfall/grid, docking workspaces).
- **Native Windows 10/11 & Cross-Platform Support**: Borderless DWM Acrylic/Mica/Tabbed backdrop with built-in custom title bar, Snap Layouts (`HTMAXBUTTON`), rounded corners, IME composition, native file dialogs, rich clipboard, cross-window drag-and-drop, WebView2 embedding, and Vulkan `DeviceLost` recovery—plus Linux desktop and Mesa Lavapipe headless rendering.
- **Analytic Vector, Text & Zero-Risk Icon Architecture**: `cosmic-text` dual-level shaping cache with GPU MTSDF glyph rendering, analytic SDF quadratic/cubic Bézier and arc stroke primitives, and a 3-layer icon system (`unbound-icons`: MIT Fluent UI System Icons + runtime DirectWrite `Segoe Fluent Icons` + Windows Shell stock icons with cross-platform fallback).
- **Infinite Canvas & Node Graph Engine**: Loose linear quadtree spatial indexing, chunk-relative coordinates, critically damped spring physics, layered UI avoidance with idle auto-hide, and transactional undo/redo.
- **DevTools, Hot Reload & Headless Verification**: Built-in DevTools with zero-copy GPU VRAM inspector, host/guest hot reload, MCP integration, and pure in-memory headless layout & geometry checks designed for automated QA and AI agents.

## Minimal Quick Start

Depend on the top-level `unbound-ui` facade crate, implement `UnboundApp`, and call `run_app`. By default, `AppConfig::default()` enables a borderless custom title bar, system theme tracking, and Mica backdrop (see [`crates/unbound-ui/examples/hello_window.rs`](crates/unbound-ui/examples/hello_window.rs)):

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

## Running Showcase, Gallery & Tests

### Prerequisites

- **Rust**: `1.85+` (Edition 2024)
- **GPU**: Vulkan `1.3` capable driver (GPU integration tests automatically skip when no Vulkan device is present)
- **Task Runner**: [`just`](https://github.com/casey/just) (recommended; handles cross-worktree build queueing)

```bash
# Launch the interactive Widget Showcase
just showcase

# Run the full-pipeline Gallery benchmark with KPI reporting
just gallery -- --kpi

# Run the 4K UHD stress benchmark
just gallery -- --kpi --4k

# Run any of the 10 progressive examples (01 ~ 10)
just example 01_hello_counter
just example 10_win11_native_desktop_shell

# Run headless self-checks across all examples
just test-examples

# Run workspace unit and GPU integration tests
just test
```

When running ad-hoc Cargo commands, route them through the queue wrapper:

```bash
just q-run cargo run -p showcase
just q-run cargo run -p gallery -- --kpi
just q-run cargo nextest run --workspace
just q-bench <command>
```

## Workspace Architecture (31 Crates + 2 Apps)

| Layer | Crates | Responsibility |
| --- | --- | --- |
| **Facade & App Runtime** | `unbound-ui`, `unbound-app`, `unbound-platform`, `unbound-workspace`, `unbound-webview`, `unbound-updater` | Unified application entry (`UnboundApp`), Win32/Linux windowing, docking workspaces, WebView2 hosting, and self-update support |
| **Rendering & Graphics** | `unbound-gpu`, `unbound-backdrop`, `unbound-vector`, `unbound-text`, `unbound-icons`, `unbound-asset` | Vulkan 1.3 GPU pipeline, Acrylic/Mica/blur compositing, analytic SDF vectors, `cosmic-text` MTSDF text, 3-layer Fluent icons, async asset streaming |
| **Core & Interaction** | `unbound-math`, `unbound-world`, `unbound-layout`, `unbound-input`, `unbound-anim`, `unbound-a11y`, `unbound-theme` | Math primitives, `SlotMap` retained world, Taffy layout, spatial hit-testing & event routing, spring physics, AccessKit a11y, semantic theme tokens |
| **Widgets & Canvas** | `unbound-widgets`, `unbound-settings`, `unbound-canvas`, `unbound-graph` | 232 standard/community/exclusive widgets, Win11 Settings design system, infinite canvas quadtree, and transactional node graph |
| **DevTools, Hot Reload & QA** | `unbound-devtools`, `unbound-headless`, `unbound-agent`, `unbound-mcp`, `unbound-host`, `app-guest`, `unbound-abi`, `unbound-kpi` | In-app DevTools & VRAM inspector, headless geometry verification, agent/MCP interfaces, plugin ABI & hot reload, KPI telemetry |
| **Apps & Tools** | `apps/showcase`, `apps/gallery`, `tools/uipi-probe` | Interactive widget showcase, 4K KPI benchmark gallery, and Windows UIPI diagnostics |

## Ecosystem

Other open-source projects in the [`unbound-ui`](https://github.com/unbound-ui) organization:

- [**unbound-3d**](https://github.com/unbound-ui/unbound-3d) — Cross-platform Rust + Vulkan 1.3 PBR 3D rendering engine and 3D UI widget suite integrated with Unbound UI.
- [**unbound-installer**](https://github.com/unbound-ui/unbound-installer) — Declarative, dual-mode (Win11 Fluent GUI + silent CLI) self-contained Windows installer framework built with Unbound UI.

## Documentation

- **Architecture Index**: [`docs/architecture/README.md`](docs/architecture/README.md) — Three-layer system architecture, frame lifecycle, performance model, and subsystem guides
- **Widget & WinUI 3 Parity Inventory**: [`docs/winui3-control-inventory.md`](docs/winui3-control-inventory.md) — Full catalog of 232 implemented widgets and parity status
- **Icon Style Guide**: [`docs/icon-style-guide.md`](docs/icon-style-guide.md) — Monochrome, duotone, and multicolor icon layering rules
- **State Persistence Guide**: [`docs/persistence-guide.md`](docs/persistence-guide.md) — Scroll and control state persistence contracts
- **Domain Glossary & ADRs**: [`GLOSSARY.md`](GLOSSARY.md) & [`docs/adr/`](docs/adr/) (107 Architecture Decision Records)
- **Contributing**: [`CONTRIBUTING.md`](CONTRIBUTING.md)
- **Third-Party Notices**: [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)

## License

Dual-licensed under either of:

- **MIT License** ([`LICENSE-MIT`](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)
- **Apache License, Version 2.0** ([`LICENSE-APACHE`](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this repository by you, as defined in the Apache-2.0 license, shall be dual-licensed as above, without any additional terms or conditions.
