<div align="center">

# Unbound UI

**Ein hochleistungsfähiges, GPU-gesteuertes Rust-Framework für Desktop-UIs und unendliche Zeichenflächen.**

*Kernprinzip: Die Kosten pro Frame bleiben unabhängig von der Szenengröße.*

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](../../LICENSE-MIT)
[![Rust](https://img.shields.io/badge/rust-1.85%2B%20(Edition%202024)-orange.svg)](../../Cargo.toml)
[![Vulkan](https://img.shields.io/badge/Vulkan-1.3-red.svg)](../architecture/README.md)
[![Widgets](https://img.shields.io/badge/widgets-232%20implemented-brightgreen.svg)](../winui3-control-inventory.md)
[![Gate](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml/badge.svg)](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml)

[English](../../README.md) · [简体中文](./README.zh-CN.md) · [繁體中文](./README.zh-TW.md) · [日本語](./README.ja.md) · [한국어](./README.ko.md) · [Español](./README.es.md) · **Deutsch** · [Français](./README.fr.md)

</div>

> **Status (`v0.1.0`)**: Unbound UI befindet sich in aktiver Entwicklung und hat noch keine stabile Version auf crates.io veröffentlicht. APIs können sich zwischen Commits ändern.

## Überblick

Unbound UI verbindet die Ergonomie **deklarativer UIs** mit der deterministischen Leistung einer **nativen Vulkan-1.3-GPU-Renderpipeline** – mit 0-FPS-Leerlaufbetrieb, Eingabereaktionen im Mikrosekundenbereich, tiefer Windows-10/11-Fluent-Integration, Infinite-Canvas-Funktionalität und Headless-Verifikation im Sub-Millisekundenbereich.

## Hauptmerkmale

- **GPU-gesteuerte Renderpipeline**: Vulkan-1.3-Compute-Shader für Viewport-Culling, 64-Bit-Radix-Sortierung und Multi-Draw Indirect (MDI) ohne Heap-Allokationen pro Frame auf kritischen Pfaden, 0-FPS-Leerlaufsteuerung sowie deklarative Animations-Keepalives mit partiellem Neuzeichnen.
- **Datenorientiertes Design (DOD)**: Flacher `SlotMap`-Topologiebaum und intrusive verkettete Listen kombiniert mit Taffy-Flexbox/Grid/Block-Layout und inkrementeller Layout-Grenzen-Isolation.
- **232 Standard- und Spezial-Widgets**:
  - **110 offizielle WinUI-3-Referenz-Steuerelemente** (100 % Abdeckung der Baseline-Roadmap, begleitet von 1:1-Pixel-Paritätswerkzeugen).
  - **72 Community-Ökosystem-Erweiterungen** (Windows Community Toolkit sowie ein vollständiges Windows-11-Einstellungen-Designsystem).
  - **50 Unbound-exklusive Workbench-Widgets** (Node-Graphen, Timelines, ANSI-Terminal, Code-/Datentabellen, virtuelles Wasserfall-/Raster-Layout, andockbare Arbeitsbereiche).
- **Native Windows-10/11-Integration & Plattformübergreifend**: Rahmenlose DWM-Acrylic/Mica/Tabbed-Hintergründe mit eigener Titelleiste, Snap Layouts (`HTMAXBUTTON`), abgerundete Ecken, IME-Vorauskomposition, native Dateidialoge, Rich-Zwischenablage, fensterübergreifendes Drag-and-Drop, WebView2-Einbettung und Vulkan-`DeviceLost`-Wiederherstellung – plus Linux-Desktop und Mesa-Lavapipe-Headless-Rendering.
- **Analytische Vektoren, Text & rechtssichere Icon-Architektur**: Zweistufiger `cosmic-text`-Shaping-Cache mit GPU-MTSDF-Glyphenrendering, analytische SDF-Primitive für quadratische/kubische Bézierkurven und Kreisbögen sowie ein 3-Schichten-Icon-System (`unbound-icons`: MIT Fluent UI System Icons + DirectWrite `Segoe Fluent Icons` zur Laufzeit + Windows-Shell-Systemicons mit deterministischem Fallback).
- **Infinite-Canvas- & Node-Graph-Engine**: Lockerer linearer Quadtree als Raumindex, chunk-relative Koordinaten, kritisch gedämpfte Federphysik, intelligente Overlay-Ausweichlogik mit Auto-Hide im Leerlauf sowie transaktionales Undo/Redo.
- **DevTools, Hot Reload & Headless-Verifikation**: Integrierte DevTools mit Zero-Copy-GPU-VRAM-Inspektor, Host/Guest-Hot-Reload, MCP-Integration und reine In-Memory-Headless-Prüfungen für automatisierte QA und KI-Agenten.

## Minimaler Schnellstart

Binde das Top-Level-Fassaden-Crate `unbound-ui` ein, implementiere `UnboundApp` und rufe `run_app` auf. `AppConfig::default()` aktiviert standardmäßig eine rahmenlose benutzerdefinierte Titelleiste, automatische Systemtheme-Erkennung und Mica-Hintergrund (vollständiges Beispiel: [`crates/unbound-ui/examples/hello_window.rs`](../../crates/unbound-ui/examples/hello_window.rs)):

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

## Showcase, Gallery & Tests ausführen

### Voraussetzungen

- **Rust**: `1.85+` (Edition 2024)
- **GPU**: Vulkan-`1.3`-fähiger Treiber (ohne Vulkan-Gerät werden GPU-Integrationstests automatisch übersprungen)
- **Task-Runner**: [`just`](https://github.com/casey/just) (empfohlen; steuert Build-Warteschlangen über Worktrees hinweg)

```bash
# Interaktives Widget-Showcase starten
just showcase

# Vollständige Pipeline-Gallery mit KPI-Bericht ausführen
just gallery -- --kpi

# 4K-UHD-Stresstest ausführen
just gallery -- --kpi --4k

# Eines der 10 schrittweisen Beispiele starten (01 ~ 10)
just example 01_hello_counter
just example 10_win11_native_desktop_shell

# Headless-Selbsttests für alle Beispiele ausführen
just test-examples

# Alle Workspace-Unit- und GPU-Integrationstests ausführen
just test
```

Ad-hoc-Cargo-Befehle sollten über den Queue-Wrapper ausgeführt werden:

```bash
just q-run cargo run -p showcase
just q-run cargo run -p gallery -- --kpi
just q-run cargo nextest run --workspace
just q-bench <command>
```

## Workspace-Architektur (31 Crates + 2 Apps)

| Schicht | Crates | Verantwortung |
| --- | --- | --- |
| **Fassade & Laufzeit** | `unbound-ui`, `unbound-app`, `unbound-platform`, `unbound-workspace`, `unbound-webview`, `unbound-updater` | Einheitlicher Einstiegspunkt (`UnboundApp`), Win32/Linux-Fenster, Docking-Workspaces, WebView2-Hosting, Auto-Updater |
| **Rendering & Grafik** | `unbound-gpu`, `unbound-backdrop`, `unbound-vector`, `unbound-text`, `unbound-icons`, `unbound-asset` | Vulkan-1.3-Pipeline, Acrylic/Mica/Blur-Compositing, analytische SDF-Vektoren, `cosmic-text`-MTSDF-Text, 3-Schichten-Fluent-Icons, asynchrones Asset-Streaming |
| **Kern & Interaktion** | `unbound-math`, `unbound-world`, `unbound-layout`, `unbound-input`, `unbound-anim`, `unbound-a11y`, `unbound-theme` | Mathe-Primitive, `SlotMap`-Welt, Taffy-Layout, räumliches Hit-Testing & Event-Routing, Federphysik, AccessKit-Barrierefreiheit, semantische Theme-Tokens |
| **Widgets & Canvas** | `unbound-widgets`, `unbound-settings`, `unbound-canvas`, `unbound-graph` | 232 Standard-/Community-/Exklusiv-Widgets, Win11-Settings-Designsystem, Infinite-Canvas-Quadtree, transaktionaler Node-Graph |
| **DevTools, Hot Reload & QA** | `unbound-devtools`, `unbound-headless`, `unbound-agent`, `unbound-mcp`, `unbound-host`, `app-guest`, `unbound-abi`, `unbound-kpi` | In-App-DevTools & VRAM-Inspektor, Headless-Geometrieprüfung, Agent/MCP-Schnittstellen, Plugin-ABI & Hot Reload, KPI-Telemetrie |
| **Apps & Werkzeuge** | `apps/showcase`, `apps/gallery`, `tools/uipi-probe` | Interaktives Widget-Showcase, 4K-KPI-Benchmark-Gallery, Windows-UIPI-Diagnose |

## Ökosystem

Weitere Open-Source-Projekte in der Organisation [`unbound-ui`](https://github.com/unbound-ui):

- [**unbound-3d**](https://github.com/unbound-ui/unbound-3d) — Plattformübergreifende Rust-+Vulkan-1.3-PBR-3D-Engine und 3D-UI-Widgets für Unbound UI.
- [**unbound-installer**](https://github.com/unbound-ui/unbound-installer) — Deklaratives, duales (Win11 Fluent GUI + Silent CLI) Windows-Installer-Framework auf Basis von Unbound UI.

## Dokumentation

- **Architekturindex**: [`docs/architecture/README.md`](../architecture/README.md) — Dreischichtige Architektur, Frame-Lebenszyklus, Leistungsmodell und Subsystem-Leitfäden
- **Widget- & WinUI-3-Paritätsinventar**: [`docs/winui3-control-inventory.md`](../winui3-control-inventory.md) — Vollständige Übersicht aller 232 implementierten Widgets
- **Icon-Styleguide**: [`docs/icon-style-guide.md`](../icon-style-guide.md) — Regeln für monochrome, Duotone- und mehrfarbige Icons
- **Zustandspersistenz-Leitfaden**: [`docs/persistence-guide.md`](../persistence-guide.md) — Verträge zur Persistenz von Scroll- und Widget-Zuständen
- **Glossar & ADRs**: [`GLOSSARY.md`](../../GLOSSARY.md) & [`docs/adr/`](../adr/) (107 Architecture Decision Records)
- **Mitwirken**: [`CONTRIBUTING.md`](../../CONTRIBUTING.md)
- **Hinweise zu Drittanbietern**: [`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md)

## Lizenz

Doppellizenziert wahlweise unter:

- **MIT-Lizenz** ([`LICENSE-MIT`](../../LICENSE-MIT) oder <https://opensource.org/licenses/MIT>)
- **Apache-Lizenz, Version 2.0** ([`LICENSE-APACHE`](../../LICENSE-APACHE) oder <https://www.apache.org/licenses/LICENSE-2.0>)

Sofern nicht ausdrücklich anders angegeben, wird jeder Beitrag, der absichtlich zur Aufnahme in dieses Repository eingereicht wird (gemäß Definition der Apache-2.0-Lizenz), ohne zusätzliche Bedingungen unter dieser Doppellizenz bereitgestellt.
