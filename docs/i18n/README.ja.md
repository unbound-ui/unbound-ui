<div align="center">

# Unbound UI

**高性能・GPU 駆動の Rust デスクトップ UI および無限キャンバスフレームワーク。**

*コア設計原則：1 フレームあたりのコストをシーン規模に依存させない。*

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](../../LICENSE-MIT)
[![Rust](https://img.shields.io/badge/rust-1.85%2B%20(Edition%202024)-orange.svg)](../../Cargo.toml)
[![Vulkan](https://img.shields.io/badge/Vulkan-1.3-red.svg)](../architecture/README.md)
[![Widgets](https://img.shields.io/badge/widgets-232%20implemented-brightgreen.svg)](../winui3-control-inventory.md)
[![Gate](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml/badge.svg)](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml)

[English](../../README.md) · [简体中文](./README.zh-CN.md) · [繁體中文](./README.zh-TW.md) · **日本語** · [한국어](./README.ko.md) · [Español](./README.es.md) · [Deutsch](./README.de.md) · [Français](./README.fr.md)

</div>

> **現在のステータス（`v0.1.0`）**：Unbound UI は活発に開発中であり、crates.io への安定版リリースはまだ行われていません。API は今後のコミットで変更される可能性があります。

## 概要

Unbound UI は、**宣言的 UI の開発体験**と**ネイティブ Vulkan 1.3 GPU レンダリングパイプラインの決定論的パフォーマンス**を融合したデスクトップ向けフレームワークです。アイドル時 0-FPS の省電力動作、マイクロ秒単位の入力応答、Windows 10/11 Fluent の深いネイティブ統合、無限キャンバス、サブミリ秒のヘッドレス自動検証を実現します。

## 主な特徴

- **GPU 駆動レンダリングパイプライン**：Vulkan 1.3 コンピュートシェーダーによるビューポートカリング、64 ビット基数ソート、マルチドローインダイレクト（MDI）を採用。ホットパスでのフレーム単位ヒープ割り当てゼロ、0-FPS アイドル制御、宣言的アニメーション維持と部分再描画に対応します。
- **データ指向設計（DOD）**：`SlotMap` ベースのフラットなリテインドトポロジーツリーとイントルーシブ連結リストに、Taffy の Flexbox/Grid/Block レイアウトと増分境界レイアウト分離を組み合わせています。
- **232 種類の標準・高機能ウィジェット**：
  - **110 種類の WinUI 3 公式ベースラインコントロール**（ベースラインロードマップ 100% 達成、1:1 ピクセルパリティ検証ツール付き）。
  - **72 種類のコミュニティエコシステム拡張コントロール**（Windows Community Toolkit および Windows 11 設定画面デザインシステムを含む）。
  - **50 種類の Unbound 独自ワークベンチウィジェット**（ノードグラフ、タイムライン、ANSI ターミナル、コード／データテーブル、仮想ウォーターフォール／グリッド、ドッキングワークスペース）。
- **Windows 10/11 ネイティブ統合とクロスプラットフォーム対応**：フレームレス DWM Acrylic/Mica/Tabbed 背景、内蔵カスタムタイトルバー、Snap Layouts（`HTMAXBUTTON`）、角丸、IME プリエディット、ネイティブファイルダイアログ、リッチクリップボード、ウィンドウ間ドラッグ＆ドロップ、WebView2 埋め込み、Vulkan `DeviceLost` 自動復旧に対応。Linux デスクトップおよび Mesa Lavapipe ヘッドレス描画もサポートします。
- **解析ベクター・テキスト・著作権リスクゼロのアイコン設計**：`cosmic-text` 2 層シェーピングキャッシュ＋GPU MTSDF グリフ描画、解析 SDF による 2 次／3 次ベジェ曲線・円弧ストロークプリミティブ、3 層アイコンアーキテクチャ（`unbound-icons`：MIT Fluent UI System Icons＋実行時 DirectWrite `Segoe Fluent Icons`＋Windows Shell ストックアイコン、非 Windows 環境では決定論的フォールバック）。
- **無限キャンバス＆ノードグラフエンジン**：ルーズ線形四分木空間インデックス、チャンク相対座標、臨界減衰スプリング物理アニメーション、オーバーレイ自動回避とアイドル時自動非表示、トランザクション型 Undo/Redo。
- **DevTools・ホットリロード・ヘッドレス検証**：ゼロコピー GPU VRAM インスペクタ内蔵 DevTools、ホスト／ゲストプラグインのホットリロード、MCP 連携、ウィンドウや GPU なしでレイアウトと幾何整合性を検証できるインメモリ・ヘッドレス実行環境。

## 最小クイックスタート

トップレベルのファサードクレート `unbound-ui` に依存し、`UnboundApp` を実装して `run_app` を呼び出すだけで起動できます。`AppConfig::default()` ではフレームレスのカスタムタイトルバー、システムテーマ追従、Mica 背景が既定で有効になります（完全なコードは [`crates/unbound-ui/examples/hello_window.rs`](../../crates/unbound-ui/examples/hello_window.rs) を参照）：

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

## ショーケース・ベンチマーク・テストの実行

### 動作要件

- **Rust**：`1.85+`（Edition 2024）
- **GPU**：Vulkan `1.3` 対応ドライバ（Vulkan デバイスがない環境では GPU 統合テストは自動的にスキップされます）
- **タスクランナー**：[`just`](https://github.com/casey/just) を推奨（ワークツリー間のビルドキュー制御に対応）

```bash
# インタラクティブ・ウィジェットショーケースを起動
just showcase

# KPI レポート付きフルパイプライン・ギャラリーを実行
just gallery -- --kpi

# 4K UHD ストレスベンチマークを実行
just gallery -- --kpi --4k

# 10 種類の段階的サンプルを実行 (01 ~ 10)
just example 01_hello_counter
just example 10_win11_native_desktop_shell

# 全サンプルのヘッドレス自己検証スイートを実行
just test-examples

# ワークスペース全体の単体テストおよび GPU 統合テストを実行
just test
```

個別に Cargo コマンドを実行する場合は、キューラッパー経由で実行してください：

```bash
just q-run cargo run -p showcase
just q-run cargo run -p gallery -- --kpi
just q-run cargo nextest run --workspace
just q-bench <command>
```

## ワークスペース構成（31 Crates + 2 Apps）

| レイヤー | Crates | 主な責務 |
| --- | --- | --- |
| **ファサード＆ランタイム** | `unbound-ui`, `unbound-app`, `unbound-platform`, `unbound-workspace`, `unbound-webview`, `unbound-updater` | 統一アプリ入口（`UnboundApp`）、Win32/Linux ウィンドウ統合、ドッキングワークスペース、WebView2 ホスト、自己更新 |
| **レンダリング＆グラフィックス** | `unbound-gpu`, `unbound-backdrop`, `unbound-vector`, `unbound-text`, `unbound-icons`, `unbound-asset` | Vulkan 1.3 パイプライン、Acrylic/Mica/ブラー合成、解析 SDF ベクター、`cosmic-text` MTSDF テキスト、3 層 Fluent アイコン、非同期アセット配信 |
| **コア＆インタラクション** | `unbound-math`, `unbound-world`, `unbound-layout`, `unbound-input`, `unbound-anim`, `unbound-a11y`, `unbound-theme` | 数学プリミティブ、`SlotMap` ワールド、Taffy レイアウト、空間ヒットテスト＆イベントルーティング、スプリング物理、AccessKit アクセシビリティ、セマンティックテーマ |
| **ウィジェット＆キャンバス** | `unbound-widgets`, `unbound-settings`, `unbound-canvas`, `unbound-graph` | 232 種類の標準／コミュニティ／独自ウィジェット、Win11 設定デザインシステム、無限キャンバス四分木、トランザクション型ノードグラフ |
| **DevTools・ホットリロード・QA** | `unbound-devtools`, `unbound-headless`, `unbound-agent`, `unbound-mcp`, `unbound-host`, `app-guest`, `unbound-abi`, `unbound-kpi` | アプリ内 DevTools＆VRAM インスペクタ、ヘッドレス幾何検証、Agent/MCP インターフェース、プラグイン ABI＆ホットリロード、KPI テレメトリ |
| **アプリ＆ツール** | `apps/showcase`, `apps/gallery`, `tools/uipi-probe` | ウィジェットショーケース、4K KPI ベンチマークギャラリー、Windows UIPI 診断ツール |

## エコシステム

[`unbound-ui`](https://github.com/unbound-ui) オーガニゼーション内の関連オープンソースプロジェクト：

- [**unbound-3d**](https://github.com/unbound-ui/unbound-3d) — Unbound UI 向けのクロスプラットフォーム Rust + Vulkan 1.3 PBR 3D レンダリングエンジン＆3D UI ウィジェット群。
- [**unbound-installer**](https://github.com/unbound-ui/unbound-installer) — Unbound UI で構築された宣言的・デュアルモード（Win11 Fluent GUI＋サイレント CLI）Windows インストーラーフレームワーク。

## ドキュメント

- **アーキテクチャ索引**：[`docs/architecture/README.md`](../architecture/README.md) — 3 層システムアーキテクチャ、フレームライフサイクル、パフォーマンスモデル、サブシステム詳細
- **ウィジェット＆WinUI 3 パリティ一覧**：[`docs/winui3-control-inventory.md`](../winui3-control-inventory.md) — 実装済み 232 ウィジェットの全一覧とパリティ状況
- **アイコンスタイルガイド**：[`docs/icon-style-guide.md`](../icon-style-guide.md) — モノクロ／デュオトーン／マルチカラーアイコンの階層ルール
- **状態永続化ガイド**：[`docs/persistence-guide.md`](../persistence-guide.md) — スクロールおよびコントロール状態の永続化契約
- **用語集＆ADR**：[`GLOSSARY.md`](../../GLOSSARY.md) および [`docs/adr/`](../adr/)（107 件のアーキテクチャ決定記録）
- **コントリビューションガイド**：[`CONTRIBUTING.md`](../../CONTRIBUTING.md)
- **サードパーティライセンス表記**：[`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md)

## ライセンス

以下のいずれかのライセンスを選択して利用できるデュアルライセンスです：

- **MIT License**（[`LICENSE-MIT`](../../LICENSE-MIT) または <https://opensource.org/licenses/MIT>）
- **Apache License, Version 2.0**（[`LICENSE-APACHE`](../../LICENSE-APACHE) または <https://www.apache.org/licenses/LICENSE-2.0>）

明示的な別段の記載がない限り、Apache-2.0 ライセンスの定義に基づき本リポジトリに意図的に提出されたすべてのコントリビューションは、追加条件なしで上記デュアルライセンスの下で提供されるものとします。
