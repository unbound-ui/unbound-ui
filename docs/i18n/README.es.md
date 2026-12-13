<div align="center">

# Unbound UI

**Un framework de interfaz de escritorio y lienzo infinito en Rust, de alto rendimiento y acelerado por GPU.**

*Principio fundamental de diseño: mantener el coste por fotograma independiente de la escala de la escena.*

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](../../LICENSE-MIT)
[![Rust](https://img.shields.io/badge/rust-1.85%2B%20(Edition%202024)-orange.svg)](../../Cargo.toml)
[![Vulkan](https://img.shields.io/badge/Vulkan-1.3-red.svg)](../architecture/README.md)
[![Widgets](https://img.shields.io/badge/widgets-232%20implemented-brightgreen.svg)](../winui3-control-inventory.md)
[![Gate](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml/badge.svg)](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml)

[English](../../README.md) · [简体中文](./README.zh-CN.md) · [繁體中文](./README.zh-TW.md) · [日本語](./README.ja.md) · [한국어](./README.ko.md) · **Español** · [Deutsch](./README.de.md) · [Français](./README.fr.md)

</div>

> **Estado actual (`v0.1.0`)**: Unbound UI está en desarrollo activo y aún no ha publicado una versión estable en crates.io. Las API pueden evolucionar entre commits.

## Descripción general

Unbound UI combina la ergonomía de las **interfaces declarativas** con el rendimiento determinista de un **pipeline nativo de renderizado GPU en Vulkan 1.3**, ofreciendo consumo cero en reposo (0-FPS), respuesta a entradas en microsegundos, integración nativa con Windows 10/11 Fluent, edición en lienzo infinito y verificación headless en menos de un milisegundo.

## Características principales

- **Pipeline de renderizado impulsado por GPU**: Culling de viewport mediante compute shaders en Vulkan 1.3, ordenación radix de 64 bits y Multi-Draw Indirect (MDI) con cero asignaciones en el heap por fotograma en rutas críticas, ritmo de reposo a 0-FPS y repintado parcial con animaciones declarativas.
- **Diseño orientado a datos (DOD)**: Árbol de topología retenida plano basado en `SlotMap` y listas enlazadas intrusivas junto con diseño Flexbox/Grid/Block mediante Taffy y aislamiento incremental de límites de diseño.
- **232 widgets estándar y avanzados**:
  - **110 controles oficiales de referencia WinUI 3** (100 % de cobertura de la hoja de ruta base, con herramientas de paridad de píxeles 1:1).
  - **72 extensiones del ecosistema comunitario** (controles de Windows Community Toolkit y un sistema de diseño completo de Configuración de Windows 11).
  - **50 widgets exclusivos de Unbound para entornos de trabajo** (grafos de nodos, líneas de tiempo, terminal ANSI, tablas de código/datos, cascada/cuadrícula virtual, espacios de trabajo acoplables).
- **Integración nativa en Windows 10/11 y soporte multiplataforma**: Fondos DWM Acrylic/Mica/Tabbed sin bordes con barra de título personalizada integrada, Snap Layouts (`HTMAXBUTTON`), esquinas redondeadas, composición IME, diálogos nativos de archivos, portapapeles enriquecido, arrastrar y soltar entre ventanas, integración de WebView2 y recuperación ante Vulkan `DeviceLost`, además de escritorio Linux y renderizado headless con Mesa Lavapipe.
- **Vectores analíticos, texto y arquitectura de iconos sin riesgo de derechos de autor**: Caché de conformación de texto en dos niveles con `cosmic-text` y renderizado de glifos MTSDF en GPU, primitivas analíticas SDF para curvas Bézier cuadráticas/cúbicas y arcos, y un sistema de iconos en 3 capas (`unbound-icons`: Fluent UI System Icons bajo MIT + `Segoe Fluent Icons` en tiempo de ejecución vía DirectWrite + iconos de Windows Shell con respaldo determinista multiplataforma).
- **Motor de lienzo infinito y grafo de nodos**: Indexación espacial con quadtree lineal suelto, coordenadas relativas por bloques, física de resortes con amortiguamiento crítico, evasión de capas de interfaz con ocultación automática en reposo y deshacer/rehacer transaccional.
- **DevTools, recarga en caliente y verificación headless**: DevTools integradas con inspector de VRAM GPU sin copias, recarga en caliente host/guest, integración MCP y verificación en memoria sin ventana ni GPU pensada para QA automatizado y agentes de IA.

## Inicio rápido mínimo

Añade la dependencia del crate fachada `unbound-ui`, implementa `UnboundApp` y llama a `run_app`. Por defecto, `AppConfig::default()` activa una barra de título personalizada sin bordes, seguimiento del tema del sistema y fondo Mica (código completo en [`crates/unbound-ui/examples/hello_window.rs`](../../crates/unbound-ui/examples/hello_window.rs)):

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

## Ejecutar Showcase, Gallery y pruebas

### Requisitos previos

- **Rust**: `1.85+` (Edition 2024)
- **GPU**: Controlador compatible con Vulkan `1.3` (las pruebas de integración GPU se omiten automáticamente si no hay dispositivo Vulkan)
- **Gestor de tareas**: [`just`](https://github.com/casey/just) (recomendado; gestiona la cola de compilación entre worktrees)

```bash
# Iniciar el catálogo interactivo de widgets
just showcase

# Ejecutar la galería completa con informe de KPI
just gallery -- --kpi

# Ejecutar la prueba de estrés en 4K UHD
just gallery -- --kpi --4k

# Ejecutar cualquiera de los 10 ejemplos progresivos (01 ~ 10)
just example 01_hello_counter
just example 10_win11_native_desktop_shell

# Ejecutar autocomprobaciones headless en todos los ejemplos
just test-examples

# Ejecutar pruebas unitarias y de integración GPU del workspace
just test
```

Para ejecutar comandos de Cargo puntuales, utiliza el envoltorio de cola:

```bash
just q-run cargo run -p showcase
just q-run cargo run -p gallery -- --kpi
just q-run cargo nextest run --workspace
just q-bench <command>
```

## Arquitectura del workspace (31 Crates + 2 Apps)

| Capa | Crates | Responsabilidad |
| --- | --- | --- |
| **Fachada y runtime** | `unbound-ui`, `unbound-app`, `unbound-platform`, `unbound-workspace`, `unbound-webview`, `unbound-updater` | Punto de entrada unificado (`UnboundApp`), ventanas Win32/Linux, espacios acoplables, WebView2 y autoactualización |
| **Renderizado y gráficos** | `unbound-gpu`, `unbound-backdrop`, `unbound-vector`, `unbound-text`, `unbound-icons`, `unbound-asset` | Pipeline Vulkan 1.3, composición Acrylic/Mica/blur, vectores SDF analíticos, texto MTSDF con `cosmic-text`, iconos Fluent en 3 capas y streaming asíncrono de recursos |
| **Núcleo e interacción** | `unbound-math`, `unbound-world`, `unbound-layout`, `unbound-input`, `unbound-anim`, `unbound-a11y`, `unbound-theme` | Primitivas matemáticas, mundo retenido `SlotMap`, diseño Taffy, hit-testing espacial y enrutamiento de eventos, física de resortes, accesibilidad AccessKit y tokens semánticos |
| **Widgets y lienzo** | `unbound-widgets`, `unbound-settings`, `unbound-canvas`, `unbound-graph` | 232 widgets estándar/comunitarios/exclusivos, sistema de diseño de Configuración Win11, quadtree de lienzo infinito y grafo de nodos transaccional |
| **DevTools, recarga y QA** | `unbound-devtools`, `unbound-headless`, `unbound-agent`, `unbound-mcp`, `unbound-host`, `app-guest`, `unbound-abi`, `unbound-kpi` | DevTools e inspector de VRAM, verificación geométrica headless, interfaces Agent/MCP, ABI de plugins y recarga en caliente, telemetría KPI |
| **Apps y herramientas** | `apps/showcase`, `apps/gallery`, `tools/uipi-probe` | Showcase interactivo de widgets, galería de benchmarks KPI 4K y diagnóstico UIPI de Windows |

## Ecosistema

Otros proyectos de código abierto en la organización [`unbound-ui`](https://github.com/unbound-ui):

- [**unbound-3d**](https://github.com/unbound-ui/unbound-3d) — Motor de renderizado 3D PBR multiplataforma en Rust + Vulkan 1.3 y conjunto de widgets UI 3D integrados con Unbound UI.
- [**unbound-installer**](https://github.com/unbound-ui/unbound-installer) — Framework declarativo y dual (asistente gráfico Win11 Fluent + CLI silenciosa) para instaladores autónomos de Windows construido con Unbound UI.

## Documentación

- **Índice de arquitectura**: [`docs/architecture/README.md`](../architecture/README.md) — Arquitectura en tres capas, ciclo de vida de fotogramas, modelo de rendimiento y guías por subsistema
- **Inventario de widgets y paridad WinUI 3**: [`docs/winui3-control-inventory.md`](../winui3-control-inventory.md) — Catálogo completo de 232 widgets implementados y estado de paridad
- **Guía de estilo de iconos**: [`docs/icon-style-guide.md`](../icon-style-guide.md) — Reglas de capas para iconos monocromos, duotono y multicolores
- **Guía de persistencia de estado**: [`docs/persistence-guide.md`](../persistence-guide.md) — Contratos de persistencia de desplazamiento y estado de controles
- **Glosario de dominio y ADR**: [`GLOSSARY.md`](../../GLOSSARY.md) y [`docs/adr/`](../adr/) (107 registros de decisiones de arquitectura)
- **Cómo contribuir**: [`CONTRIBUTING.md`](../../CONTRIBUTING.md)
- **Avisos de terceros**: [`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md)

## Licencia

Doble licencia bajo cualquiera de las siguientes opciones:

- **Licencia MIT** ([`LICENSE-MIT`](../../LICENSE-MIT) o <https://opensource.org/licenses/MIT>)
- **Licencia Apache, Versión 2.0** ([`LICENSE-APACHE`](../../LICENSE-APACHE) o <https://www.apache.org/licenses/LICENSE-2.0>)

a tu elección.

Salvo indicación explícita en contrario, cualquier contribución enviada intencionadamente para su inclusión en este repositorio, tal como se define en la licencia Apache-2.0, quedará bajo la doble licencia anterior sin términos ni condiciones adicionales.
