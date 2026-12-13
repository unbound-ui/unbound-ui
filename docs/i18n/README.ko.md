<div align="center">

# Unbound UI

**고성능 GPU 기반 Rust 데스크톱 UI 및 무한 캔버스 프레임워크.**

*핵심 설계 원칙: 프레임당 비용을 씬 규모와 무관하게 유지합니다.*

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](../../LICENSE-MIT)
[![Rust](https://img.shields.io/badge/rust-1.85%2B%20(Edition%202024)-orange.svg)](../../Cargo.toml)
[![Vulkan](https://img.shields.io/badge/Vulkan-1.3-red.svg)](../architecture/README.md)
[![Widgets](https://img.shields.io/badge/widgets-232%20implemented-brightgreen.svg)](../winui3-control-inventory.md)
[![Gate](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml/badge.svg)](https://github.com/unbound-ui/unbound-ui/actions/workflows/gate.yml)

[English](../../README.md) · [简体中文](./README.zh-CN.md) · [繁體中文](./README.zh-TW.md) · [日本語](./README.ja.md) · **한국어** · [Español](./README.es.md) · [Deutsch](./README.de.md) · [Français](./README.fr.md)

</div>

> **현재 상태 (`v0.1.0`)**: Unbound UI는 활발히 개발 중이며 아직 crates.io에 안정 버전을 배포하지 않았습니다. 커밋에 따라 API가 변경될 수 있습니다.

## 개요

Unbound UI는 **선언적 UI의 직관적인 개발 경험**과 **네이티브 Vulkan 1.3 GPU 렌더링 파이프라인의 결정론적 성능**을 결합합니다. 유휴 시 0-FPS 제로 전력 소모, 마이크로초 수준의 입력 응답, Windows 10/11 Fluent 네이티브 통합, 무한 캔버스, 서브밀리초 헤드리스 자동 검증을 제공합니다.

## 핵심 기능

- **GPU 기반 렌더링 파이프라인**: Vulkan 1.3 컴퓨트 셰이더 기반 뷰포트 컬링, 64비트 기수 정렬(Radix Sort), 멀티 드로우 인다이렉트(MDI)를 지원하며 핫 패스에서 프레임당 힙 할당 0회, 0-FPS 유휴 페이싱, 선언적 애니메이션 유지 및 부분 재렌더링을 제공합니다.
- **데이터 지향 설계 (DOD)**: `SlotMap` 기반 플랫 리테인드 토폴로지 트리와 침입형 연결 리스트에 Taffy Flexbox/Grid/Block 레이아웃과 증분 경계 레이아웃 격리를 결합했습니다.
- **232개 표준 및 고급 위젯**:
  - **110개 WinUI 3 공식 기준선 컨트롤** (기준선 로드맵 100% 달성, 1:1 픽셀 패리티 검증 도구 포함).
  - **72개 커뮤니티 생태계 확장 컨트롤** (Windows Community Toolkit 및 Windows 11 설정 디자인 시스템 포함).
  - **50개 Unbound 전용 워크벤치 위젯** (노드 그래프, 타임라인, ANSI 터미널, 코드/데이터 테이블, 가상 워터폴/그리드, 도킹 워크스페이스).
- **Windows 10/11 네이티브 통합 및 크로스 플랫폼 지원**: 보더리스 DWM Acrylic/Mica/Tabbed 배경과 내장 커스텀 타이틀바, Snap Layouts(`HTMAXBUTTON`), 둥근 모서리, IME 조합, 네이티브 파일 대화 상자, 리치 클립보드, 창 간 드래그 앤 드롭, WebView2 임베딩, Vulkan `DeviceLost` 복구 및 Linux 데스크톱 / Mesa Lavapipe 헤드리스 렌더링을 지원합니다.
- **해석적 벡터, 텍스트 및 저작권 리스크 제로 아이콘 아키텍처**: `cosmic-text` 2단계 셰이핑 캐시 + GPU MTSDF 글리프 렌더링, 해석적 SDF 2차/3차 베지어 곡선 및 원호 스트로크 프리미티브, 3계층 아이콘 시스템(`unbound-icons`: MIT Fluent UI System Icons + 런타임 DirectWrite `Segoe Fluent Icons` + Windows Shell 기본 아이콘, 비 Windows 환경에서는 결정론적 폴백).
- **무한 캔버스 & 노드 그래프 엔진**: 느슨한 선형 쿼드트리 공간 인덱싱, 청크 상대 좌표, 임계 감쇠 스프링 물리 애니메이션, 오버레이 회피 및 유휴 자동 숨김, 트랜잭션 기반 실행 취소/다시 실행.
- **DevTools, 핫 리로드 및 헤드리스 검증**: 제로 카피 GPU VRAM 인스펙터가 내장된 DevTools, 호스트/게스트 플러그인 핫 리로드, MCP 연동, 창이나 GPU 없이 레이아웃 및 기하 검사를 수행하는 순수 메모리 내 헤드리스 검증 루프.

## 최소 빠른 시작

최상위 파사드 크레이트 `unbound-ui`에 의존하고 `UnboundApp`을 구현한 뒤 `run_app`을 호출하세요. `AppConfig::default()`는 기본적으로 보더리스 커스텀 타이틀바, 시스템 테마 추적, Mica 배경을 활성화합니다(전체 예제: [`crates/unbound-ui/examples/hello_window.rs`](../../crates/unbound-ui/examples/hello_window.rs)):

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

## 쇼케이스, 갤러리 및 테스트 실행

### 사전 요구 사항

- **Rust**: `1.85+` (Edition 2024)
- **GPU**: Vulkan `1.3` 지원 드라이버 (Vulkan 장치가 없으면 GPU 통합 테스트는 자동으로 건너뜁니다)
- **태스크 러너**: [`just`](https://github.com/casey/just) 권장 (워크트리 간 빌드 큐잉 지원)

```bash
# 인터랙티브 위젯 쇼케이스 실행
just showcase

# KPI 리포트가 포함된 전체 파이프라인 갤러리 실행
just gallery -- --kpi

# 4K UHD 스트레스 벤치마크 실행
just gallery -- --kpi --4k

# 10개 단계별 예제 실행 (01 ~ 10)
just example 01_hello_counter
just example 10_win11_native_desktop_shell

# 모든 예제의 헤드리스 자가 점검 스위트 실행
just test-examples

# 전체 워크스페이스 단위 테스트 및 GPU 통합 테스트 실행
just test
```

개별 Cargo 명령 실행 시 큐 래퍼를 통해 실행하세요:

```bash
just q-run cargo run -p showcase
just q-run cargo run -p gallery -- --kpi
just q-run cargo nextest run --workspace
just q-bench <command>
```

## 워크스페이스 아키텍처 (31 Crates + 2 Apps)

| 계층 | Crates | 역할 |
| --- | --- | --- |
| **파사드 & 앱 런타임** | `unbound-ui`, `unbound-app`, `unbound-platform`, `unbound-workspace`, `unbound-webview`, `unbound-updater` | 통합 앱 진입점(`UnboundApp`), Win32/Linux 윈도우 통합, 도킹 워크스페이스, WebView2 호스팅, 자체 업데이트 |
| **렌더링 & 그래픽스** | `unbound-gpu`, `unbound-backdrop`, `unbound-vector`, `unbound-text`, `unbound-icons`, `unbound-asset` | Vulkan 1.3 GPU 파이프라인, Acrylic/Mica/블러 합성, 해석적 SDF 벡터, `cosmic-text` MTSDF 텍스트, 3계층 Fluent 아이콘, 비동기 에셋 스트리밍 |
| **코어 & 인터랙션** | `unbound-math`, `unbound-world`, `unbound-layout`, `unbound-input`, `unbound-anim`, `unbound-a11y`, `unbound-theme` | 수학 프리미티브, `SlotMap` 월드, Taffy 레이아웃, 공간 히트 테스트 & 이벤트 라우팅, 스프링 물리, AccessKit 접근성, 시맨틱 테마 토큰 |
| **위젯 & 캔버스** | `unbound-widgets`, `unbound-settings`, `unbound-canvas`, `unbound-graph` | 232개 표준/커뮤니티/전용 위젯, Win11 설정 디자인 시스템, 무한 캔버스 쿼드트리, 트랜잭션 노드 그래프 |
| **DevTools, 핫 리로드 & QA** | `unbound-devtools`, `unbound-headless`, `unbound-agent`, `unbound-mcp`, `unbound-host`, `app-guest`, `unbound-abi`, `unbound-kpi` | 앱 내 DevTools 및 VRAM 인스펙터, 헤드리스 기하 검증, Agent/MCP 인터페이스, 플러그인 ABI & 핫 리로드, KPI 텔레메트리 |
| **앱 & 도구** | `apps/showcase`, `apps/gallery`, `tools/uipi-probe` | 위젯 쇼케이스, 4K KPI 벤치마크 갤러리, Windows UIPI 진단 도구 |

## 생태계

[`unbound-ui`](https://github.com/unbound-ui) 조직의 다른 오픈소스 프로젝트:

- [**unbound-3d**](https://github.com/unbound-ui/unbound-3d) — Unbound UI와 통합되는 크로스 플랫폼 Rust + Vulkan 1.3 PBR 3D 렌더링 엔진 및 3D UI 위젯 스위트.
- [**unbound-installer**](https://github.com/unbound-ui/unbound-installer) — Unbound UI로 구축된 선언적 듀얼 모드(Win11 Fluent GUI + 무인 CLI) 독립 실행형 Windows 설치 프레임워크.

## 문서

- **아키텍처 인덱스**: [`docs/architecture/README.md`](../architecture/README.md) — 3계층 시스템 아키텍처, 프레임 수명 주기, 성능 모델 및 하위 시스템 가이드
- **위젯 & WinUI 3 패리티 인벤토리**: [`docs/winui3-control-inventory.md`](../winui3-control-inventory.md) — 구현된 232개 위젯 전체 목록 및 패리티 현황
- **아이콘 스타일 가이드**: [`docs/icon-style-guide.md`](../icon-style-guide.md) — 단색, 듀오톤 및 멀티컬러 아이콘 계층 규칙
- **상태 영속화 가이드**: [`docs/persistence-guide.md`](../persistence-guide.md) — 스크롤 및 컨트롤 상태 영속화 계약
- **도메인 용어집 & ADR**: [`GLOSSARY.md`](../../GLOSSARY.md) 및 [`docs/adr/`](../adr/) (아키텍처 결정 기록 107건)
- **기여 가이드**: [`CONTRIBUTING.md`](../../CONTRIBUTING.md)
- **서드파티 고지**: [`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md)

## 라이선스

다음 두 라이선스 중 하나를 선택하여 사용할 수 있는 듀얼 라이선스입니다:

- **MIT License** ([`LICENSE-MIT`](../../LICENSE-MIT) 또는 <https://opensource.org/licenses/MIT>)
- **Apache License, Version 2.0** ([`LICENSE-APACHE`](../../LICENSE-APACHE) 또는 <https://www.apache.org/licenses/LICENSE-2.0>)

명시적으로 달리 밝히지 않는 한, Apache-2.0 라이선스에 정의된 대로 본 저장소에 포함되도록 의도적으로 제출된 모든 기여는 추가 약관이나 조건 없이 위와 동일하게 듀얼 라이선스로 배포됩니다.
