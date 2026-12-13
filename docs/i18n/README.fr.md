<div align="center">

# Unbound UI

**Un framework d'interface de bureau et de canevas infini haute performance en Rust, piloté par GPU.**

*Principe fondamental de conception : maintenir le coût par image indépendant de l'échelle de la scène.*

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](../../LICENSE-MIT)
[![Rust](https://img.shields.io/badge/rust-1.85%2B%20(Edition%202024)-orange.svg)](../../Cargo.toml)
[![Vulkan](https://img.shields.io/badge/Vulkan-1.3-red.svg)](../architecture/README.md)
[![Widgets](https://img.shields.io/badge/widgets-232%20implemented-brightgreen.svg)](../winui3-control-inventory.md)
[![Gate](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml/badge.svg)](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml)

[English](../../README.md) · [简体中文](./README.zh-CN.md) · [繁體中文](./README.zh-TW.md) · [日本語](./README.ja.md) · [한국어](./README.ko.md) · [Español](./README.es.md) · [Deutsch](./README.de.md) · **Français**

</div>

> **Statut (`v0.1.0`)** : Unbound UI est en développement actif et n'a pas encore publié de version stable sur crates.io. Les API peuvent évoluer entre les commits.

## Présentation

Unbound UI associe l'ergonomie des **interfaces déclaratives** aux performances déterministes d'un **pipeline natif de rendu GPU Vulkan 1.3** : consommation nulle au repos (0-FPS), réponse aux entrées de l'ordre de la microseconde, intégration native Windows 10/11 Fluent, édition sur canevas infini et vérification headless sous la milliseconde.

## Fonctionnalités clés

- **Pipeline de rendu piloté par GPU** : Culling de viewport par compute shaders Vulkan 1.3, tri radix 64 bits et Multi-Draw Indirect (MDI) avec zéro allocation tas par image sur les chemins critiques, veille à 0-FPS et redessin partiel avec maintien déclaratif des animations.
- **Conception orientée données (DOD)** : Arbre de topologie retenue plat basé sur `SlotMap` et listes chaînées intrusives, couplé à la mise en page Flexbox/Grid/Block via Taffy et à l'isolation incrémentale des frontières de mise en page.
- **232 widgets standards et avancés** :
  - **110 contrôles officiels de référence WinUI 3** (couverture à 100 % de la feuille de route de base, outillage de parité pixel 1:1 inclus).
  - **72 extensions de l'écosystème communautaire** (Windows Community Toolkit et système de design complet des Paramètres Windows 11).
  - **50 widgets exclusifs Unbound pour postes de travail** (graphes de nœuds, timelines, terminal ANSI, tableaux de code/données, cascade/grille virtuelle, espaces de travail ancrables).
- **Intégration native Windows 10/11 et support multiplateforme** : Arrière-plans DWM Acrylic/Mica/Tabbed sans bordure avec barre de titre personnalisée intégrée, Snap Layouts (`HTMAXBUTTON`), coins arrondis, composition IME, boîtes de dialogue natives, presse-papiers enrichi, glisser-déposer inter-fenêtres, intégration WebView2 et reprise après Vulkan `DeviceLost`, plus bureau Linux et rendu headless Mesa Lavapipe.
- **Vecteurs analytiques, texte et architecture d'icônes sans risque de droits d'auteur** : Cache de mise en forme à deux niveaux `cosmic-text` avec rendu de glyphes MTSDF sur GPU, primitives analytiques SDF pour courbes de Bézier quadratiques/cubiques et arcs, et système d'icônes en 3 couches (`unbound-icons` : Fluent UI System Icons sous licence MIT + `Segoe Fluent Icons` à l'exécution via DirectWrite + icônes Windows Shell avec repli déterministe multiplateforme).
- **Moteur de canevas infini et graphe de nœuds** : Indexation spatiale par quadtree linéaire lâche, coordonnées relatives par blocs, physique de ressorts à amortissement critique, évitement des calques avec masquage automatique au repos et annulation/rétablissement transactionnel.
- **DevTools, rechargement à chaud et vérification headless** : DevTools intégrés avec inspecteur VRAM GPU zéro copie, rechargement à chaud hôte/invité, intégration MCP et vérifications headless en mémoire sans fenêtre ni GPU conçues pour la QA automatisée et les agents IA.

## Démarrage rapide minimal

Ajoutez la dépendance au crate façade `unbound-ui`, implémentez `UnboundApp` et appelez `run_app`. Par défaut, `AppConfig::default()` active une barre de titre personnalisée sans bordure, le suivi du thème système et l'arrière-plan Mica (exemple complet dans [`crates/unbound-ui/examples/hello_window.rs`](../../crates/unbound-ui/examples/hello_window.rs)) :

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

## Exécuter Showcase, Gallery et les tests

### Prérequis

- **Rust** : `1.85+` (Edition 2024)
- **GPU** : Pilote compatible Vulkan `1.3` (les tests d'intégration GPU sont ignorés automatiquement sans périphérique Vulkan)
- **Exécuteur de tâches** : [`just`](https://github.com/casey/just) (recommandé ; gère la file de compilation inter-worktrees)

```bash
# Lancer la vitrine interactive des widgets
just showcase

# Exécuter la galerie complète avec rapport KPI
just gallery -- --kpi

# Exécuter le benchmark de stress 4K UHD
just gallery -- --kpi --4k

# Exécuter l'un des 10 exemples progressifs (01 ~ 10)
just example 01_hello_counter
just example 10_win11_native_desktop_shell

# Exécuter la suite d'auto-vérification headless sur tous les exemples
just test-examples

# Exécuter les tests unitaires et d'intégration GPU du workspace
just test
```

Pour lancer des commandes Cargo ponctuelles, passez par le wrapper de file :

```bash
just q-run cargo run -p showcase
just q-run cargo run -p gallery -- --kpi
just q-run cargo nextest run --workspace
just q-bench <command>
```

## Architecture du workspace (31 Crates + 2 Apps)

| Couche | Crates | Responsabilité |
| --- | --- | --- |
| **Façade et runtime** | `unbound-ui`, `unbound-app`, `unbound-platform`, `unbound-workspace`, `unbound-webview`, `unbound-updater` | Point d'entrée unifié (`UnboundApp`), fenêtrage Win32/Linux, espaces ancrables, hébergement WebView2 et mise à jour automatique |
| **Rendu et graphisme** | `unbound-gpu`, `unbound-backdrop`, `unbound-vector`, `unbound-text`, `unbound-icons`, `unbound-asset` | Pipeline Vulkan 1.3, composition Acrylic/Mica/flou, vecteurs SDF analytiques, texte MTSDF `cosmic-text`, icônes Fluent 3 couches, streaming asynchrone d'actifs |
| **Noyau et interaction** | `unbound-math`, `unbound-world`, `unbound-layout`, `unbound-input`, `unbound-anim`, `unbound-a11y`, `unbound-theme` | Primitives mathématiques, monde retenu `SlotMap`, mise en page Taffy, hit-testing spatial et routage d'événements, physique de ressorts, accessibilité AccessKit, jetons de thème sémantiques |
| **Widgets et canevas** | `unbound-widgets`, `unbound-settings`, `unbound-canvas`, `unbound-graph` | 232 widgets standards/communautaires/exclusifs, système de design Paramètres Win11, quadtree de canevas infini et graphe de nœuds transactionnel |
| **DevTools, Hot Reload et QA** | `unbound-devtools`, `unbound-headless`, `unbound-agent`, `unbound-mcp`, `unbound-host`, `app-guest`, `unbound-abi`, `unbound-kpi` | DevTools intégrés et inspecteur VRAM, vérification géométrique headless, interfaces Agent/MCP, ABI de plugins et rechargement à chaud, télémétrie KPI |
| **Apps et outils** | `apps/showcase`, `apps/gallery`, `tools/uipi-probe` | Vitrine interactive de widgets, galerie de benchmarks KPI 4K et diagnostic UIPI Windows |

## Écosystème

Autres projets open source au sein de l'organisation [`unbound-ui`](https://github.com/unbound-ui) :

- [**unbound-3d**](https://github.com/unbound-ui/unbound-3d) — Moteur de rendu 3D PBR multiplateforme Rust + Vulkan 1.3 et suite de widgets UI 3D intégrée à Unbound UI.
- [**unbound-installer**](https://github.com/unbound-ui/unbound-installer) — Framework d'installeur Windows autonome, déclaratif et bimode (assistant Win11 Fluent + CLI silencieuse) bâti sur Unbound UI.

## Documentation

- **Index d'architecture** : [`docs/architecture/README.md`](../architecture/README.md) — Architecture en trois couches, cycle de vie des images, modèle de performance et guides des sous-systèmes
- **Inventaire des widgets et parité WinUI 3** : [`docs/winui3-control-inventory.md`](../winui3-control-inventory.md) — Catalogue complet des 232 widgets implémentés et état de parité
- **Guide de style des icônes** : [`docs/icon-style-guide.md`](../icon-style-guide.md) — Règles de couches pour les icônes monochromes, bichromes et multicolores
- **Guide de persistance d'état** : [`docs/persistence-guide.md`](../persistence-guide.md) — Contrats de persistance du défilement et de l'état des contrôles
- **Glossaire métier et ADR** : [`GLOSSARY.md`](../../GLOSSARY.md) et [`docs/adr/`](../adr/) (107 enregistrements de décisions d'architecture)
- **Contribuer** : [`CONTRIBUTING.md`](../../CONTRIBUTING.md)
- **Mentions de tiers** : [`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md)

## Licence

Double licence au choix sous l'une des licences suivantes :

- **Licence MIT** ([`LICENSE-MIT`](../../LICENSE-MIT) ou <https://opensource.org/licenses/MIT>)
- **Licence Apache, Version 2.0** ([`LICENSE-APACHE`](../../LICENSE-APACHE) ou <https://www.apache.org/licenses/LICENSE-2.0>)

Sauf mention explicite contraire, toute contribution soumise intentionnellement pour inclusion dans ce dépôt, telle que définie par la licence Apache-2.0, sera soumise à la double licence ci-dessus sans conditions supplémentaires.
