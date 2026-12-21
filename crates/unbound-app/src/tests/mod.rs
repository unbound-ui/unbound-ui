//! lang-allow: 中文注释与文档
//! 从 `lib.rs` 迁出的 `unbound-app` 核心单元测试模块。

use crate::*;
    use super::*;
    use unbound_gpu::CLIP_NONE;
    use unbound_math::Vec2;
use crate::ui_key;
    use crate::video::{VideoSurfaceDesc, VideoSurfaceHandle};
    use crate::video::VideoSurfaceState;
    use crate::workspace_shell::WORKSPACE_CONTENT_OVERLAY_NODE_KEY;
    use unbound_gpu::{
        CompareColorMap, CompareDiffOp, CompareDiffParams, CompareMode, ExternalTextureFilter,
        ImageChannelMask,
    };
    use unbound_widgets::procedural_grid::ProceduralGridDesc;
    use unbound_input::{FocusCause, FocusId, FocusScope, ScopeId};
    use unbound_platform::WindowBackdropMaterial;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use rustc_hash::{FxHashMap, FxHashSet};
    use unbound_abi::{Dim, LayerTier, NodeFlags, PORTAL_Z_BASE, RawNodeDesc};
    use unbound_gpu::atlas::AtlasUpload;
    use unbound_layout::LayoutStats;
    use unbound_math::Rect;
    use unbound_text::{GlyphCache, TextEngine, TextStyle};
    use unbound_theme::ThemeKind;
    use unbound_widgets::alert::AlertDesc;
    use unbound_widgets::badge::BadgeDesc;
    use unbound_widgets::button::ButtonDesc;
    use unbound_widgets::checkbox::CheckboxDesc;
    use unbound_widgets::slider::SliderDesc;
    use unbound_widgets::switch::SwitchDesc;
    use unbound_widgets::{ControlState, WidgetOutput};
    use unbound_world::NodeId;

    struct DummyApp;
    impl Application for DummyApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, _view: &mut crate::ViewBuilder<'_>) {}
    }

    #[test]
    fn runtime_internal_backdrop_intent_roundtrip() {
        let mut runtime = AppRuntime::new(DummyApp, Vec2::new(800.0, 600.0));
        assert_eq!(runtime.backdrop_intent(), AppearanceIntent::Material(None));

        runtime.set_backdrop(Some(WindowBackdropMaterial::Mica));
        assert_eq!(
            runtime.backdrop_intent(),
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica))
        );

        let tint = 0xCCD07800;
        runtime.set_accent_tint(tint);
        assert_eq!(runtime.backdrop(), None);
        assert_eq!(
            runtime.backdrop_intent(),
            AppearanceIntent::AccentTint(tint)
        );

        let sel = unbound_backdrop::BackdropSelection::new(
            unbound_backdrop::MaterialKind::MicaAlt,
            unbound_backdrop::BackdropSource::Native,
        );
        runtime.set_backdrop_selection(sel);
        assert_eq!(runtime.backdrop(), None);
        assert_eq!(
            runtime.backdrop_intent(),
            AppearanceIntent::Selection {
                selection: sel,
                accent_tint: None,
            }
        );

        runtime.set_backdrop_intent(AppearanceIntent::Material(Some(
            WindowBackdropMaterial::Acrylic,
        )));
        assert_eq!(
            runtime.backdrop_intent(),
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Acrylic))
        );
        assert_eq!(runtime.backdrop(), Some(WindowBackdropMaterial::Acrylic));

        assert_eq!(runtime.backdrop_strength(), 1.0);
        runtime.set_backdrop_strength(0.35);
        assert!((runtime.backdrop_strength() - 0.35).abs() < 1e-6);
        assert!((runtime.context().backdrop_strength() - 0.35).abs() < 1e-6);
        runtime.set_backdrop_strength(f32::NAN);
        assert_eq!(runtime.backdrop_strength(), 1.0);
        runtime.set_backdrop_strength(-0.2);
        assert_eq!(runtime.backdrop_strength(), 0.0);
        runtime.set_backdrop_strength(1.8);
        assert_eq!(runtime.backdrop_strength(), 1.0);
    }

    #[test]
    fn app_context_set_backdrop_strength_propagates_from_init_and_reduce() {
        struct StrengthApp;
        impl Application for StrengthApp {
            type State = ();
            fn init(&mut self, ctx: &mut AppContext) {
                ctx.set_backdrop(Some(WindowBackdropMaterial::Mica));
                ctx.set_backdrop_strength(0.6);
            }
            fn reduce(
                &mut self,
                _state: &mut (),
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Custom { id: 42, .. } = event {
                    ctx.set_backdrop_strength(0.25);
                    return EventOutcome::new(DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &(), _view: &mut crate::ViewBuilder<'_>) {}
        }

        let mut runtime = AppRuntime::new(StrengthApp, Vec2::new(800.0, 600.0));
        assert!((runtime.backdrop_strength() - 0.6).abs() < 1e-6);
        let _ = runtime.dispatch(AppEvent::Custom {
            id: 42,
            payload: String::new(),
        });
        assert!((runtime.backdrop_strength() - 0.25).abs() < 1e-6);
        assert!((runtime.context().backdrop_strength() - 0.25).abs() < 1e-6);
    }

    #[test]
    fn frame_report_drains_external_texture_ops_in_order() {
        struct EmptyApp;
        impl Application for EmptyApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
        }

        let mut rt = AppRuntime::new(EmptyApp, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);

        let handle = rt
            .asset_hub_mut()
            .upload_external_rgba8(2, 2, true, vec![200u8; 16]);
        let report1 = rt.frame(0.0);
        assert_eq!(report1.external_texture_ops.len(), 1);
        assert!(matches!(
            report1.external_texture_ops[0],
            ExternalTextureOp::Upload { handle: h, width: 2, height: 2, srgb: true, .. } if h == handle
        ));

        rt.asset_hub_mut()
            .commit_external_texture_slot(handle, Ok(50));
        assert_eq!(
            rt.asset_hub().external_texture_slot(handle),
            Some((50, 2, 2))
        );

        assert!(
            rt.asset_hub_mut()
                .update_external_rgba8(handle, 2, 2, vec![100u8; 16])
        );
        assert!(rt.asset_hub_mut().release_external_texture(handle));
        let report2 = rt.frame(0.0);
        assert_eq!(
            report2.external_texture_ops,
            vec![ExternalTextureOp::Release { handle }]
        );

        let cancelled = rt
            .asset_hub_mut()
            .upload_external_rgba8(2, 2, false, vec![9u8; 16]);
        assert!(rt.asset_hub_mut().release_external_texture(cancelled));
        let report3 = rt.frame(0.0);
        assert!(report3.external_texture_ops.is_empty());
    }

    #[test]
    fn frame_report_drains_managed_external_texture_ops_in_order() {
        struct EmptyApp;
        impl Application for EmptyApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
        }

        let mut rt = AppRuntime::new(EmptyApp, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);

        let desc = unbound_gpu::ManagedExternalTextureDesc::new_with_format(
            2,
            2,
            unbound_gpu::frame::ExternalTextureFormat::R32Float,
        );
        let handle = rt
            .asset_hub_mut()
            .upload_external_texture(desc, vec![0u8; 16]);
        let logic_report = rt.step_logic_frame(0.0);
        // `step_logic_frame` 无 GPU 消费方，会将本帧产生的通用外部纹理操作暂存到
        // `deferred_managed_external_texture_ops`，留待下一次真正渲染帧 `frame()` 排空。
        assert!(logic_report.managed_external_texture_ops.is_empty());
        assert_eq!(rt.deferred_managed_external_texture_ops.len(), 1);
        assert!(matches!(
            rt.deferred_managed_external_texture_ops[0],
            ManagedExternalTextureOp::Upload { handle: h, .. } if h == handle
        ));

        let report1 = rt.frame(0.0);
        assert_eq!(report1.managed_external_texture_ops.len(), 1);
        assert!(matches!(
            report1.managed_external_texture_ops[0],
            ManagedExternalTextureOp::Upload { handle: h, .. } if h == handle
        ));

        rt.asset_hub_mut()
            .commit_external_texture_slot(handle, Ok(51));
        assert!(
            rt.asset_hub_mut()
                .update_external_texture(handle, desc, vec![1u8; 16])
        );
        assert!(rt.asset_hub_mut().release_external_texture(handle));
        let report2 = rt.frame(0.0);
        assert_eq!(
            report2.managed_external_texture_ops,
            vec![ManagedExternalTextureOp::Release { handle }]
        );

        let report3 = rt.frame(0.0);
        assert!(report3.managed_external_texture_ops.is_empty());
    }

    #[test]
    fn desktop_widgets_emit_primitives_and_semantics() {
        use unbound_widgets::{
            AddressBarDesc, AddressBarState, Command, CommandPaletteDesc, CommandPaletteState,
            ContextMenuState, ImageDesc, MenuDesc, MenuItem, MinimapDesc, MinimapItem, ObjectFit,
            TreeViewDesc, TreeViewState,
        };
        use unbound_world::TreeRow;

        struct DesktopWidgetsApp {
            ext_handle: Option<ExternalTextureHandle>,
            tree_state: RefCell<TreeViewState>,
            address_state: AddressBarState,
            menu_state: ContextMenuState,
            palette_state: CommandPaletteState,
        }
        impl Application for DesktopWidgetsApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.column(1, |col| {
                    col.image(
                        10,
                        ImageDesc::new(Rect::new(0.0, 0.0, 64.0, 64.0), Vec2::new(64.0, 64.0), 0),
                    );
                    if let Some(h) = self.ext_handle {
                        col.image_external(11, h, Vec2::new(80.0, 60.0), ObjectFit::Contain);
                    }
                    col.tree_view(
                        12,
                        TreeViewDesc::new(Rect::new(0.0, 0.0, 220.0, 120.0)),
                        &mut self.tree_state.borrow_mut(),
                    );
                    col.address_bar(
                        13,
                        AddressBarDesc::new(
                            Rect::new(0.0, 0.0, 300.0, 32.0),
                            vec!["root".into(), "docs".into()],
                        ),
                        &self.address_state,
                    );
                    col.minimap(
                        15,
                        MinimapDesc::new(
                            Rect::new(0.0, 0.0, 140.0, 100.0),
                            Rect::new(0.0, 0.0, 1000.0, 1000.0),
                            Rect::new(100.0, 100.0, 200.0, 200.0),
                        ),
                        &[MinimapItem {
                            bounds: Rect::new(50.0, 50.0, 100.0, 80.0),
                            token: unbound_theme::Token::PRIMARY,
                        }],
                    );
                    col.button(
                        16,
                        ButtonDesc::new(Rect::new(10.0, 10.0, 80.0, 32.0), "Anchor"),
                    );
                    col.flyout_simple(
                        17,
                        FlyoutDesc::anchored(16, unbound_widgets::Placement::BottomStart)
                            .with_sizing(FlyoutSizing::fixed(160.0, 90.0)),
                        |p| {
                            p.text_primary(18, "Popover Body", 13.0, 400);
                        },
                    );
                    col.context_menu(
                        19,
                        MenuDesc::new(
                            Rect::new(0.0, 0.0, 160.0, 80.0),
                            vec![MenuItem::action("Copy"), MenuItem::action("Paste")],
                        ),
                        &self.menu_state,
                    );
                    col.command_palette(
                        20,
                        CommandPaletteDesc::new(Rect::new(200.0, 80.0, 480.0, 300.0)),
                        &self.palette_state,
                    );
                });
            }
        }

        let mut tree = TreeViewState::new(28.0);
        let roots = vec![TreeRow::new(1001, 0, false)];
        tree.rebuild(&roots, |_| Vec::new());

        let mut menu_state = ContextMenuState::new();
        menu_state.open_at(Vec2::new(120.0, 120.0), 16, None);
        let mut palette_state =
            CommandPaletteState::new(vec![Command::new(3001, "Open File", "File")]);
        palette_state.open();

        let app = DesktopWidgetsApp {
            ext_handle: None,
            tree_state: RefCell::new(tree),
            address_state: AddressBarState::new(),
            menu_state,
            palette_state,
        };
        let mut rt = AppRuntime::new(app, Vec2::new(1200.0, 800.0));
        let ext_h =
            rt.asset_hub_mut()
                .upload_external_rgba8(16, 16, true, vec![255u8; 16 * 16 * 4]);
        rt.application_mut().ext_handle = Some(ext_h);
        rt.invalidate();

        let report_pending = rt.frame(0.0);
        assert!(report_pending.primitives > 0);
        assert!(!rt.semantics().is_empty());
        let pending_rect = rt.widget_rect(11).expect("external image laid out");
        assert_eq!(pending_rect.size, Vec2::new(80.0, 60.0));
        assert!(
            !rt.scene()
                .primitives
                .iter()
                .any(|p| p.border_token_or_tex == 55)
        );

        rt.asset_hub_mut()
            .commit_external_texture_slot(ext_h, Ok(55));
        let _ = rt.frame(0.0);
        let ready_rect = rt.widget_rect(11).expect("external image still laid out");
        assert_eq!(ready_rect.size, pending_rect.size);
        assert!(
            rt.scene()
                .primitives
                .iter()
                .any(|p| p.border_token_or_tex == 55)
        );
    }

    #[test]
    fn virtual_list_and_virtual_masonry_only_build_visible_plus_overscan() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use unbound_widgets::{
            VariableVirtualList, VirtualMasonryDesc, virtual_masonry::MasonryItem,
        };

        struct VirtApp {
            list: VariableVirtualList,
            masonry_items: Vec<MasonryItem>,
            list_calls: Arc<AtomicUsize>,
            masonry_calls: Arc<AtomicUsize>,
            last_list_first: Arc<AtomicUsize>,
        }
        impl Application for VirtApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                self.list_calls.store(0, Ordering::SeqCst);
                self.masonry_calls.store(0, Ordering::SeqCst);
                self.last_list_first.store(usize::MAX, Ordering::SeqCst);
                v.virtual_list(
                    100,
                    &self.list,
                    2,
                    LayoutTransitionConfig::new(),
                    |idx| idx as u64 + 1,
                    |row, idx, _| {
                        let prev = self.last_list_first.load(Ordering::SeqCst);
                        if idx < prev {
                            self.last_list_first.store(idx, Ordering::SeqCst);
                        }
                        self.list_calls.fetch_add(1, Ordering::SeqCst);
                        row.spacer(mix_key(1000, idx as u64));
                    },
                );
                v.virtual_masonry(
                    200,
                    VirtualMasonryDesc::new(Rect::new(0.0, 0.0, 400.0, 400.0), 4).gap(0.0),
                    &self.masonry_items,
                    100.0,
                    |cell, idx, _| {
                        self.masonry_calls.fetch_add(1, Ordering::SeqCst);
                        cell.spacer(mix_key(2000, idx as u64));
                    },
                );
            }
        }

        let list_calls = Arc::new(AtomicUsize::new(0));
        let masonry_calls = Arc::new(AtomicUsize::new(0));
        let last_list_first = Arc::new(AtomicUsize::new(usize::MAX));
        let masonry_items: Vec<MasonryItem> = (0..10_000)
            .map(|i| MasonryItem {
                id: i as u64 + 1,
                aspect_ratio: 1.0,
            })
            .collect();
        let app = VirtApp {
            list: VariableVirtualList::new(10_000, 40.0),
            masonry_items,
            list_calls: Arc::clone(&list_calls),
            masonry_calls: Arc::clone(&masonry_calls),
            last_list_first: Arc::clone(&last_list_first),
        };
        let mut rt = AppRuntime::new(app, Vec2::new(400.0, 400.0));
        let _ = rt.frame(0.0);
        assert_eq!(list_calls.load(Ordering::SeqCst), 12);
        assert_eq!(last_list_first.load(Ordering::SeqCst), 0);
        let m_count = masonry_calls.load(Ordering::SeqCst);
        assert!(
            (20..=24).contains(&m_count),
            "unexpected masonry calls: {m_count}"
        );

        rt.with_state::<unbound_widgets::ScrollState, _>(100, |st| {
            let desc = unbound_widgets::ScrollViewDesc::new(
                Rect::new(0.0, 0.0, 400.0, 400.0),
                Vec2::new(400.0, 400_000.0),
            );
            st.jump_to(&desc, Vec2::new(0.0, 2000.0));
        });
        rt.invalidate();
        let _ = rt.frame(0.0);
        assert_eq!(last_list_first.load(Ordering::SeqCst), 48);
        assert_eq!(list_calls.load(Ordering::SeqCst), 14);
    }

    #[test]
    fn virtual_list_fixed_with_mounts_bounded_nodes_for_hundred_thousand_items() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use unbound_abi::Edges;
        use unbound_widgets::{ButtonDesc, FixedVirtualList, ScrollBarStyle, ScrollBarVisibility};

        struct FixedVirtApp {
            list: FixedVirtualList,
            calls: Arc<AtomicUsize>,
            first_idx: Arc<AtomicUsize>,
            last_idx: Arc<AtomicUsize>,
        }
        impl Application for FixedVirtApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                self.calls.store(0, Ordering::SeqCst);
                self.first_idx.store(usize::MAX, Ordering::SeqCst);
                self.last_idx.store(0, Ordering::SeqCst);
                let mut layout = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0));
                layout.flex_shrink = 0.0;
                v.virtual_list_fixed_with(
                    300,
                    layout,
                    &self.list,
                    ScrollBarVisibility::Auto,
                    ScrollBarStyle::DEFAULT,
                    2,
                    LayoutTransitionConfig::new(),
                    |idx| idx as u64 + 1,
                    |row, idx, item_rect| {
                        self.first_idx.fetch_min(idx, Ordering::SeqCst);
                        self.last_idx.fetch_max(idx, Ordering::SeqCst);
                        self.calls.fetch_add(1, Ordering::SeqCst);
                        row.button(
                            mix_key(3000, idx as u64),
                            ButtonDesc::new(
                                Rect::new(0.0, 0.0, item_rect.width(), item_rect.height()),
                                "Row",
                            ),
                        );
                    },
                );
            }
        }

        let list = FixedVirtualList::new(100_000, 36.0)
            .with_gap(4.0)
            .with_padding(Edges::all(8.0));
        let calls = Arc::new(AtomicUsize::new(0));
        let first_idx = Arc::new(AtomicUsize::new(usize::MAX));
        let last_idx = Arc::new(AtomicUsize::new(0));
        let app = FixedVirtApp {
            list,
            calls: Arc::clone(&calls),
            first_idx: Arc::clone(&first_idx),
            last_idx: Arc::clone(&last_idx),
        };
        let mut rt = AppRuntime::new(app, Vec2::new(400.0, 400.0));
        let _ = rt.frame(0.0);
        assert_eq!(first_idx.load(Ordering::SeqCst), 0);
        assert_eq!(last_idx.load(Ordering::SeqCst), 11);
        assert_eq!(calls.load(Ordering::SeqCst), 12);
        assert!(
            rt.world().len() <= 64,
            "mounted node count should stay bounded, got {}",
            rt.world().len()
        );

        let target_y = list.scroll_offset_for_index(50_000, 400.0);
        let expected = list.visible_range(target_y, 400.0, 2);
        rt.with_state::<unbound_widgets::ScrollState, _>(300, |st| {
            let desc = unbound_widgets::ScrollViewDesc::new(
                Rect::new(0.0, 0.0, 400.0, 400.0),
                Vec2::new(400.0, list.total_height()),
            );
            st.jump_to(&desc, Vec2::new(0.0, target_y));
        });
        rt.invalidate();
        let _ = rt.frame(0.0);
        assert_eq!(first_idx.load(Ordering::SeqCst), expected.start);
        assert_eq!(last_idx.load(Ordering::SeqCst), expected.end - 1);
        assert_eq!(calls.load(Ordering::SeqCst), expected.len());
        assert!(
            rt.world().len() <= 64,
            "mounted node count after scroll should stay bounded, got {}",
            rt.world().len()
        );
    }

    #[test]
    fn virtual_list_fixed_in_flex_grow_column_bounds_viewport_and_scrolls_down() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use unbound_widgets::{ButtonDesc, FixedVirtualList};

        const LIST_KEY: u64 = 4201;
        struct NestedFlexVirtApp {
            list: FixedVirtualList,
            calls: Arc<AtomicUsize>,
        }
        impl Application for NestedFlexVirtApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                self.calls.store(0, Ordering::SeqCst);
                let root = RawNodeDesc::container()
                    .width(Dim::px(400.0))
                    .height(Dim::px(400.0))
                    .column();
                v.container(4200, root, |outer| {
                    let mut flex_col = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::fr(1.0))
                        .column();
                    flex_col.flex_grow = 1.0;
                    outer.container(4202, flex_col, |inner| {
                        inner.virtual_list_fixed(
                            LIST_KEY,
                            &self.list,
                            LayoutTransitionConfig::new(),
                            |idx| idx as u64 + 1,
                            |row, idx, item_rect| {
                                self.calls.fetch_add(1, Ordering::SeqCst);
                                row.button(
                                    mix_key(4300, idx as u64),
                                    ButtonDesc::new(
                                        Rect::new(0.0, 0.0, item_rect.width(), item_rect.height()),
                                        "Row",
                                    ),
                                );
                            },
                        );
                    });
                });
            }
        }

        // 200 行 × 32px = 6400px，远大于 400px 视口。
        let list = FixedVirtualList::new(200, 32.0);
        let calls = Arc::new(AtomicUsize::new(0));
        let app = NestedFlexVirtApp {
            list,
            calls: Arc::clone(&calls),
        };
        let mut rt = AppRuntime::new(app, Vec2::new(400.0, 400.0));
        let _ = rt.frame(0.0);

        let list_rect = rt
            .widget_rect(LIST_KEY)
            .expect("virtual_list_fixed scroll node must have laid out rect");
        assert!(
            list_rect.height() <= 400.5,
            "virtual_list_fixed viewport height should be bounded by parent (<= 400px), got {}",
            list_rect.height()
        );
        assert!(
            calls.load(Ordering::SeqCst) < 40,
            "expected only visible window rows to be built, got {}",
            calls.load(Ordering::SeqCst)
        );

        let _ = rt.wheel(Vec2::new(200.0, 200.0), Vec2::new(0.0, -3.0));
        let _ = rt.frame(0.0);
        let scroll_y =
            rt.with_state::<unbound_widgets::ScrollState, _>(LIST_KEY, |st| st.offset().y);
        assert!(
            scroll_y > 0.0,
            "downward wheel inside flex_grow column must advance scroll_y > 0, got {scroll_y}"
        );
    }

    #[test]
    fn overlay_layer_z_places_tooltip_in_topmost_and_shares_popup_stack_order() {
        use unbound_abi::LayerTier;
        use unbound_widgets::overlay::OverlayKind;

        let win_overlay = ViewBuilder::resolve_layer_tier_z(OverlayKind::WindowOverlay, 0);
        let menu_first = ViewBuilder::resolve_layer_tier_z(OverlayKind::Menu, 0);
        let popover_later = ViewBuilder::resolve_layer_tier_z(OverlayKind::Popover, 5);
        let hover_preview = ViewBuilder::resolve_layer_tier_z(OverlayKind::HoverPreview, 0);
        let toast_any = ViewBuilder::resolve_layer_tier_z(OverlayKind::Toast, 0);
        let modal_any = ViewBuilder::resolve_layer_tier_z(OverlayKind::Modal, 0);
        let tooltip_any = ViewBuilder::resolve_layer_tier_z(OverlayKind::Tooltip, 0);

        assert_eq!(LayerTier::classify(win_overlay), LayerTier::GlobalIsland);
        assert_eq!(LayerTier::classify(menu_first), LayerTier::TransientPopup);
        assert_eq!(
            LayerTier::classify(popover_later),
            LayerTier::TransientPopup
        );
        assert_eq!(LayerTier::classify(hover_preview), LayerTier::GlobalNotice);
        assert_eq!(LayerTier::classify(toast_any), LayerTier::GlobalNotice);
        assert_eq!(LayerTier::classify(modal_any), LayerTier::ModalStack);
        assert_eq!(LayerTier::classify(tooltip_any), LayerTier::TopMost);
        assert_eq!(hover_preview, LayerTier::GLOBAL_NOTICE_BASE);
        assert_eq!(tooltip_any, LayerTier::TOP_MOST_TOOLTIP_BASE);
        assert!(
            popover_later > menu_first,
            "nested/later Popover(idx=5, z={popover_later}) must sit above earlier Menu(idx=0, z={menu_first})"
        );
        assert!(
            tooltip_any > modal_any
                && modal_any > hover_preview
                && hover_preview > popover_later
                && menu_first > win_overlay
                && win_overlay > LayerTier::FLOW_MAX,
            "global overlay Z total order violated: tooltip={tooltip_any}, modal={modal_any}, hover_preview={hover_preview}, popover={popover_later}, menu={menu_first}, window_overlay={win_overlay}"
        );
    }

    #[test]
    fn concurrent_overlay_layer_and_flyout_simple_share_allocator_without_interleaving() {
        use unbound_abi::LayerTier;
        use unbound_widgets::overlay::OverlayEntry;

        struct ConcurrentTransientApp {
            overlay_first: bool,
        }
        impl Application for ConcurrentTransientApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.button(
                    10,
                    ButtonDesc::new(Rect::new(20.0, 20.0, 80.0, 30.0), "Anchor"),
                );
                let draw_overlay = |ui: &mut ViewBuilder<'_>| {
                    let bounds = Rect::new(320.0, 120.0, 180.0, 80.0);
                    ui.overlay_layer(
                        60,
                        OverlayEntry::popover(
                            60,
                            unbound_widgets::overlay::OverlayAnchor::Mounted(
                                unbound_widgets::overlay::MountedKey::from_raw(10),
                            ),
                            bounds,
                        ),
                        |o| {
                            o.button(
                                61,
                                ButtonDesc::new(
                                    Rect::new(324.0, 124.0, 160.0, 36.0),
                                    "Overlay Action",
                                ),
                            );
                        },
                    );
                };
                let draw_flyout = |ui: &mut ViewBuilder<'_>| {
                    ui.flyout_simple(
                        51,
                        FlyoutDesc::floating(Vec2::new(40.0, 120.0), 180.0)
                            .with_sizing(FlyoutSizing::fixed(180.0, 80.0)),
                        |p| {
                            p.button(
                                52,
                                ButtonDesc::new(Rect::new(0.0, 0.0, 160.0, 36.0), "Flyout Action"),
                            );
                        },
                    );
                };
                if self.overlay_first {
                    draw_overlay(v);
                    draw_flyout(v);
                } else {
                    draw_flyout(v);
                    draw_overlay(v);
                }
            }
        }

        for overlay_first in [true, false] {
            let mut rt = AppRuntime::new(
                ConcurrentTransientApp { overlay_first },
                Vec2::new(800.0, 600.0),
            );
            let _ = rt.frame(0.0);

            let overlay_node = *rt
                .node_keys
                .get(&60)
                .expect("declarative overlay_layer root node must exist");
            let flyout_node = *rt
                .node_keys
                .get(&51)
                .expect("flyout_simple root node must exist");
            let overlay_z =
                u16::try_from(rt.world.get(overlay_node).unwrap().desc.z_index).unwrap();
            let flyout_z = u16::try_from(rt.world.get(flyout_node).unwrap().desc.z_index).unwrap();

            assert_eq!(LayerTier::classify(overlay_z), LayerTier::TransientPopup);
            assert_eq!(LayerTier::classify(flyout_z), LayerTier::TransientPopup);
            assert_ne!(
                overlay_z, flyout_z,
                "overlay_first={overlay_first}: overlay_layer and flyout_simple must not share the same Z base ({overlay_z})"
            );

            let (expected_low, expected_high) = (
                LayerTier::TRANSIENT_POPUP_BASE,
                LayerTier::TRANSIENT_POPUP_BASE + LayerTier::TRANSIENT_POPUP_STRIDE,
            );
            if overlay_first {
                assert_eq!(overlay_z, expected_low);
                assert_eq!(flyout_z, expected_high);
            } else {
                assert_eq!(flyout_z, expected_low);
                assert_eq!(overlay_z, expected_high);
            }

            let overlay_rect = Rect::new(310.0, 110.0, 200.0, 100.0);
            let flyout_rect = Rect::new(30.0, 110.0, 200.0, 100.0);
            let mut overlay_zs = Vec::new();
            let mut flyout_zs = Vec::new();
            for prim in &rt.collector.primitives {
                let z = (prim.z_and_opacity >> 16) as u16;
                if LayerTier::classify(z) != LayerTier::TransientPopup {
                    continue;
                }
                let center = Vec2::new(
                    prim.local_pos[0] + prim.size[0] * 0.5,
                    prim.local_pos[1] + prim.size[1] * 0.5,
                );
                if overlay_rect.contains_point(center) {
                    overlay_zs.push(z);
                } else if flyout_rect.contains_point(center) {
                    flyout_zs.push(z);
                }
            }
            assert!(
                !overlay_zs.is_empty(),
                "overlay_first={overlay_first}: expected overlay_layer primitives"
            );
            assert!(
                !flyout_zs.is_empty(),
                "overlay_first={overlay_first}: expected flyout_simple primitives"
            );

            let overlay_min = *overlay_zs.iter().min().unwrap();
            let overlay_max = *overlay_zs.iter().max().unwrap();
            let flyout_min = *flyout_zs.iter().min().unwrap();
            let flyout_max = *flyout_zs.iter().max().unwrap();
            assert!(
                overlay_min >= overlay_z
                    && overlay_max < overlay_z + LayerTier::TRANSIENT_POPUP_STRIDE,
                "overlay_first={overlay_first}: overlay_layer primitives escaped envelope [{overlay_z}, {}): {overlay_zs:?}",
                overlay_z + LayerTier::TRANSIENT_POPUP_STRIDE
            );
            assert!(
                flyout_min >= flyout_z && flyout_max < flyout_z + LayerTier::TRANSIENT_POPUP_STRIDE,
                "overlay_first={overlay_first}: flyout_simple primitives escaped envelope [{flyout_z}, {}): {flyout_zs:?}",
                flyout_z + LayerTier::TRANSIENT_POPUP_STRIDE
            );
            if overlay_first {
                assert!(
                    overlay_max < flyout_min,
                    "overlay_first=true: overlay_layer max z ({overlay_max}) interleaved with flyout_simple min z ({flyout_min})"
                );
            } else {
                assert!(
                    flyout_max < overlay_min,
                    "overlay_first=false: flyout_simple max z ({flyout_max}) interleaved with overlay_layer min z ({overlay_min})"
                );
            }
        }
    }

    #[test]
    fn overlay_layer_and_popover_dismiss_on_outside_click_escape_and_anchor_removal() {
        use unbound_widgets::overlay::OverlayEntry;

        struct OverlayApp {
            show_anchor: bool,
            show_second: bool,
        }
        impl Application for OverlayApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                if self.show_anchor {
                    v.button(
                        50,
                        ButtonDesc::new(Rect::new(20.0, 20.0, 80.0, 30.0), "Anchor"),
                    );
                }
                v.flyout_simple(
                    51,
                    FlyoutDesc::anchored(50, unbound_widgets::Placement::BottomStart)
                        .with_sizing(FlyoutSizing::fixed(150.0, 80.0)),
                    |p| {
                        p.spacer(52);
                    },
                );
                if self.show_second {
                    v.overlay_layer(
                        60,
                        OverlayEntry::popover(
                            60,
                            unbound_widgets::overlay::OverlayAnchor::Mounted(
                                unbound_widgets::overlay::MountedKey::from_raw(50),
                            ),
                            Rect::new(300.0, 100.0, 120.0, 60.0),
                        ),
                        |o| {
                            o.spacer(61);
                        },
                    );
                }
            }
        }

        let mut rt = AppRuntime::new(
            OverlayApp {
                show_anchor: true,
                show_second: true,
            },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt.frame(0.0);
        assert!(rt.overlays().stack().contains(51));
        assert!(rt.overlays().stack().contains(60));

        rt.key(AppKey::Escape, true, Modifiers::default());
        let _ = rt.frame(0.0);
        assert!(!rt.overlays().stack().contains(60));
        assert!(rt.overlays().stack().contains(51));

        rt.pointer_down(Vec2::new(750.0, 550.0), PointerButton::Left);
        let _ = rt.frame(0.0);
        assert!(!rt.overlays().stack().contains(51));

        rt.overlays_mut().clear_dismissed(51);
        rt.invalidate();
        let _ = rt.frame(0.0);
        assert!(rt.overlays().stack().contains(51));

        rt.application_mut().show_anchor = false;
        rt.invalidate();
        let _ = rt.frame(0.0);
        assert!(!rt.overlays().stack().contains(51));
    }

    #[test]
    fn outbound_file_drag_command_cancels_pointer_and_delivers_outcome() {
        use std::path::PathBuf;
        use unbound_platform::{OutboundFileDragOutcome, OutboundFileDragRequest};

        struct DragApp {
            outcomes: Vec<OutboundFileDragOutcome>,
        }
        impl Application for DragApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), event: AppEvent, _: &mut AppContext) -> EventOutcome {
                if let AppEvent::ExternalFileDragFinished(outcome) = event {
                    self.outcomes.push(outcome);
                    return EventOutcome::new(DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.button(1, ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 40.0), "Drag"));
            }
        }

        let mut rt = AppRuntime::new(
            DragApp {
                outcomes: Vec::new(),
            },
            Vec2::new(400.0, 300.0),
        );
        let _ = rt.frame(0.0);
        rt.pointer_down(Vec2::new(20.0, 20.0), PointerButton::Left);
        assert!(rt.router().pointer().pressed().is_some());

        let req = OutboundFileDragRequest::new(vec![PathBuf::from("C:/tmp/sample.txt")]);
        rt.request_external_file_drag(req.clone());
        let cmds = rt.drain_window_commands();
        assert_eq!(cmds, vec![WindowCommand::BeginExternalFileDrag(req)]);

        let _ = rt.cancel_pointer();
        assert!(rt.router().pointer().pressed().is_none());
        let _ = rt.notify_external_file_drag_finished(OutboundFileDragOutcome::Cancelled);
        assert_eq!(rt.app().outcomes, vec![OutboundFileDragOutcome::Cancelled]);
    }

    #[test]
    fn native_popup_syncs_only_when_overlay_overflows_client_bounds() {
        use unbound_platform::{ScreenRect, WindowId};
        use unbound_widgets::overlay::OverlayEntry;

        struct PopupApp {
            bounds: Option<Rect>,
        }
        impl Application for PopupApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.button(
                    10,
                    ButtonDesc::new(Rect::new(10.0, 10.0, 80.0, 30.0), "Anchor"),
                );
                if let Some(bounds) = self.bounds {
                    v.overlay_layer(
                        20,
                        OverlayEntry::popover(
                            20,
                            unbound_widgets::overlay::OverlayAnchor::Mounted(
                                unbound_widgets::overlay::MountedKey::from_raw(10),
                            ),
                            bounds,
                        ),
                        |o| {
                            o.spacer(21);
                        },
                    );
                }
            }
        }

        let mut rt = AppRuntime::new(
            PopupApp {
                bounds: Some(Rect::new(100.0, 100.0, 150.0, 80.0)),
            },
            Vec2::new(800.0, 600.0),
        );
        rt.set_window_screen_origin((50, 40), WindowId(7));

        let _ = rt.frame(0.0);
        assert!(rt.drain_window_commands().is_empty());

        rt.application_mut().bounds = Some(Rect::new(720.0, 100.0, 160.0, 90.0));
        rt.invalidate();
        let _ = rt.frame(0.0);
        let cmds = rt.drain_window_commands();
        assert_eq!(cmds.len(), 1);
        match &cmds[0] {
            WindowCommand::SyncNativePopup { id, config } => {
                assert_eq!(*id, 20);
                assert_eq!(config.owner, WindowId(7));
                assert_eq!(config.screen_rect, ScreenRect::new(770, 140, 160, 90));
            }
            other => panic!("expected SyncNativePopup, got {other:?}"),
        }

        let _ = rt.close_overlay(20);
        rt.application_mut().bounds = None;
        rt.invalidate();
        let _ = rt.frame(0.0);
        assert_eq!(
            rt.drain_window_commands(),
            vec![WindowCommand::CloseNativePopup { id: 20 }]
        );
    }

    #[test]
    fn prefer_native_popup_triggers_sync_even_when_overlay_is_within_viewport() {
        use unbound_platform::{ScreenRect, WindowId};
        use unbound_widgets::overlay::OverlayEntry;

        struct PreferNativeApp;
        impl Application for PreferNativeApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.button(
                    10,
                    ButtonDesc::new(Rect::new(10.0, 10.0, 80.0, 30.0), "Anchor"),
                );
                let entry = OverlayEntry::popover(
                    20,
                    unbound_widgets::overlay::OverlayAnchor::Mounted(
                        unbound_widgets::overlay::MountedKey::from_raw(10),
                    ),
                    Rect::new(100.0, 100.0, 150.0, 80.0),
                )
                .with_prefer_native_popup(true);
                v.overlay_layer(20, entry, |o| {
                    o.spacer(21);
                });
            }
        }

        let mut rt = AppRuntime::new(PreferNativeApp, Vec2::new(800.0, 600.0));
        rt.set_window_screen_origin((50, 40), WindowId(9));
        let _ = rt.frame(0.0);
        let cmds = rt.drain_window_commands();
        assert_eq!(cmds.len(), 1);
        match &cmds[0] {
            WindowCommand::SyncNativePopup { id, config } => {
                assert_eq!(*id, 20);
                assert_eq!(config.owner, WindowId(9));
                assert_eq!(config.screen_rect, ScreenRect::new(150, 140, 150, 80));
            }
            other => panic!("expected SyncNativePopup, got {other:?}"),
        }
    }

    #[test]
    fn pointer_down_inside_overflowing_overlay_subtree_does_not_dismiss_before_click() {
        use unbound_widgets::overlay::OverlayEntry;

        struct OverflowPopoverState {
            open: bool,
            clicked: bool,
            dismissed: bool,
        }
        struct OverflowPopoverApp;
        impl Application for OverflowPopoverApp {
            type State = OverflowPopoverState;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                OverflowPopoverState {
                    open: true,
                    clicked: false,
                    dismissed: false,
                }
            }
            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::OverlayDismissed { node: 20 } => {
                        state.open = false;
                        state.dismissed = true;
                        EventOutcome::new(DirtyFlags::PAINT | DirtyFlags::LAYOUT)
                    }
                    AppEvent::Click { node: 25, .. } => {
                        state.clicked = true;
                        state.open = false;
                        EventOutcome::new(DirtyFlags::PAINT | DirtyFlags::LAYOUT)
                    }
                    _ => EventOutcome::new(DirtyFlags::NONE),
                }
            }
            fn view(&mut self, state: &Self::State, v: &mut ViewBuilder<'_>) {
                v.button(
                    10,
                    ButtonDesc::new(Rect::new(10.0, 10.0, 80.0, 30.0), "Anchor"),
                );
                if state.open {
                    // 故意声明较矮的 bounds（高度 60），内部 5 个按钮自然排布会向下溢出该矩形。
                    let entry = OverlayEntry::popover(
                        20,
                        unbound_widgets::overlay::OverlayAnchor::Mounted(
                            unbound_widgets::overlay::MountedKey::from_raw(10),
                        ),
                        Rect::new(100.0, 50.0, 180.0, 60.0),
                    );
                    v.overlay_layer(20, entry, |o| {
                        o.col_stretch(21, 4.0, |col| {
                            for idx in 0..4_u64 {
                                col.button(22 + idx, ButtonDesc::list_item("Item", false));
                            }
                        });
                    });
                }
            }
        }

        let mut rt = AppRuntime::new(OverflowPopoverApp, Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);
        let bottom_btn = rt
            .widget_rect(25)
            .expect("overflowing child button should be laid out");
        assert!(
            bottom_btn.center().y > 110.0,
            "child button center should lie below declared overlay bounds (50 + 60 = 110), got {:?}",
            bottom_btn
        );

        // 模拟真实多帧点击：pointer_down → 帧重建 → pointer_up → 帧重建
        let pos = bottom_btn.center();
        let _ = rt.pointer_move(pos);
        let _ = rt.pointer_down(pos, PointerButton::Left);
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            rt.state().open && !rt.state().dismissed,
            "pointer_down inside overlay subtree must not dismiss overlay"
        );
        let _ = rt.pointer_up(pos, PointerButton::Left);
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            rt.state().clicked,
            "two-frame click on overflowing child button inside overlay must deliver Click"
        );

        // 关闭后下一帧不应残留幽灵浮层，再次点击触发按钮打开应立即可见而非被误判为已关闭
        let anchor_center = rt.widget_rect(10).expect("anchor rect").center();
        let _ = rt.pointer_down(anchor_center, PointerButton::Left);
        let _ = rt.pointer_up(anchor_center, PointerButton::Left);
        rt.state_mut().open = true;
        rt.state_mut().dismissed = false;
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            rt.widget_rect(25).is_some(),
            "reopening declarative overlay after state-driven close must render immediately"
        );
        let _ = rt.pointer_down(Vec2::new(500.0, 500.0), PointerButton::Left);
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            !rt.state().open && rt.state().dismissed,
            "pointer_down outside overlay subtree must still light-dismiss"
        );
    }

    #[test]
    fn tree_view_recomputes_row_rects_under_clip_and_registers_scrollbar() {
        use unbound_theme::Token;
        use unbound_widgets::{TreeViewDensity, TreeViewDesc, TreeViewState};
        use unbound_world::TreeRow;

        struct NavPaneApp {
            tree_state: RefCell<TreeViewState>,
        }
        impl Application for NavPaneApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.column(1, |col| {
                    // 顶部 80px 占位栏，模拟标题栏与工具栏
                    col.button(
                        2,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 240.0, 80.0), "TopBar"),
                    );
                    // 刻意传入 (0, 0) 原点描述符，验证发射阶段按布局后的真实原点重算行矩形
                    col.tree_view(
                        12,
                        TreeViewDesc::new(Rect::new(0.0, 0.0, 220.0, 140.0))
                            .with_density(TreeViewDensity::Compact)
                            .with_navigation_pane(true),
                        &mut self.tree_state.borrow_mut(),
                    );
                });
            }
        }

        let mut tree = TreeViewState::new_with_density(TreeViewDensity::Compact);
        let roots: Vec<TreeRow> = (1001..=1010).map(|id| TreeRow::new(id, 0, false)).collect();
        tree.rebuild(&roots, |_| Vec::new());
        tree.set_row_label(1001, "Quick Access");
        tree.set_row_label(
            1002,
            "VeryLongNavigationPaneDirectoryNameThatMustElideBeforeSidebarRightEdge",
        );
        tree.set_row_divider_before(1002, true);
        tree.select(1001, false);
        tree.hovered = Some(1002);

        let mut rt = AppRuntime::new(
            NavPaneApp {
                tree_state: RefCell::new(tree),
            },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt.frame(0.0);

        let tree_rect = rt.widget_rect(12).expect("tree view laid out");
        assert!(
            tree_rect.origin.y >= 80.0,
            "tree view must be placed below top bar, got y={}",
            tree_rect.origin.y
        );

        let scene = rt.scene();
        // 验证存在对齐 tree_rect 的 GPU 裁剪节点
        assert!(
            scene.clips.iter().any(|c| {
                (c.aabb_clip[0] - tree_rect.min().x).abs() < 0.5
                    && (c.aabb_clip[1] - tree_rect.min().y).abs() < 0.5
                    && (c.aabb_clip[2] - tree_rect.max().x).abs() < 0.5
                    && (c.aabb_clip[3] - tree_rect.max().y).abs() < 0.5
            }),
            "tree view must push a clip node matching its laid out bounds"
        );

        // 验证第一行与第二行均严格落在 tree_rect 内部且受 clip 约束，未溢出到顶部 y = 0
        for row_id in [1001u64, 1002u64] {
            let (start, end) = scene
                .node_spans
                .get(&row_id)
                .copied()
                .expect("tree row primitives emitted");
            assert!(end > start);
            for prim in &scene.primitives[start as usize..end as usize] {
                assert_ne!(prim.clip_idx, CLIP_NONE, "tree row must be clipped");
                assert!(
                    prim.local_pos[1] >= tree_rect.origin.y - 2.0,
                    "row {row_id} primitive overflowed above tree rect: y={} < {}",
                    prim.local_pos[1],
                    tree_rect.origin.y
                );
                assert!(
                    prim.local_pos[0] + prim.size[0] <= tree_rect.max().x + 2.0,
                    "row {row_id} primitive overflowed right edge"
                );
            }
        }

        // 验证第 1002 行的前置分隔线与悬停填充
        let (div_start, div_end) = scene
            .node_spans
            .get(&(1002u64 ^ 0x5452_4545_0002))
            .copied()
            .expect("row divider emitted");
        assert_eq!(div_end - div_start, 1);
        assert_eq!(
            scene.primitives[div_start as usize].fill_token_or_uv,
            Token::DIVIDER.raw() as u32
        );

        let (r1_start, _) = scene.node_spans[&1001];
        let (r2_start, _) = scene.node_spans[&1002];
        let (r3_start, _) = scene.node_spans[&1003];
        assert_eq!(
            scene.primitives[r1_start as usize].fill_token_or_uv,
            Token::NAV_SELECTED.raw() as u32
        );
        assert_eq!(
            scene.primitives[r2_start as usize].fill_token_or_uv,
            Token::NAV_HOVER.raw() as u32
        );
        assert_eq!(
            scene.primitives[r3_start as usize].fill_token_or_uv,
            Token::NONE.raw() as u32
        );

        // 验证 10 行 × 28px = 280px > 140px 时注册滚轮区域并发射滚动条
        assert!(
            rt.scroll_regions()
                .iter()
                .any(|&(k, r, content, vertical)| {
                    k == 12
                        && vertical
                        && (r.origin.y - tree_rect.origin.y).abs() < 0.5
                        && content.y > r.height()
                }),
            "overflowing tree view must register a vertical scroll region"
        );
        assert!(
            scene.node_spans.contains_key(&(12u64 ^ 0x5452_4545_0003)),
            "overflowing tree view must emit scrollbar thumb primitives"
        );
    }

    #[test]
    fn address_bar_defaults_height_clips_path_and_search_and_keeps_search_text_inside() {
        use unbound_theme::Token;
        use unbound_widgets::{ADDRESS_BAR_HEIGHT, AddressBarDesc, AddressBarState, PathSegment};

        struct AddressBarTestApp {
            bar_state: AddressBarState,
        }
        impl Application for AddressBarTestApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                // 刻意传入 height = 0.0，验证 ViewBuilder::address_bar 默认回退至 32px
                let desc = AddressBarDesc::with_path_segments(
                    Rect::new(0.0, 0.0, 760.0, 0.0),
                    "C:/Workspace/Assets/Shaders",
                    vec![
                        PathSegment::new("C:", "C:/"),
                        PathSegment::new("Workspace", "C:/Workspace"),
                        PathSegment::new("Assets", "C:/Workspace/Assets"),
                        PathSegment::new("Shaders", "C:/Workspace/Assets/Shaders")
                            .with_subfolders(false),
                    ],
                )
                .with_search("Search Shaders");
                v.address_bar(30, desc, &self.bar_state);
            }
        }

        let mut rt = AppRuntime::new(
            AddressBarTestApp {
                bar_state: AddressBarState::new(),
            },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt.frame(0.0);

        let bar_rect = rt.widget_rect(30).expect("address bar laid out");
        assert!(
            (bar_rect.height() - ADDRESS_BAR_HEIGHT).abs() < 0.5,
            "address bar must fall back to ADDRESS_BAR_HEIGHT (36.0), got {}",
            bar_rect.height()
        );

        let layout = unbound_widgets::compute_layout(
            &AddressBarDesc::new(bar_rect, vec!["C:".to_owned()]).with_search("Search Shaders"),
        );
        let search_rect = layout.search_rect.expect("search rect");
        let scene = rt.scene();

        // 验证路径区与搜索区均注册了对应的 GPU 裁剪节点
        assert!(
            scene.clips.iter().any(|c| {
                (c.aabb_clip[0] - layout.address_rect.min().x).abs() < 0.5
                    && (c.aabb_clip[2] - layout.address_rect.max().x).abs() < 0.5
            }),
            "address bar must push a clip node matching address_rect"
        );
        assert!(
            scene.clips.iter().any(|c| {
                (c.aabb_clip[0] - search_rect.min().x).abs() < 0.5
                    && (c.aabb_clip[2] - search_rect.max().x).abs() < 0.5
            }),
            "address bar must push a clip node matching search_rect"
        );

        // 验证路径区文本层受 clip 约束
        let (addr_start, addr_end) = scene
            .node_spans
            .get(&(30u64 ^ 0x4142_5458_0001))
            .copied()
            .expect("address text layer emitted");
        assert!(addr_end > addr_start);
        for prim in &scene.primitives[addr_start as usize..addr_end as usize] {
            assert_ne!(prim.clip_idx, CLIP_NONE, "address text must be clipped");
        }

        // 验证搜索区占位文本层受 clip 约束、使用次级文本色且不越出 search_rect 右边界
        let (search_start, search_end) = scene
            .node_spans
            .get(&(30u64 ^ 0x4142_5458_0002))
            .copied()
            .expect("search text layer emitted");
        assert!(search_end > search_start);
        let search_prims = &scene.primitives[search_start as usize..search_end as usize];
        let mut saw_placeholder_glyph = false;
        for prim in search_prims {
            assert_ne!(prim.clip_idx, CLIP_NONE, "search text must be clipped");
            if prim.fill_token_or_uv == Token::TEXT_SECONDARY.raw() as u32 {
                saw_placeholder_glyph = true;
                assert!(
                    prim.local_pos[0] >= search_rect.origin.x - 1.0,
                    "search placeholder glyph escaped left of search_rect"
                );
                assert!(
                    prim.local_pos[0] + prim.size[0] <= search_rect.max().x + 1.0,
                    "search placeholder glyph overflowed right edge of search_rect"
                );
            }
        }
        assert!(
            saw_placeholder_glyph,
            "empty search box must render placeholder with Token::TEXT_SECONDARY"
        );
    }

    #[test]
    fn zero_sized_address_bar_and_tree_view_fill_flex_parent_and_shrink_on_resize() {
        use unbound_widgets::{
            ADDRESS_BAR_HEIGHT, AddressBarDesc, AddressBarState, TreeViewDensity, TreeViewDesc,
            TreeViewState,
        };
        use unbound_world::TreeRow;

        struct FlexLayoutApp {
            tree_state: RefCell<TreeViewState>,
            bar_state: AddressBarState,
        }
        impl Application for FlexLayoutApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.container(
                    1,
                    RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::percent(100.0)),
                    |root| {
                        // 横向 flex 容器中的零宽地址栏应撑满剩余宽度，不得塌陷为 0px
                        root.container(
                            2,
                            RawNodeDesc::container()
                                .row()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(40.0)),
                            |bar_row| {
                                bar_row.button(
                                    3,
                                    ButtonDesc::new(Rect::new(0.0, 0.0, 100.0, 32.0), "Side"),
                                );
                                bar_row.address_bar(
                                    4,
                                    AddressBarDesc::new(Rect::ZERO, vec!["C:".to_owned()]),
                                    &self.bar_state,
                                );
                            },
                        );
                        // 弹性主区内的零尺寸树视图应严格匹配父容器尺寸并随窗口缩放收缩
                        root.container(
                            5,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .flex_grow(1.0),
                            |body| {
                                body.tree_view(
                                    6,
                                    TreeViewDesc::new(Rect::ZERO)
                                        .with_density(TreeViewDensity::Compact),
                                    &mut self.tree_state.borrow_mut(),
                                );
                            },
                        );
                    },
                );
            }
        }

        let mut tree = TreeViewState::new_with_density(TreeViewDensity::Compact);
        let roots: Vec<TreeRow> = (1..=6).map(|id| TreeRow::new(id, 0, false)).collect();
        tree.rebuild(&roots, |_| Vec::new());

        let mut rt = AppRuntime::new(
            FlexLayoutApp {
                tree_state: RefCell::new(tree),
                bar_state: AddressBarState::new(),
            },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt.frame(0.0);

        let bar_rect = rt.widget_rect(4).expect("address bar laid out");
        assert!(
            bar_rect.width() >= 680.0,
            "zero-width address bar in flex row must expand to remaining width, got {}",
            bar_rect.width()
        );
        assert!((bar_rect.height() - ADDRESS_BAR_HEIGHT).abs() < 0.5);

        let tree_rect_large = rt.widget_rect(6).expect("tree view laid out");
        assert!((tree_rect_large.width() - 800.0).abs() < 1.0);
        assert!(
            (tree_rect_large.height() - 560.0).abs() < 2.0,
            "zero-size tree view must fill remaining height, got {}",
            tree_rect_large.height()
        );

        // 缩小窗口后，弹性树视图与地址栏均必须随之收缩，不能被上一帧尺寸锁死
        rt.resize(Vec2::new(500.0, 320.0));
        rt.invalidate();
        let _ = rt.frame(0.0);

        let bar_rect_small = rt.widget_rect(4).expect("address bar resized");
        assert!(
            bar_rect_small.width() <= 405.0 && bar_rect_small.width() >= 380.0,
            "address bar must shrink with resized row, got {}",
            bar_rect_small.width()
        );
        let tree_rect_small = rt.widget_rect(6).expect("tree view resized");
        assert!(
            tree_rect_small.width() <= 501.0 && tree_rect_small.height() <= 282.0,
            "zero-size tree view must shrink on resize, got {:?}",
            tree_rect_small
        );
    }

    #[test]
    fn tree_view_wheel_sync_preserves_programmatic_scroll_and_applies_wheel_delta() {
        use unbound_widgets::{TreeViewDensity, TreeViewDesc, TreeViewState};
        use unbound_world::TreeRow;

        struct ScrollSyncApp {
            tree_state: RefCell<TreeViewState>,
        }
        impl Application for ScrollSyncApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.tree_view(
                    20,
                    TreeViewDesc::new(Rect::new(0.0, 0.0, 220.0, 140.0))
                        .with_density(TreeViewDensity::Compact),
                    &mut self.tree_state.borrow_mut(),
                );
            }
        }

        let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 220.0, 140.0))
            .with_density(TreeViewDensity::Compact);
        let mut tree = TreeViewState::new_with_density(TreeViewDensity::Compact);
        let roots: Vec<TreeRow> = (1..=20).map(|id| TreeRow::new(id, 0, false)).collect();
        tree.rebuild(&roots, |_| Vec::new());

        let mut rt = AppRuntime::new(
            ScrollSyncApp {
                tree_state: RefCell::new(tree),
            },
            Vec2::new(400.0, 300.0),
        );
        let _ = rt.frame(0.0);

        // 先触发一次滚轮滚动，建立运行时 ScrollState
        rt.wheel(Vec2::new(60.0, 60.0), Vec2::new(0.0, -1.0));
        let _ = rt.frame(0.0);
        let after_wheel = rt.app().tree_state.borrow().scroll_offset();
        assert!(
            after_wheel > 30.0,
            "wheel event must scroll tree view, got {after_wheel}"
        );

        // 随后调用方通过程序化 scroll_by 滚动到更深位置，下一帧重绘不得被旧滚轮值覆盖
        let _ = rt.app().tree_state.borrow_mut().scroll_by(&desc, 120.0);
        let expected_prog = rt.app().tree_state.borrow().scroll_offset();
        rt.invalidate();
        let _ = rt.frame(0.0);
        let after_prog_frame = rt.app().tree_state.borrow().scroll_offset();
        assert!(
            (after_prog_frame - expected_prog).abs() < 0.5,
            "programmatic scroll must not be overwritten by stale wheel offset: expected {expected_prog}, got {after_prog_frame}"
        );

        // 再次触发滚轮时应从程序化偏移基线继续累加
        rt.wheel(Vec2::new(60.0, 60.0), Vec2::new(0.0, -1.0));
        let _ = rt.frame(0.0);
        let after_second_wheel = rt.app().tree_state.borrow().scroll_offset();
        assert!(
            after_second_wheel > after_prog_frame + 30.0,
            "subsequent wheel delta must accumulate on top of programmatic offset: {after_second_wheel} <= {after_prog_frame}"
        );
    }

    #[test]
    fn address_bar_active_edit_does_not_elide_and_shifts_by_scroll_x() {
        use unbound_widgets::{ADDRESS_BAR_HEIGHT, AddressBarDesc, AddressBarState};

        struct EditBarApp {
            bar_state: AddressBarState,
        }
        impl Application for EditBarApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                let desc = AddressBarDesc::new(
                    Rect::new(0.0, 0.0, 320.0, ADDRESS_BAR_HEIGHT),
                    vec!["C:".to_owned(), "Workspace".to_owned()],
                );
                v.address_bar(40, desc, &self.bar_state);
            }
        }

        let long_path = "C:/VeryLongWorkspaceDirectory/SubFolderAlpha/SubFolderBeta/TargetFile.rs";
        let mut bar_state = AddressBarState::new();
        bar_state.begin_edit(long_path);
        bar_state.edit_core.set_scroll_x(40.0);

        let mut rt = AppRuntime::new(EditBarApp { bar_state }, Vec2::new(400.0, 120.0));
        let _ = rt.frame(0.0);

        let scene = rt.scene();
        let (addr_start, addr_end) = scene
            .node_spans
            .get(&(40u64 ^ 0x4142_5458_0001))
            .copied()
            .expect("address edit text layer emitted");
        let prims = &scene.primitives[addr_start as usize..addr_end as usize];
        // 活动编辑态不执行省略，应发射完整原文对应字形并按 scroll_x 左移起点（受 clip 裁剪）
        let bar_rect = rt.widget_rect(40).expect("address bar laid out");
        let layout = unbound_widgets::compute_layout(&AddressBarDesc::new(
            bar_rect,
            vec!["C:".to_owned(), "Workspace".to_owned()],
        ));
        let unshifted_text_x = layout.root_icon_rect.max().x + 6.0;
        let glyph_count = prims
            .iter()
            .filter(|p| p.size[1] > 4.0 && p.size[0] > 2.0)
            .count();
        assert!(
            glyph_count >= 25,
            "active edit text must not be elided down to narrow width, got {glyph_count} glyph prims"
        );
        assert!(
            prims
                .iter()
                .any(|p| p.local_pos[0] < unshifted_text_x - 20.0 && p.clip_idx != CLIP_NONE),
            "active edit glyphs must shift left by scroll_x under clip"
        );
    }

    #[test]
    fn widget_icon_external_textures_resolve_across_widgets_and_fallback_when_uncommitted() {
        use unbound_gpu::data::PrimType;
        use unbound_icons::FluentIcon;
        use unbound_widgets::{
            AddressBarDesc, AddressBarState, ContextMenuState, MenuDesc, MenuItem, PathSegment,
            TabItem, TabsDesc, TreeViewDesc, TreeViewState, WidgetIcon,
        };
        use unbound_world::TreeRow;

        struct IconBridgeApp {
            tree_state: RefCell<TreeViewState>,
            address_state: AddressBarState,
            menu_state: ContextMenuState,
            ready_handle: Option<ExternalTextureHandle>,
            pending_handle: Option<ExternalTextureHandle>,
        }

        impl Application for IconBridgeApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                let ready_icon = self
                    .ready_handle
                    .map_or(WidgetIcon::None, |h| WidgetIcon::external_texture(h.0));
                let pending_icon = self
                    .pending_handle
                    .map_or(WidgetIcon::None, |h| WidgetIcon::external_texture(h.0));

                v.column(1, |col| {
                    col.tree_view(
                        10,
                        TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, 120.0)),
                        &mut self.tree_state.borrow_mut(),
                    );
                    col.address_bar(
                        11,
                        AddressBarDesc::with_path_segments(
                            Rect::new(0.0, 0.0, 420.0, 32.0),
                            "C:\\Work",
                            vec![
                                PathSegment::new("C:", "C:\\").with_widget_icon(ready_icon.clone()),
                                PathSegment::new("Work", "C:\\Work"),
                            ],
                        ),
                        &self.address_state,
                    );
                    col.button(
                        12,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "ReadyBtn")
                            .with_widget_icon(ready_icon.clone()),
                    );
                    col.button(
                        13,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "PendingBtn")
                            .with_widget_icon(pending_icon.clone()),
                    );
                    col.tabs(
                        14,
                        TabsDesc::new(Rect::new(0.0, 0.0, 360.0, 40.0), &[]).with_items(vec![
                            TabItem::new(101, "ReadyTab").with_widget_icon(ready_icon.clone()),
                            TabItem::new(102, "PendingTab")
                                .with_icon(FluentIcon::Folder)
                                .with_widget_icon(pending_icon.clone()),
                        ]),
                    );
                    col.context_menu(
                        15,
                        MenuDesc::new(
                            Rect::new(0.0, 0.0, 180.0, 80.0),
                            vec![
                                MenuItem::action("ReadyItem").with_widget_icon(ready_icon),
                                MenuItem::action("PendingItem").with_widget_icon(pending_icon),
                            ],
                        ),
                        &self.menu_state,
                    );
                });
            }
        }

        let mut tree = TreeViewState::new(28.0);
        tree.rebuild(
            &[TreeRow::new(501, 0, false), TreeRow::new(502, 0, false)],
            |_| Vec::new(),
        );
        let mut menu_state = ContextMenuState::new();
        menu_state.open_at(Vec2::new(60.0, 60.0), 12, None);

        let app = IconBridgeApp {
            tree_state: RefCell::new(tree),
            address_state: AddressBarState::new(),
            menu_state,
            ready_handle: None,
            pending_handle: None,
        };
        let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 700.0));
        let ready_h =
            rt.asset_hub_mut()
                .upload_external_rgba8(16, 16, true, vec![255u8; 16 * 16 * 4]);
        let pending_h =
            rt.asset_hub_mut()
                .upload_external_rgba8(16, 16, true, vec![128u8; 16 * 16 * 4]);
        rt.asset_hub_mut()
            .commit_external_texture_slot(ready_h, Ok(63));

        // 校验辅助函数本身：已提交返回 GPU 槽位，未提交退化为 None，矢量与 None 原样透传
        assert_eq!(
            resolve_widget_icon(rt.asset_hub(), WidgetIcon::external_texture(ready_h.0)),
            WidgetIcon::external_texture(63)
        );
        assert_eq!(
            resolve_widget_icon(rt.asset_hub(), WidgetIcon::external_texture(pending_h.0)),
            WidgetIcon::None
        );
        assert_eq!(
            resolve_widget_icon(rt.asset_hub(), WidgetIcon::fluent(FluentIcon::Folder)),
            WidgetIcon::fluent(FluentIcon::Folder)
        );

        {
            let a = rt.application_mut();
            a.ready_handle = Some(ready_h);
            a.pending_handle = Some(pending_h);
            let mut ts = a.tree_state.borrow_mut();
            ts.set_row_icon(501, WidgetIcon::external_texture(ready_h.0));
            ts.set_row_icon(502, WidgetIcon::external_texture(pending_h.0));
        }
        rt.invalidate();
        let _ = rt.frame(0.0);

        let scene = rt.scene();
        let none_raw = u32::from(unbound_theme::Token::NONE.raw());
        let has_image_slot = |node_key: u64, slot: u32| -> bool {
            scene.node_spans.get(&node_key).is_some_and(|&(s, e)| {
                scene.primitives[s as usize..e as usize].iter().any(|p| {
                    p.prim_type() == PrimType::Image
                        && p.border_token_or_tex == slot
                        && p.fill_token_or_uv == none_raw
                })
            })
        };
        let has_any_image = |node_key: u64| -> bool {
            scene.node_spans.get(&node_key).is_some_and(|&(s, e)| {
                scene.primitives[s as usize..e as usize]
                    .iter()
                    .any(|p| p.prim_type() == PrimType::Image)
            })
        };

        assert!(
            has_image_slot(501, 63),
            "tree row ready icon must bind slot 63"
        );
        assert!(
            !has_any_image(502),
            "tree row pending icon must not emit image"
        );
        assert!(
            has_image_slot(11, 63),
            "address bar root icon must bind slot 63"
        );
        assert!(
            has_image_slot(12, 63),
            "ready button icon must bind slot 63"
        );
        assert!(
            !has_any_image(13),
            "pending button icon must not emit image"
        );
        assert!(has_image_slot(14, 63), "tabs ready icon must bind slot 63");
        assert!(
            has_image_slot(mix_key(15, 0x4354_584D), 63),
            "context menu ready icon must bind slot 63"
        );
        assert!(
            !scene.primitives.iter().any(|p| {
                p.prim_type() == PrimType::Image && p.border_token_or_tex == pending_h.0 as u32
            }),
            "uncommitted external handle must never leak into GPU image primitives"
        );
    }

    #[test]
    fn tabview_sub_hit_states_are_isolated_and_close_add_context_events_round_trip() {
        use unbound_gpu::data::PrimType;
        use unbound_theme::Token;
        use unbound_widgets::{TabItem, TabViewStyle, TabWidthMode, TabsDesc, TabsTokens};

        const TABS_KEY: u64 = 7100;

        struct TabsInteractionApp {
            desc: TabsDesc,
            context_seen: Option<TabHitTarget>,
            close_target_commands: Vec<Option<u64>>,
        }

        impl Application for TabsInteractionApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut (),
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::ContextMenu { .. } => {
                        self.context_seen = ctx.tab_context_target(TABS_KEY);
                    }
                    AppEvent::Command { id, target, .. }
                        if id.as_str() == unbound_input::builtin_commands::TAB_CLOSE_TARGET =>
                    {
                        self.close_target_commands.push(target);
                    }
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.tabs(TABS_KEY, self.desc.clone());
            }
        }

        let desc = TabsDesc::new(Rect::new(0.0, 0.0, 640.0, 40.0), &[])
            .with_items(vec![
                TabItem::new(101, "Alpha"),
                TabItem::new(102, "Beta"),
                TabItem::new(103, "Gamma"),
                TabItem::new(104, "Pinned").pinned(),
            ])
            .with_addable(true)
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default());

        let app = TabsInteractionApp {
            desc: desc.clone(),
            context_seen: None,
            close_target_commands: Vec::new(),
        };
        let mut rt = AppRuntime::new(app, Vec2::new(800.0, 200.0));
        rt.register_builtin_commands();
        let _ = rt.frame(0.0);

        let rect = rt.widget_rect(TABS_KEY).expect("tabs mounted rect");
        let mut laid_desc = desc.clone();
        laid_desc.rect = rect;

        let tab0_bg_point = laid_desc.label_rect(0, 0.0).center();
        let tab1_bg_point = laid_desc.label_rect(1, 0.0).center();
        let tab2_bg_point = laid_desc.label_rect(2, 0.0).center();
        let tab3_bg_point = laid_desc.label_rect(3, 0.0).center();
        let close1_rect = laid_desc.close_rect(1, 0.0).expect("tab 1 close rect");
        let close1_center = close1_rect.center();
        let add_rect = laid_desc.add_rect().expect("add button rect");
        let add_center = add_rect.center();

        let tokens = TabsTokens::shell_chrome();
        let tab_bg_fill = |rt: &AppRuntime<TabsInteractionApp>, idx: usize| -> u32 {
            let r = laid_desc.tab_rect(idx, 0.0);
            let scene = rt.scene();
            let (s, e) = scene.node_spans[&TABS_KEY];
            scene.primitives[s as usize..e as usize]
                .iter()
                .find(|p| {
                    p.prim_type() == PrimType::RoundedRect
                        && (p.local_pos[0] - r.origin.x).abs() < 1.0
                        && (p.size[0] - r.size.x).abs() < 1.0
                        && (p.size[1] - r.size.y).abs() < 1.0
                })
                .expect("tab background rect")
                .fill_token_or_uv
        };
        let close_bg_fill = |rt: &AppRuntime<TabsInteractionApp>, idx: usize| -> u32 {
            let r = laid_desc.close_rect(idx, 0.0).expect("close rect");
            let scene = rt.scene();
            let (s, e) = scene.node_spans[&TABS_KEY];
            scene.primitives[s as usize..e as usize]
                .iter()
                .find(|p| {
                    p.prim_type() == PrimType::RoundedRect
                        && (p.local_pos[0] - r.origin.x).abs() < 1.0
                        && (p.size[0] - r.size.x).abs() < 1.0
                        && (p.size[1] - r.size.y).abs() < 1.0
                })
                .expect("close button background rect")
                .fill_token_or_uv
        };
        let add_bg_fill = |rt: &AppRuntime<TabsInteractionApp>| -> u32 {
            let scene = rt.scene();
            let (s, e) = scene.node_spans[&TABS_KEY];
            scene.primitives[s as usize..e as usize]
                .iter()
                .find(|p| {
                    p.prim_type() == PrimType::RoundedRect
                        && (p.local_pos[0] - add_rect.origin.x).abs() < 1.0
                        && (p.size[0] - add_rect.size.x).abs() < 1.0
                        && (p.size[1] - add_rect.size.y).abs() < 1.0
                })
                .expect("add button background rect")
                .fill_token_or_uv
        };

        // 1. 悬停标签 1 主体：仅标签 1 呈现悬停底色，标签 2 与所有关闭按钮均保持静息。
        rt.pointer_move(tab1_bg_point);
        let _ = rt.frame(0.016);
        assert_eq!(tab_bg_fill(&rt, 0), u32::from(tokens.tab_active.raw()));
        assert_eq!(tab_bg_fill(&rt, 1), u32::from(tokens.tab_hover.raw()));
        assert_eq!(tab_bg_fill(&rt, 2), u32::from(tokens.tab.raw()));
        assert_eq!(close_bg_fill(&rt, 0), u32::from(Token::NONE.raw()));
        assert_eq!(close_bg_fill(&rt, 1), u32::from(Token::NONE.raw()));
        assert_eq!(add_bg_fill(&rt), u32::from(Token::NONE.raw()));

        // 2. 悬停并按下标签 1 的关闭按钮 `×`：仅标签 1 的 `×` 呈现 HOVER / PRESSED，不串扰其他标签。
        rt.pointer_move(close1_center);
        let _ = rt.frame(0.032);
        assert_eq!(close_bg_fill(&rt, 1), u32::from(Token::HOVER.raw()));
        assert_eq!(close_bg_fill(&rt, 0), u32::from(Token::NONE.raw()));
        assert_eq!(tab_bg_fill(&rt, 2), u32::from(tokens.tab.raw()));

        rt.pointer_down(close1_center, PointerButton::Left);
        let _ = rt.frame(0.048);
        assert_eq!(close_bg_fill(&rt, 1), u32::from(Token::PRESSED.raw()));
        assert_eq!(close_bg_fill(&rt, 0), u32::from(Token::NONE.raw()));

        // 3. 左键释放标签 1 的 `×`：发出关闭请求且不误切当前激活标签（仍为 0）。
        rt.pointer_up(close1_center, PointerButton::Left);
        assert_eq!(
            rt.context().take_tab_close_request(TABS_KEY),
            Some(TabHitTarget { index: 1, id: 102 })
        );
        assert_eq!(rt.context().take_tab_close_request(TABS_KEY), None);
        assert_eq!(rt.context().tab_active(TABS_KEY), Some(0));

        // 4. 鼠标中键点击标签 2：经统一快捷键引擎在松手阶段发出唯一一次 TAB_CLOSE_TARGET，不走旧旁路且不误切激活标签；
        //    中键点击固定标签 3 不触发关闭。
        rt.pointer_move(tab2_bg_point);
        rt.pointer_down(tab2_bg_point, PointerButton::Middle);
        assert!(rt.application().close_target_commands.is_empty());
        rt.pointer_up(tab2_bg_point, PointerButton::Middle);
        assert_eq!(rt.context().take_tab_close_request(TABS_KEY), None);
        assert_eq!(
            rt.application().close_target_commands,
            vec![Some(unbound_widgets::tab_item_node(TABS_KEY, 2))]
        );
        assert_eq!(
            rt.resolve_tab_close_target(unbound_widgets::tab_item_node(TABS_KEY, 2)),
            Some((TABS_KEY, TabHitTarget { index: 2, id: 103 }))
        );
        assert_eq!(rt.context().tab_active(TABS_KEY), Some(0));

        rt.pointer_move(tab3_bg_point);
        rt.pointer_down(tab3_bg_point, PointerButton::Middle);
        rt.pointer_up(tab3_bg_point, PointerButton::Middle);
        assert_eq!(rt.application().close_target_commands.len(), 1);
        assert_eq!(rt.context().take_tab_close_request(TABS_KEY), None);

        // 5. 悬停、按下并左键点击 `+` 按钮：复用 `ButtonVariant::Icon` 语义色并在释放后置位新建请求。
        rt.pointer_move(add_center);
        let _ = rt.frame(0.064);
        assert_eq!(add_bg_fill(&rt), u32::from(Token::HOVER.raw()));
        rt.pointer_down(add_center, PointerButton::Left);
        let _ = rt.frame(0.080);
        assert_eq!(add_bg_fill(&rt), u32::from(Token::PRESSED.raw()));
        rt.pointer_up(add_center, PointerButton::Left);
        assert!(rt.context().take_tab_add_request(TABS_KEY));
        assert!(!rt.context().take_tab_add_request(TABS_KEY));

        // 6. 右键点击标签 1：触发 ContextMenu 时 tab_context_target 精确返回标签 1，且不误切激活标签。
        rt.pointer_move(tab1_bg_point);
        rt.pointer_down(tab1_bg_point, PointerButton::Right);
        rt.pointer_up(tab1_bg_point, PointerButton::Right);
        assert_eq!(
            rt.application().context_seen,
            Some(TabHitTarget { index: 1, id: 102 })
        );
        assert_eq!(
            rt.context().tab_context_target(TABS_KEY),
            Some(TabHitTarget { index: 1, id: 102 })
        );
        assert_eq!(
            rt.context().take_tab_context_target(TABS_KEY),
            Some(TabHitTarget { index: 1, id: 102 })
        );
        assert_eq!(rt.context().tab_context_target(TABS_KEY), None);
        assert_eq!(rt.context().tab_active(TABS_KEY), Some(0));

        // 7. 左键点击标签 1 主体：正常切换激活标签至 1；再点回标签 0 验证切换。
        rt.pointer_down(tab1_bg_point, PointerButton::Left);
        rt.pointer_up(tab1_bg_point, PointerButton::Left);
        assert_eq!(rt.context().tab_active(TABS_KEY), Some(1));
        rt.pointer_move(tab0_bg_point);
        rt.pointer_down(tab0_bg_point, PointerButton::Left);
        rt.pointer_up(tab0_bg_point, PointerButton::Left);
        assert_eq!(rt.context().tab_active(TABS_KEY), Some(0));
    }

    #[test]
    fn tabs_custom_strip_actions_hover_press_and_anchor_routing_round_trip() {
        use unbound_gpu::data::PrimType;
        use unbound_theme::Token;
        use unbound_widgets::{
            FluentIcon, TabItem, TabStripAction, TabViewStyle, TabWidthMode, TabsDesc, WidgetIcon,
        };

        const TABS_KEY: u64 = 7105;
        const ACTION_SPLIT_ID: u64 = 42;

        struct TabsActionApp {
            desc: TabsDesc,
        }

        impl Application for TabsActionApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.tabs(TABS_KEY, self.desc.clone());
            }
        }

        let desc = TabsDesc::new(Rect::new(0.0, 0.0, 640.0, 40.0), &[])
            .with_items(vec![TabItem::new(101, "Alpha"), TabItem::new(102, "Beta")])
            .with_style(TabViewStyle::ShellChrome)
            .with_width_mode(TabWidthMode::adaptive_default())
            .with_trailing_actions(vec![
                TabStripAction::new_tab(),
                TabStripAction::Separator,
                TabStripAction::tab_list_dropdown("New tab options"),
                TabStripAction::icon_button(
                    ACTION_SPLIT_ID,
                    WidgetIcon::fluent(FluentIcon::PanelLeft),
                    "Split view",
                ),
            ]);

        let mut rt = AppRuntime::new(
            TabsActionApp { desc: desc.clone() },
            Vec2::new(800.0, 200.0),
        );
        let _ = rt.frame(0.0);

        let rect = rt.widget_rect(TABS_KEY).expect("tabs mounted rect");
        let mut laid_desc = desc;
        laid_desc.rect = rect;

        let action_rect = laid_desc
            .action_rect_scrolled(ACTION_SPLIT_ID, 0.0)
            .expect("custom trailing action rect");
        let action_center = action_rect.center();

        let action_bg_fill = |rt: &AppRuntime<TabsActionApp>| -> u32 {
            let scene = rt.scene();
            let (s, e) = scene.node_spans[&TABS_KEY];
            scene.primitives[s as usize..e as usize]
                .iter()
                .find(|p| {
                    p.prim_type() == PrimType::RoundedRect
                        && (p.local_pos[0] - action_rect.origin.x).abs() < 1.0
                        && (p.size[0] - action_rect.size.x).abs() < 1.0
                        && (p.size[1] - action_rect.size.y).abs() < 1.0
                })
                .expect("custom action background rect")
                .fill_token_or_uv
        };

        assert_eq!(action_bg_fill(&rt), u32::from(Token::NONE.raw()));

        rt.pointer_move(action_center);
        let _ = rt.frame(0.064);
        assert_eq!(action_bg_fill(&rt), u32::from(Token::HOVER.raw()));

        rt.pointer_down(action_center, PointerButton::Left);
        let _ = rt.frame(0.080);
        assert_eq!(action_bg_fill(&rt), u32::from(Token::PRESSED.raw()));

        rt.pointer_up(action_center, PointerButton::Left);
        let (clicked_id, anchor) = rt
            .context()
            .take_tab_action_request(TABS_KEY)
            .expect("custom tab strip action click must be recorded");
        assert_eq!(clicked_id, ACTION_SPLIT_ID);
        assert!((anchor.origin.x - action_rect.origin.x).abs() < 1.0);
        assert!((anchor.size.x - action_rect.size.x).abs() < 1.0);
        assert_eq!(rt.context().take_tab_action_request(TABS_KEY), None);
    }

    #[test]
    fn context_menu_win11_render_sub_hits_and_click_activation_round_trip() {
        use unbound_gpu::data::PrimType;
        use unbound_theme::Token;
        use unbound_widgets::{
            CONTEXT_MENU_ITEM_HEIGHT, ContextMenuState, MENU_PANEL_PADDING, MENU_SEPARATOR_HEIGHT,
            MenuDesc, MenuItem, WidgetIcon,
        };

        const MENU_KEY: u64 = 7200;

        struct ContextMenuTestApp {
            menu_state: ContextMenuState,
            ext_handle: Option<ExternalTextureHandle>,
            activated_log: Vec<usize>,
        }

        impl Application for ContextMenuTestApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut (),
                _event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if let Some(idx) = ctx.take_context_menu_activated(MENU_KEY) {
                    self.activated_log.push(idx);
                    return EventOutcome::new(DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                // 声明右键目标按钮节点（仅作测试场景上下文；键不能取 1，因 1 为语义根保留键，这里用 100）。
                v.button(
                    100,
                    unbound_widgets::ButtonDesc::new(Rect::new(0.0, 0.0, 80.0, 30.0), "Target"),
                );
                let icon = self
                    .ext_handle
                    .map_or(WidgetIcon::None, |h| WidgetIcon::external_texture(h.0));
                let desc = MenuDesc::context_menu(
                    Rect::new(0.0, 0.0, 220.0, 0.0),
                    vec![
                        MenuItem::action("Open")
                            .with_widget_icon(icon)
                            .with_shortcut("Ctrl+O"),
                        MenuItem::separator(),
                        MenuItem::action("Disabled")
                            .disabled()
                            .with_shortcut("Ctrl+D"),
                        MenuItem::action("More").with_submenu(vec![MenuItem::action("Sub")]),
                        MenuItem::action("Delete").danger(true),
                    ],
                );
                v.context_menu(MENU_KEY, desc, &self.menu_state);
            }
        }

        let mut menu_state = ContextMenuState::new();
        menu_state.open_at(Vec2::new(80.0, 60.0), 100, None);
        let app = ContextMenuTestApp {
            menu_state,
            ext_handle: None,
            activated_log: Vec::new(),
        };
        let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 700.0));
        let ext_h =
            rt.asset_hub_mut()
                .upload_external_rgba8(16, 16, true, vec![255u8; 16 * 16 * 4]);
        rt.asset_hub_mut()
            .commit_external_texture_slot(ext_h, Ok(88));
        rt.application_mut().ext_handle = Some(ext_h);
        rt.invalidate();
        let _ = rt.frame(0.0);
        // 浮层（portal 层）在首帧挂载后次帧才进入图元收集，需再跑一帧才能断言 span。
        let _ = rt.frame(0.0);

        let widget_key = mix_key(MENU_KEY, 0x4354_584D);
        let prim_count_idle = rt.scene().primitives.len();
        let span = *rt
            .scene()
            .node_spans
            .get(&widget_key)
            .expect("context menu primitive span");
        let menu_prims = &rt.scene().primitives[span.0 as usize..span.1 as usize];

        // 1. 校验标签字形、ShortcutHint 快捷键纯弱文本（#1985 Plain 变体无键帽边框）、危险项前景色、禁用项前景色与外部彩色图标槽位。
        assert!(menu_prims.iter().any(|p| p.prim_type() == PrimType::Glyph
            && p.fill_token_or_uv == u32::from(Token::TEXT_PRIMARY.raw())));
        assert!(menu_prims.iter().any(|p| p.prim_type() == PrimType::Glyph
            && p.fill_token_or_uv == u32::from(Token::TEXT_SECONDARY.raw())));
        assert!(
            !menu_prims
                .iter()
                .any(|p| p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::SURFACE_RAISED.raw())
                    && p.border_token_or_tex == u32::from(Token::CONTROL_STROKE.raw()))
        );
        assert!(menu_prims.iter().any(|p| p.prim_type() == PrimType::Glyph
            && p.fill_token_or_uv == u32::from(Token::ERROR.raw())));
        assert!(menu_prims.iter().any(|p| p.prim_type() == PrimType::Glyph
            && p.fill_token_or_uv == u32::from(Token::TEXT_DISABLED.raw())));
        assert!(menu_prims.iter().any(|p| p.prim_type() == PrimType::Image
            && p.border_token_or_tex == 88
            && p.fill_token_or_uv == u32::from(Token::NONE.raw())));
        // 校验右键菜单自动接入 Win11 亚克力毛玻璃背板与 DWM 标准圆角。
        let menu_backdrop = rt
            .scene()
            .backdrops
            .iter()
            .find(|b| b.node == widget_key)
            .expect("context menu must register an acrylic backdrop request");
        assert_eq!(menu_backdrop.blur, unbound_widgets::MENU_BACKDROP_BLUR);
        assert_eq!(
            menu_backdrop.corner_radii,
            [unbound_widgets::MENU_RADIUS; 4]
        );
        assert!(menu_backdrop.z >= PORTAL_Z_BASE as u16);

        // 精确计算各行中心点（与 Win11 4px 内边距、32px 项高与 9px 分隔线对齐）。
        let row0_center = Vec2::new(
            80.0 + 110.0,
            60.0 + MENU_PANEL_PADDING + CONTEXT_MENU_ITEM_HEIGHT * 0.5,
        );
        let sep_center = Vec2::new(
            80.0 + 110.0,
            60.0 + MENU_PANEL_PADDING + CONTEXT_MENU_ITEM_HEIGHT + MENU_SEPARATOR_HEIGHT * 0.5,
        );
        let dis_center = Vec2::new(
            80.0 + 110.0,
            60.0 + MENU_PANEL_PADDING
                + CONTEXT_MENU_ITEM_HEIGHT
                + MENU_SEPARATOR_HEIGHT
                + CONTEXT_MENU_ITEM_HEIGHT * 0.5,
        );
        let danger_center = Vec2::new(
            80.0 + 110.0,
            60.0 + MENU_PANEL_PADDING
                + CONTEXT_MENU_ITEM_HEIGHT * 3.0
                + MENU_SEPARATOR_HEIGHT
                + CONTEXT_MENU_ITEM_HEIGHT * 0.5,
        );

        let pill_fill_at = |rt: &AppRuntime<ContextMenuTestApp>, row_y: f32| -> u32 {
            let s = rt.scene();
            let sp = s.node_spans[&widget_key];
            s.primitives[sp.0 as usize..sp.1 as usize]
                .iter()
                .find(|p| {
                    p.prim_type() == PrimType::RoundedRect
                        && p.size[0] > 180.0
                        && p.size[1] < CONTEXT_MENU_ITEM_HEIGHT
                        && (p.local_pos[1] - (row_y - (CONTEXT_MENU_ITEM_HEIGHT - 4.0) * 0.5)).abs()
                            < 2.0
                })
                .expect("menu item pill primitive")
                .fill_token_or_uv
        };

        // 2. 悬停与按下项 0：仅项 0 切换为 HOVER / PRESSED，危险项保持透明，且图元总数恒定。
        rt.pointer_move(row0_center);
        let _ = rt.frame(0.016);
        assert_eq!(rt.scene().primitives.len(), prim_count_idle);
        assert_eq!(
            pill_fill_at(&rt, row0_center.y),
            u32::from(Token::HOVER.raw())
        );
        assert_eq!(
            pill_fill_at(&rt, danger_center.y),
            u32::from(Token::NONE.raw())
        );

        rt.pointer_down(row0_center, PointerButton::Left);
        let _ = rt.frame(0.032);
        assert_eq!(rt.scene().primitives.len(), prim_count_idle);
        assert_eq!(
            pill_fill_at(&rt, row0_center.y),
            u32::from(Token::PRESSED.raw())
        );
        assert_eq!(
            pill_fill_at(&rt, danger_center.y),
            u32::from(Token::NONE.raw())
        );

        // 3. 左键释放项 0：触发激活并被应用消费一次，二次读取返回 None。
        rt.pointer_up(row0_center, PointerButton::Left);
        assert_eq!(rt.application().activated_log, vec![0]);
        assert_eq!(rt.context().take_context_menu_activated(MENU_KEY), None);

        // 4. 点击分隔线与禁用项：不触发激活。
        rt.pointer_move(sep_center);
        rt.pointer_down(sep_center, PointerButton::Left);
        rt.pointer_up(sep_center, PointerButton::Left);
        assert_eq!(rt.application().activated_log, vec![0]);
        assert_eq!(rt.context().take_context_menu_activated(MENU_KEY), None);

        rt.pointer_move(dis_center);
        rt.pointer_down(dis_center, PointerButton::Left);
        rt.pointer_up(dis_center, PointerButton::Left);
        assert_eq!(rt.application().activated_log, vec![0]);
        assert_eq!(rt.context().take_context_menu_activated(MENU_KEY), None);

        // 5. 点击危险项（索引 4）：精确回传 Some(4)。
        rt.pointer_move(danger_center);
        rt.pointer_down(danger_center, PointerButton::Left);
        rt.pointer_up(danger_center, PointerButton::Left);
        assert_eq!(rt.application().activated_log, vec![0, 4]);
        assert_eq!(rt.context().take_context_menu_activated(MENU_KEY), None);
    }

    #[test]
    fn tree_view_hover_on_other_row_after_selection_stays_stable_across_frames() {
        use unbound_gpu::data::PrimType;
        use unbound_theme::Token;
        use unbound_widgets::{TreeViewDensity, TreeViewDesc, TreeViewState};
        use unbound_world::TreeRow;

        struct TreeHoverApp {
            tree_state: RefCell<TreeViewState>,
            move_events: Vec<(Option<u64>, Option<u64>)>,
        }
        impl Application for TreeHoverApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut (),
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::PointerMove { hovered, .. } => {
                        self.move_events.push((hovered, ctx.hovered));
                        EventOutcome::new(DirtyFlags::PAINT)
                    }
                    AppEvent::Click { node, .. } => {
                        if (1001..=1004).contains(&node) {
                            self.tree_state.borrow_mut().select(node, false);
                            return EventOutcome::new(DirtyFlags::ALL);
                        }
                        EventOutcome::new(DirtyFlags::NONE)
                    }
                    _ => EventOutcome::new(DirtyFlags::NONE),
                }
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.tree_view(
                    50,
                    TreeViewDesc::new(Rect::new(0.0, 0.0, 220.0, 140.0))
                        .with_density(TreeViewDensity::Compact)
                        .with_navigation_pane(true),
                    &mut self.tree_state.borrow_mut(),
                );
            }
        }

        let mut tree = TreeViewState::new_with_density(TreeViewDensity::Compact);
        let roots: Vec<TreeRow> = (1001..=1004).map(|id| TreeRow::new(id, 0, false)).collect();
        tree.rebuild(&roots, |_| Vec::new());
        for (i, id) in (1001u64..=1004).enumerate() {
            tree.set_row_label(id, format!("Folder {i}"));
        }

        let mut rt = AppRuntime::new(
            TreeHoverApp {
                tree_state: RefCell::new(tree),
                move_events: Vec::new(),
            },
            Vec2::new(400.0, 300.0),
        );
        let _ = rt.frame(0.0);

        let tree_rect = rt.widget_rect(50).expect("tree view laid out");
        let row_h = TreeViewDensity::Compact.row_height();
        let row0_pos = Vec2::new(tree_rect.origin.x + 80.0, tree_rect.origin.y + row_h * 0.5);
        let row1_pos = Vec2::new(tree_rect.origin.x + 80.0, tree_rect.origin.y + row_h * 1.5);

        // 1. 点击选中第 0 行（1001）。
        rt.pointer_move(row0_pos);
        rt.pointer_down(row0_pos, PointerButton::Left);
        rt.pointer_up(row0_pos, PointerButton::Left);
        let _ = rt.frame(0.016);
        assert!(
            rt.application()
                .tree_state
                .borrow()
                .selected
                .contains(&1001)
        );

        // 2. 将指针移动到第 1 行（1002），校验事件与上下文即时同步且无滞后。
        rt.application_mut().move_events.clear();
        rt.pointer_move(row1_pos);
        assert_eq!(rt.context().hovered, Some(1002));
        assert_eq!(
            rt.application().move_events,
            vec![(Some(1002), Some(1002))],
            "PointerMove must carry hit target and sync ctx.hovered before reduce"
        );

        let row_bg_fill = |rt: &AppRuntime<TreeHoverApp>, row_id: u64| -> Option<u32> {
            let scene = rt.scene();
            let (start, end) = scene.node_spans[&row_id];
            scene.primitives[start as usize..end as usize]
                .iter()
                .find(|p| p.prim_type() == PrimType::RoundedRect && p.size[0] > 100.0)
                .map(|p| p.fill_token_or_uv)
        };

        // 3. 连续 6 帧（含静止帧与同行业内微移帧）验证 ctx.hovered 与选中/悬停高亮全程稳定无闪烁。
        for step in 0..6u32 {
            if step % 2 == 1 {
                rt.pointer_move(Vec2::new(row1_pos.x + step as f32, row1_pos.y));
            }
            let _ = rt.frame(0.016 * (step + 2) as f32);
            assert_eq!(
                rt.context().hovered,
                Some(1002),
                "frame {step}: ctx.hovered must remain on hovered row 1002"
            );
            assert_eq!(
                row_bg_fill(&rt, 1001),
                Some(u32::from(Token::NAV_SELECTED.raw())),
                "frame {step}: selected row 1001 must keep NAV_SELECTED"
            );
            assert_eq!(
                row_bg_fill(&rt, 1002),
                Some(u32::from(Token::NAV_HOVER.raw())),
                "frame {step}: hovered row 1002 must keep NAV_HOVER without flickering"
            );
            assert_eq!(
                row_bg_fill(&rt, 1003),
                Some(u32::from(Token::NONE.raw())),
                "frame {step}: idle row 1003 must remain transparent"
            );
        }
    }

    #[test]
    fn col_grow_sets_zero_min_height_so_bottom_bar_stays_in_viewport() {
        struct ColGrowApp;
        impl Application for ColGrowApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                let root_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0));
                v.container(1, root_desc, |root| {
                    root.col_grow(2, 0.0, |middle| {
                        // 超高子项模拟长内容列表，验证不会撑破父容器把底部状态栏挤出视口。
                        middle.button(
                            3,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 200.0, 900.0), "Tall"),
                        );
                    });
                    root.button(
                        4,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 200.0, 28.0), "Status"),
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(ColGrowApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);
        let status_rect = rt.widget_rect(4).expect("status bar laid out");
        assert!(
            status_rect.max().y <= 300.5,
            "bottom bar must stay within 300px viewport, got {:?}",
            status_rect
        );
    }

    #[test]
    fn app_context_window_hooks_enqueue_commands_and_cancel_drag() {
        struct HookTestApp;
        impl Application for HookTestApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut (),
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::Custom { id: 1, .. } => {
                        ctx.set_ime_cursor_area(12, 34, 2, 20);
                        ctx.set_window_visible(false);
                        ctx.hide_window_after_present();
                        ctx.activate_window_foreground();
                        ctx.set_window_bounds(100, 200, 1280, 720);
                        ctx.set_window_outer_rect_current(unbound_platform::ScreenRect::new(
                            120, 220, 1280, 720,
                        ));
                        ctx.set_window_min_size(Some((640, 400)));
                        ctx.set_window_max_size(Some((1920, 1080)));
                        ctx.set_window_maximized(true);
                        ctx.set_window_maximized_with_bounds(
                            false,
                            Some(unbound_platform::ScreenRect::new(80, 90, 1000, 700)),
                        );
                        ctx.set_taskbar_progress(
                            40,
                            100,
                            unbound_platform::TaskbarProgressState::Normal,
                        );
                    }
                    AppEvent::Custom { id: 2, .. } => {
                        ctx.cancel_drag();
                    }
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.button(
                    10,
                    ButtonDesc::new(Rect::new(10.0, 10.0, 120.0, 36.0), "DragTarget"),
                );
            }
        }

        let mut rt = AppRuntime::new(HookTestApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        // 验证窗口钩子命令按序入队并可被运行器完整排空。
        let _ = rt.dispatch(AppEvent::Custom {
            id: 1,
            payload: String::new(),
        });
        let cmds = rt.drain_window_commands();
        assert_eq!(
            cmds,
            vec![
                WindowCommand::SetImeCursorArea {
                    x: 12,
                    y: 34,
                    width: 2,
                    height: 20,
                },
                WindowCommand::SetVisible(false),
                WindowCommand::HideAfterCleanPresent,
                WindowCommand::ActivateForeground,
                WindowCommand::SetOuterPosition { x: 100, y: 200 },
                WindowCommand::SetInnerSize {
                    width: 1280,
                    height: 720,
                },
                WindowCommand::SetOuterRect(unbound_platform::ScreenRect::new(120, 220, 1280, 720)),
                WindowCommand::SetMinSize(Some((640, 400))),
                WindowCommand::SetMaxSize(Some((1920, 1080))),
                WindowCommand::SetMaximized {
                    maximized: true,
                    normal_bounds: None,
                },
                WindowCommand::SetMaximized {
                    maximized: false,
                    normal_bounds: Some(unbound_platform::ScreenRect::new(80, 90, 1000, 700)),
                },
                WindowCommand::SetTaskbarProgress {
                    completed: 40,
                    total: 100,
                    state: unbound_platform::TaskbarProgressState::Normal,
                },
            ]
        );
        assert!(rt.drain_window_commands().is_empty());

        // 按下按钮建立指针捕获，再经 AppContext::cancel_drag 清除捕获状态。
        let _ = rt.pointer_down(Vec2::new(30.0, 24.0), PointerButton::Left);
        assert_eq!(rt.context().pressed, Some(10));
        let _ = rt.dispatch(AppEvent::Custom {
            id: 2,
            payload: String::new(),
        });
        assert_eq!(rt.context().pressed, None);
        assert_eq!(rt.router().pointer().pressed(), None);
    }

    #[test]
    fn title_bar_software_drag_suppresses_start_drag_and_dispatches_drag_events() {
        #[derive(Default)]
        struct DragLog {
            pointer_down_on_bar: bool,
            drag_started: bool,
            drag_deltas: Vec<Vec2>,
            pointer_up: bool,
        }

        struct SoftwareDragApp;
        impl Application for SoftwareDragApp {
            type State = DragLog;
            fn init(&mut self, _: &mut AppContext) -> DragLog {
                DragLog::default()
            }
            fn reduce(
                &mut self,
                state: &mut DragLog,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::PointerDown {
                        target: Some(unbound_widgets::TITLE_BAR_DRAG_ID),
                        button: PointerButton::Left,
                        click_count: 1,
                        ..
                    } => {
                        state.pointer_down_on_bar = true;
                    }
                    AppEvent::DragStart { .. } => {
                        state.drag_started = true;
                    }
                    AppEvent::Drag { delta, .. } => {
                        state.drag_deltas.push(delta);
                        ctx.set_window_outer_position(
                            100 + delta.x.round() as i32,
                            50 + delta.y.round() as i32,
                        );
                    }
                    AppEvent::PointerUp { .. } => {
                        state.pointer_up = true;
                    }
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &DragLog, v: &mut ViewBuilder<'_>) {
                v.title_bar_with(
                    unbound_widgets::TitleBarDesc::new("Software Drag").software_drag(true),
                );
            }
        }

        let mut rt = AppRuntime::new(SoftwareDragApp, Vec2::new(640.0, 360.0));
        let _ = rt.frame(0.0);

        // Press inside the title bar drag region and drag across the threshold.
        let _ = rt.pointer_down(Vec2::new(120.0, 14.0), PointerButton::Left);
        let cmds_after_down = rt.drain_window_commands();
        assert!(
            !cmds_after_down.contains(&WindowCommand::StartDrag),
            "software_drag title bar must not emit WindowCommand::StartDrag"
        );
        assert!(rt.state().pointer_down_on_bar);

        let _ = rt.pointer_move(Vec2::new(150.0, 24.0));
        assert!(rt.state().drag_started);

        let _ = rt.pointer_move(Vec2::new(180.0, 44.0));
        assert!(!rt.state().drag_deltas.is_empty());

        let drag_cmds = rt.drain_window_commands();
        assert!(
            drag_cmds
                .iter()
                .any(|c| matches!(c, WindowCommand::SetOuterPosition { .. })),
            "app must be able to drive SetOuterPosition during software drag"
        );

        let _ = rt.pointer_up(Vec2::new(180.0, 44.0), PointerButton::Left);
        assert!(rt.state().pointer_up);

        // Double-click on the drag region still emits ToggleMaximize.
        let _ = rt.pointer_down(Vec2::new(120.0, 14.0), PointerButton::Left);
        let _ = rt.pointer_up(Vec2::new(120.0, 14.0), PointerButton::Left);
        let _ = rt.drain_window_commands();
        let _ = rt.pointer_down(Vec2::new(120.0, 14.0), PointerButton::Left);
        assert_eq!(
            rt.drain_window_commands(),
            vec![WindowCommand::ToggleMaximize]
        );
    }

    #[test]
    fn title_bar_default_mode_preserves_start_drag_command() {
        struct DefaultBarApp;
        impl Application for DefaultBarApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.title_bar("Default Drag");
            }
        }

        let mut rt = AppRuntime::new(DefaultBarApp, Vec2::new(640.0, 360.0));
        let _ = rt.frame(0.0);

        let _ = rt.pointer_down(Vec2::new(120.0, 14.0), PointerButton::Left);
        assert_eq!(rt.drain_window_commands(), vec![WindowCommand::StartDrag]);
    }

    #[test]
    fn os_appearance_and_lifecycle_events_update_snapshots_and_dispatch() {
        struct EventRecorder {
            seen: Vec<String>,
        }
        impl Application for EventRecorder {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), event: AppEvent, _: &mut AppContext) -> EventOutcome {
                match event {
                    AppEvent::SystemAccentChanged { .. } => self.seen.push("accent".to_owned()),
                    AppEvent::SystemTransparencyChanged { enabled } => {
                        self.seen.push(format!("transparency:{enabled}"));
                    }
                    AppEvent::SystemWallpaperChanged => self.seen.push("wallpaper".to_owned()),
                    AppEvent::DisplayTopologyChanged => self.seen.push("display".to_owned()),
                    AppEvent::MonitorChanged { monitor_id } => {
                        self.seen.push(format!("monitor:{monitor_id}"));
                    }
                    AppEvent::VirtualDesktopChanged => self.seen.push("vdesktop".to_owned()),
                    AppEvent::WindowMinimized(m) => self.seen.push(format!("min:{m}")),
                    AppEvent::WindowVisibilityChanged(v) => self.seen.push(format!("vis:{v}")),
                    AppEvent::WindowOccluded(o) => self.seen.push(format!("occ:{o}")),
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::PAINT)
            }
            fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
        }

        let mut rt = AppRuntime::new(EventRecorder { seen: Vec::new() }, Vec2::new(640.0, 360.0));
        let accent = unbound_math::Color::from_srgb8(0x12, 0x34, 0x56, 0xFF);
        let _ = rt.notify_system_accent_changed(accent);
        assert_eq!(rt.context().os_system_accent(), Some(accent));
        assert_eq!(rt.context().resolved_system_accent(), Some(accent));

        // 关闭跟随系统强调色后，不改变内存快照但解析结果为 None。
        rt.context_mut().set_follow_system_accent(false);
        assert_eq!(rt.context().os_system_accent(), Some(accent));
        assert_eq!(rt.context().resolved_system_accent(), None);

        // 显式覆盖色始终优先。
        let custom = unbound_math::Color::from_srgb8(0xAA, 0xBB, 0xCC, 0xFF);
        rt.context_mut().set_system_accent(Some(custom));
        assert_eq!(rt.context().resolved_system_accent(), Some(custom));

        let _ = rt.notify_system_transparency_changed(false);
        assert!(!rt.context().os_transparency_enabled());
        assert!(!rt.context().transparency_enabled());

        let _ = rt.notify_system_wallpaper_changed();
        let _ = rt.notify_display_topology_changed();
        let _ = rt.notify_monitor_changed(77);
        let _ = rt.notify_virtual_desktop_changed();
        let _ = rt.set_window_minimized(true);
        let _ = rt.set_window_visible(false);
        let _ = rt.set_window_occluded(true);

        assert_eq!(
            rt.app().seen,
            vec![
                "accent",
                "transparency:false",
                "wallpaper",
                "display",
                "monitor:77",
                "vdesktop",
                "min:true",
                "vis:false",
                "occ:true",
            ]
        );
    }

    #[test]
    fn app_context_always_on_top_query_and_command_roundtrip() {
        struct PinApp {
            observed_in_view: bool,
        }
        impl Application for PinApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut (),
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Custom { id: 1, .. } = event {
                    ctx.set_always_on_top(!ctx.is_always_on_top());
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                self.observed_in_view = v.ctx.is_always_on_top();
            }
        }

        let mut rt = AppRuntime::new(
            PinApp {
                observed_in_view: false,
            },
            Vec2::new(400.0, 300.0),
        );
        let _ = rt.frame(0.0);
        assert!(!rt.context().is_always_on_top());
        assert!(!rt.is_always_on_top());
        assert!(!rt.app().observed_in_view);

        let _ = rt.dispatch(AppEvent::Custom {
            id: 1,
            payload: String::new(),
        });
        assert_eq!(
            rt.drain_window_commands(),
            vec![WindowCommand::SetAlwaysOnTop(true)]
        );

        rt.sync_window_always_on_top(true);
        let _ = rt.frame(0.0);
        assert!(rt.context().is_always_on_top());
        assert!(rt.is_always_on_top());
        assert!(rt.app().observed_in_view);

        let _ = rt.dispatch(AppEvent::Custom {
            id: 1,
            payload: String::new(),
        });
        assert_eq!(
            rt.drain_window_commands(),
            vec![WindowCommand::SetAlwaysOnTop(false)]
        );
    }

    #[test]
    fn close_requested_can_be_intercepted_or_confirmed_and_moved_is_deduplicated() {
        struct CloseAndMoveApp {
            allow_close: bool,
            close_requests: usize,
            moved_positions: Vec<(i32, i32)>,
        }

        impl Application for CloseAndMoveApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) {}

            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::Custom { id: 1, .. } => {
                        self.allow_close = true;
                        EventOutcome::new(DirtyFlags::NONE)
                    }
                    AppEvent::CloseRequested => {
                        self.close_requests += 1;
                        if self.allow_close {
                            ctx.close_window(ctx.window_id());
                        }
                        EventOutcome::new(DirtyFlags::PAINT)
                    }
                    AppEvent::Moved { x, y } => {
                        self.moved_positions.push((x, y));
                        EventOutcome::new(DirtyFlags::NONE)
                    }
                    _ => EventOutcome::new(DirtyFlags::NONE),
                }
            }

            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let mut rt = AppRuntime::new(
            CloseAndMoveApp {
                allow_close: false,
                close_requests: 0,
                moved_positions: Vec::new(),
            },
            Vec2::new(800.0, 600.0),
        );
        rt.set_window_screen_origin((0, 0), unbound_platform::WindowId(42));
        rt.set_window_normal_bounds(Some(unbound_platform::ScreenRect::new(100, 120, 800, 600)));

        // 拦截关闭：派发 CloseRequested 后不产生关窗命令。
        let _ = rt.request_close();
        assert_eq!(rt.app().close_requests, 1);
        assert!(rt.drain_window_commands().is_empty());

        // 放行关闭：应用显式调用 close_window 后产生 CloseWindow 命令。
        let _ = rt.dispatch(AppEvent::Custom {
            id: 1,
            payload: String::new(),
        });
        let _ = rt.request_close();
        assert_eq!(rt.app().close_requests, 2);
        assert_eq!(
            rt.drain_window_commands(),
            vec![WindowCommand::CloseWindow(unbound_platform::WindowId(42))]
        );

        // 移动事件去重：连续相同坐标仅派发一次。
        let _ = rt.window_moved(240, 180);
        let _ = rt.window_moved(240, 180);
        let _ = rt.window_moved(320, 260);
        assert_eq!(rt.app().moved_positions, vec![(240, 180), (320, 260)]);
        assert_eq!(rt.outer_position(), (320, 260));
        assert_eq!(
            rt.normal_bounds(),
            Some(unbound_platform::ScreenRect::new(100, 120, 800, 600))
        );
    }

    #[test]
    fn window_occluded_dispatches_only_on_state_transition() {
        struct OcclusionApp {
            transitions: Vec<bool>,
            total_events: usize,
        }

        impl Application for OcclusionApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) {}

            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                self.total_events += 1;
                if let AppEvent::WindowOccluded(occluded) = event {
                    self.transitions.push(occluded);
                    return EventOutcome::new(DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let mut rt = AppRuntime::new(
            OcclusionApp {
                transitions: Vec::new(),
                total_events: 0,
            },
            Vec2::new(640.0, 480.0),
        );
        assert!(!rt.context().is_window_occluded());
        assert_eq!(rt.set_window_occluded(false), DirtyFlags::NONE);
        assert_ne!(rt.set_window_occluded(true), DirtyFlags::NONE);
        assert!(rt.context().is_window_occluded());
        assert_eq!(rt.set_window_occluded(true), DirtyFlags::NONE);
        assert_ne!(rt.set_window_occluded(false), DirtyFlags::NONE);
        assert!(!rt.context().is_window_occluded());
        assert_eq!(rt.app().transitions, vec![true, false]);
        assert_eq!(rt.app().total_events, 2);
    }

    #[test]
    fn procedural_grid_and_vertical_slider_layout_and_emit_cleanly() {
        struct GridAndSliderApp;

        impl Application for GridAndSliderApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) {}

            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.row(1, |ui| {
                    ui.procedural_grid(
                        101,
                        ProceduralGridDesc::new(Rect::new(0.0, 0.0, 256.0, 192.0))
                            .with_minor_spacing(16.0)
                            .with_major_spacing(64.0),
                    );
                    ui.slider(102, SliderDesc::vertical(25.0, 0.0, 100.0));
                });
            }
        }

        let mut rt = AppRuntime::new(GridAndSliderApp, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);

        let grid_prims: Vec<_> = rt
            .scene()
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::ProceduralGrid)
            .collect();
        assert_eq!(grid_prims.len(), 1);
        assert_eq!(grid_prims[0].size, [256.0, 192.0]);
        let grid_pl = rt.scene().payloads[grid_prims[0].extra_payload_idx as usize];
        assert_eq!(grid_pl.p1, [16.0, 64.0]);

        let slider_rect = rt.widget_rect(102).expect("vertical slider rect");
        assert!(slider_rect.height() >= 160.0);
        assert!(slider_rect.width() < slider_rect.height());

        // 点击垂直滑块顶部应将值设为 max (100.0)。
        let top_click = Vec2::new(slider_rect.center().x, slider_rect.origin.y + 0.5);
        let _ = rt.pointer_move(top_click);
        let _ = rt.pointer_down(top_click, PointerButton::Left);
        assert!((rt.context().slider_value(102).unwrap_or(0.0) - 100.0).abs() < 1.0);
    }

    #[test]
    fn canvas_draw_list_emits_1200_primitives_with_single_taffy_node() {
        struct DrawListApp;

        impl Application for DrawListApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) {}

            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                let mut commands = Vec::with_capacity(1200);
                for i in 0..1000 {
                    commands.push(Draw2dCommand::rect(
                        Rect::new(i as f32 * 0.5, 10.0, 0.4, 80.0),
                        unbound_theme::Token::ACCENT,
                    ));
                }
                for i in 0..199 {
                    commands.push(Draw2dCommand::line(
                        Vec2::new(i as f32 * 4.0, 0.0),
                        Vec2::new(i as f32 * 4.0, 12.0),
                        unbound_theme::Token::CARD_BORDER,
                        1.0,
                    ));
                }
                commands.push(Draw2dCommand::polyline(
                    vec![Vec2::new(0.0, 50.0), Vec2::new(800.0, 50.0)],
                    unbound_theme::Token::TEXT_PRIMARY,
                    1.5,
                    false,
                ));
                ui.canvas_draw_list(100, Some(Vec2::new(800.0, 200.0)), commands);
            }
        }

        let mut rt = AppRuntime::new(DrawListApp, Vec2::new(800.0, 400.0));
        let _ = rt.frame(0.0);
        // 仅存在根容器 + 1 个 CanvasDrawList Taffy 节点，绝不拆分出 1200 个子布局节点。
        assert_eq!(rt.world().len(), 2);
        assert!(rt.collector.primitives.len() >= 1200);
        assert_eq!(rt.collector.primitives.len(), 1200);
    }

    #[test]
    fn canvas_draw_list_batches_1000_plus_mixed_rects_glyphs_and_text_in_single_taffy_node() {
        struct MixedDrawListApp;

        impl Application for MixedDrawListApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) {}

            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                let mut commands = Vec::with_capacity(1100);
                for i in 0..500 {
                    commands.push(Draw2dCommand::rounded_rect(
                        Rect::new((i % 25) as f32 * 30.0, (i / 25) as f32 * 18.0, 26.0, 14.0),
                        [3.0; 4],
                        unbound_theme::Token::SURFACE_RAISED,
                    ));
                }
                for i in 0..200 {
                    commands.push(Draw2dCommand::solid_rect_rgba(
                        Rect::new(
                            (i % 25) as f32 * 30.0,
                            380.0 + (i / 25) as f32 * 18.0,
                            24.0,
                            14.0,
                        ),
                        [80, 140, 220, 255],
                        2.0,
                    ));
                }
                for i in 0..250 {
                    commands.push(Draw2dCommand::glyph_char(
                        Rect::new(
                            (i % 25) as f32 * 30.0,
                            540.0 + (i / 25) as f32 * 24.0,
                            20.0,
                            20.0,
                        ),
                        'A',
                        16.0,
                        unbound_theme::Token::TEXT_PRIMARY,
                    ));
                }
                for i in 0..150 {
                    commands.push(Draw2dCommand::text(
                        Rect::new(
                            (i % 15) as f32 * 50.0,
                            800.0 + (i / 15) as f32 * 18.0,
                            44.0,
                            16.0,
                        ),
                        "ID",
                        12.0,
                        unbound_theme::Token::TEXT_SECONDARY,
                    ));
                }
                ui.canvas_draw_list(101, Some(Vec2::new(800.0, 1000.0)), commands);
            }
        }

        let mut rt = AppRuntime::new(MixedDrawListApp, Vec2::new(800.0, 1000.0));
        let _ = rt.frame(0.0);
        // Only the root container + 1 CanvasDrawList Taffy node exist; zero extra layout nodes.
        assert_eq!(rt.world().len(), 2);
        assert!(
            rt.collector.primitives.len() > 1000,
            "expected >1000 batched primitives, got {}",
            rt.collector.primitives.len()
        );

        let a_glyphs: Vec<&unbound_gpu::data::GpuPrimitiveInstance> = rt
            .collector
            .primitives
            .iter()
            .filter(|p| {
                matches!(
                    p.prim_type(),
                    unbound_gpu::data::PrimType::Glyph | unbound_gpu::data::PrimType::GlyphColor
                ) && p.fill_token_or_uv == u32::from(unbound_theme::Token::TEXT_PRIMARY.raw())
            })
            .collect();
        assert_eq!(a_glyphs.len(), 250);
        let first_layer = a_glyphs[0].border_token_or_tex;
        let first_pl = rt.collector.payloads[a_glyphs[0].extra_payload_idx as usize];
        for prim in &a_glyphs[1..] {
            assert_eq!(prim.border_token_or_tex, first_layer);
            let pl = rt.collector.payloads[prim.extra_payload_idx as usize];
            assert_eq!(pl.p0, first_pl.p0);
            assert_eq!(pl.p1, first_pl.p1);
        }
        assert!(
            rt.glyph_cache.resident_glyphs() <= 8,
            "expected identical glyphs to reuse a single atlas slot, got {} resident glyphs",
            rt.glyph_cache.resident_glyphs()
        );
    }

    #[test]
    fn canvas_tile_layer_emits_zero_taffy_nodes_with_filter_affine_and_stale_dim() {
        struct TileLayerApp;

        impl Application for TileLayerApp {
            type State = Option<ExternalTextureHandle>;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                None
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                if let Some(handle) = *state {
                    let tiles = vec![
                        CanvasTileDraw::external(
                            handle.0,
                            Rect::new(0.0, 0.0, 512.0, 512.0),
                            [4.0 / 520.0, 4.0 / 520.0, 516.0 / 520.0, 516.0 / 520.0],
                        )
                        .with_filter(ExternalTextureFilter::Lanczos3)
                        .with_channel_mask(ImageChannelMask::Red)
                        .with_enable_alpha(false)
                        .with_rotation_flip(0.5, true, false)
                        .with_fallback(true)
                        .with_fallback_dim([0, 0, 0, 64]),
                    ];
                    ui.canvas_tile_layer(tiles);
                }
            }
        }

        let mut rt = AppRuntime::new(TileLayerApp, Vec2::new(1024.0, 768.0));
        let handle =
            rt.asset_hub_mut()
                .upload_external_rgba8(520, 520, true, vec![255u8; 520 * 520 * 4]);
        rt.asset_hub_mut()
            .commit_external_texture_slot(handle, Ok(48));
        *rt.state_mut() = Some(handle);
        let _ = rt.frame(0.0);

        // 仅存在根容器 1 个 Taffy 节点，canvas_tile_layer 零节点直通发射。
        assert_eq!(rt.world().len(), 1);
        assert_eq!(rt.collector.primitives.len(), 2);
        assert_eq!(rt.collector.payloads.len(), 1);
        assert_eq!(rt.collector.transforms.len(), 2);
        assert_eq!(
            rt.collector.payloads[0].image_filter(),
            ExternalTextureFilter::Lanczos3
        );
        assert!(rt.collector.payloads[0].image_has_halo_uv());
        assert_eq!(rt.collector.primitives[0].border_token_or_tex, 48);
        assert_eq!(rt.collector.primitives[0].transform_idx, 1);
        assert_eq!(rt.collector.primitives[1].transform_idx, 1);
    }

    #[test]
    fn app_context_registers_and_unregisters_custom_cursor() {
        struct CursorApp;

        impl Application for CursorApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let mut rt = AppRuntime::new(CursorApp, Vec2::new(320.0, 240.0));
        let ctx = rt.context_mut();
        let invalid = ctx.register_custom_cursor(&[], 0, 0, 0, 0);
        assert_eq!(invalid, CustomCursorId(0));
        assert!(
            ctx.try_register_custom_cursor(&[0; 8], 4, 4, 0, 0)
                .is_none()
        );

        let rgba = vec![255u8; 8 * 8 * 4];
        let id = ctx.register_custom_cursor(&rgba, 8, 8, 3, 4);
        assert_ne!(id.raw(), 0);
        assert_eq!(
            cursor_icon_from_kind(CursorKind::from(id)),
            unbound_platform::CursorIcon::Custom(id.raw())
        );
        assert!(ctx.unregister_custom_cursor(id));
        assert!(!ctx.unregister_custom_cursor(id));
    }

    #[test]
    fn portal_overlay_layer_step_1000_isolates_external_texture_and_allows_low_z_under_box_surface()
    {
        struct TwoLayerPortalApp;
        impl Application for TwoLayerPortalApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                let bounds = Rect::new(0.0, 0.0, 400.0, 300.0);
                // 低层级背景外部纹理（with_z(10)）应位于同层 BoxSurface（>= 80）之下。
                ui.container(
                    10,
                    RawNodeDesc::container()
                        .size(200.0, 120.0)
                        .fill(u32::from(unbound_theme::Token::SURFACE.raw())),
                    |ui| {
                        ui.image_external_with(
                            11,
                            ExternalTextureDesc::new(
                                ExternalTextureHandle(1),
                                Vec2::new(100.0, 60.0),
                                unbound_widgets::ObjectFit::Contain,
                            )
                            .with_z(10),
                        );
                    },
                );

                // 第 1 层 Modal Portal 含默认 ExternalTexture（z 偏移 690 -> MODAL_BASE + 690）。
                ui.overlay_layer(
                    100,
                    unbound_widgets::overlay::OverlayEntry::modal(
                        100,
                        bounds,
                        ScopeId::from_raw(100),
                    ),
                    |ui| {
                        ui.image_external_with(
                            101,
                            ExternalTextureDesc::new(
                                ExternalTextureHandle(2),
                                Vec2::new(120.0, 80.0),
                                unbound_widgets::ObjectFit::Contain,
                            ),
                        );
                    },
                );

                // 第 2 层 Modal Portal 含 BoxSurface + Badge + Text（z_base = MODAL_BASE + 1000，严格压过第 1 层）。
                ui.overlay_layer(
                    200,
                    unbound_widgets::overlay::OverlayEntry::modal(
                        200,
                        bounds,
                        ScopeId::from_raw(200),
                    ),
                    |ui| {
                        ui.container(
                            201,
                            RawNodeDesc::container()
                                .size(180.0, 100.0)
                                .fill(u32::from(unbound_theme::Token::SURFACE_RAISED.raw())),
                            |ui| {
                                ui.badge(
                                    202,
                                    unbound_widgets::BadgeDesc::new(
                                        Rect::new(0.0, 0.0, 48.0, 20.0),
                                        "NEW",
                                    ),
                                );
                                ui.text(203, "Top Portal", TextStyle::default());
                            },
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(TwoLayerPortalApp, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);
        let prims = &rt.collector.primitives;

        // 1. 验证低层 with_z(10) ExternalTexture 严格低于同层 BoxSurface（80..=480）。
        let low_box_z = prims
            .iter()
            .filter(|p| p.depth_u16() < PORTAL_Z_BASE as u16)
            .map(|p| p.depth_u16())
            .filter(|&z| (80..=480).contains(&z))
            .min()
            .expect("base BoxSurface primitive");
        assert!(
            low_box_z >= 80,
            "base BoxSurface should be >= 80, got {low_box_z}"
        );

        // 2. 验证第 2 层 Modal Portal（>= MODAL_BASE + 1000）的 BoxSurface 严格高于第 1 层 Modal Portal（MODAL_BASE..MODAL_BASE + 1000）的所有图元。
        let modal_base = unbound_abi::LayerTier::MODAL_STACK_BASE;
        let modal_layer2_base =
            modal_base.saturating_add(unbound_abi::LayerTier::MODAL_STACK_STRIDE);
        let layer1_max_z = prims
            .iter()
            .map(|p| p.depth_u16())
            .filter(|&z| (modal_base..modal_layer2_base).contains(&z))
            .max()
            .expect("layer 1 primitives");
        let layer2_min_z = prims
            .iter()
            .map(|p| p.depth_u16())
            .filter(|&z| z >= modal_layer2_base)
            .min()
            .expect("layer 2 primitives");
        assert!(
            layer2_min_z > layer1_max_z,
            "layer 2 min z ({layer2_min_z}) must strictly exceed layer 1 max z ({layer1_max_z})"
        );
    }

    #[test]
    fn portal_scroll_view_consumes_and_blocks_wheel_on_overscroll() {
        struct PortalScrollApp {
            wheel_events: usize,
        }
        impl Application for PortalScrollApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                if matches!(event, AppEvent::Wheel { .. }) {
                    self.wheel_events += 1;
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.overlay_layer(
                    500,
                    unbound_widgets::overlay::OverlayEntry::modal(
                        500,
                        Rect::new(0.0, 0.0, 300.0, 200.0),
                        ScopeId::from_raw(500),
                    ),
                    |ui| {
                        ui.scroll_view(
                            501,
                            ScrollViewConfig::vertical()
                                .layout(RawNodeDesc::container().size(280.0, 160.0)),
                            |ui| {
                                ui.container(
                                    502,
                                    {
                                        let mut d = RawNodeDesc::container().size(260.0, 600.0);
                                        d.min_height = Dim::px(600.0);
                                        d
                                    },
                                    |_| {},
                                );
                            },
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(PortalScrollApp { wheel_events: 0 }, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        let inside = Vec2::new(100.0, 80.0);
        // 1. 在顶部边界继续向上滚（overscroll）：应阻断 AppEvent::Wheel 冒泡。
        let _ = rt.wheel(Vec2::new(0.0, 1.0), inside);
        assert_eq!(
            rt.app().wheel_events,
            0,
            "overscroll at top of portal ScrollView must block AppEvent::Wheel"
        );

        // 2. 向下正常滚动：应消费滚轮并立即返回，不触发 AppEvent::Wheel。
        let dirty = rt.wheel(inside, Vec2::new(0.0, -1.0));
        assert_ne!(dirty.bits() & DirtyFlags::PAINT.bits(), 0);
        assert_eq!(
            rt.app().wheel_events,
            0,
            "consumed scroll in portal ScrollView must not bubble AppEvent::Wheel"
        );
    }

    #[test]
    fn overlay_scroll_view_60_frames_dedups_stack_and_hits_inner_button_and_slider() {
        const OVERLAY_KEY: u64 = 9001;
        const SCROLL_KEY: u64 = 9002;
        const BUTTON_KEY: u64 = 9003;
        const SLIDER_KEY: u64 = 9004;

        struct OverlayScrollApp {
            button_clicks: usize,
            slider_drags: usize,
            slider_value: f32,
        }

        impl Application for OverlayScrollApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::Click { node, .. } if node == BUTTON_KEY => {
                        self.button_clicks += 1;
                        EventOutcome::new(DirtyFlags::PAINT)
                    }
                    AppEvent::DragStart { node, .. } | AppEvent::Drag { node, .. }
                        if node == SLIDER_KEY =>
                    {
                        self.slider_drags += 1;
                        self.slider_value = (self.slider_value + 0.1).min(1.0);
                        EventOutcome::new(DirtyFlags::PAINT)
                    }
                    _ => EventOutcome::new(DirtyFlags::NONE),
                }
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                let bounds = Rect::new(40.0, 40.0, 380.0, 320.0);
                ui.overlay_layer(
                    OVERLAY_KEY,
                    unbound_widgets::overlay::OverlayEntry::modal(
                        OVERLAY_KEY,
                        bounds,
                        ScopeId::from_raw(OVERLAY_KEY),
                    ),
                    |ui| {
                        ui.scroll_view(
                            SCROLL_KEY,
                            ScrollViewConfig::vertical()
                                .layout(RawNodeDesc::container().size(380.0, 320.0).gap(12.0)),
                            |ui| {
                                ui.button(
                                    BUTTON_KEY,
                                    ButtonDesc::new(
                                        Rect::new(0.0, 0.0, 180.0, 36.0),
                                        "Apply Settings",
                                    ),
                                );
                                ui.slider(
                                    SLIDER_KEY,
                                    SliderDesc::new(
                                        Rect::new(0.0, 0.0, 220.0, 28.0),
                                        "Opacity",
                                        self.slider_value,
                                        0.0,
                                        1.0,
                                    ),
                                );
                                // 撑高内容区确保存在可滚动溢出。
                                ui.container(
                                    9005,
                                    RawNodeDesc::container().size(340.0, 500.0),
                                    |_| {},
                                );
                            },
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(
            OverlayScrollApp {
                button_clicks: 0,
                slider_drags: 0,
                slider_value: 0.25,
            },
            Vec2::new(640.0, 480.0),
        );

        // 连续渲染 60 帧，断言 OverlayStack 长度恒为 1、绝不随帧数膨胀。
        for _ in 0..60u32 {
            rt.force_rebuild = true;
            rt.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            let _ = rt.frame(0.016);
        }
        assert_eq!(
            rt.overlays.stack().entries().len(),
            1,
            "overlay stack must stay deduplicated after 60 frames"
        );

        // 查询按钮与滑块在世界坐标系中的命中中心点并验证点击与拖拽 100% 命中内部控件。
        let btn_rect = rt
            .widget_rect(BUTTON_KEY)
            .expect("button layout rect inside overlay scroll view");
        let btn_center = Vec2::new(
            btn_rect.origin.x + btn_rect.size.x * 0.5,
            btn_rect.origin.y + btn_rect.size.y * 0.5,
        );
        let _ = rt.pointer_move(btn_center);
        let _ = rt.pointer_down(btn_center, PointerButton::Left);
        let _ = rt.pointer_up(btn_center, PointerButton::Left);
        assert_eq!(
            rt.app().button_clicks,
            1,
            "button inside portal ScrollView must receive click instead of being hijacked by ScrollView"
        );

        let slider_rect = rt
            .widget_rect(SLIDER_KEY)
            .expect("slider layout rect inside overlay scroll view");
        let slider_start = Vec2::new(
            slider_rect.origin.x + slider_rect.size.x * 0.25,
            slider_rect.origin.y + slider_rect.size.y * 0.5,
        );
        let slider_end = Vec2::new(
            slider_rect.origin.x + slider_rect.size.x * 0.75,
            slider_rect.origin.y + slider_rect.size.y * 0.5,
        );
        let _ = rt.pointer_move(slider_start);
        let _ = rt.pointer_down(slider_start, PointerButton::Left);
        let _ = rt.pointer_move(slider_end);
        let _ = rt.pointer_up(slider_end, PointerButton::Left);
        assert!(
            rt.app().slider_drags >= 1,
            "slider inside portal ScrollView must receive drag events"
        );
    }

    #[test]
    fn key_with_repeat_and_window_focused_dispatch_to_app() {
        struct KeyFocusApp {
            key_repeats: Vec<bool>,
            focus_events: Vec<bool>,
        }
        impl Application for KeyFocusApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::Key { pressed: true, .. } => {
                        self.key_repeats.push(ctx.is_key_repeat());
                    }
                    AppEvent::WindowFocused(focused) => {
                        self.focus_events.push(focused);
                    }
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let mut rt = AppRuntime::new(
            KeyFocusApp {
                key_repeats: Vec::new(),
                focus_events: Vec::new(),
            },
            Vec2::new(640.0, 480.0),
        );
        let _ = rt.frame(0.0);

        // 首次按下 repeat = false，长按连发 repeat = true，普通 key() 默认 false。
        let _ = rt.key_with_repeat(AppKey::Character('z'), true, Modifiers::default(), false);
        let _ = rt.key_with_repeat(AppKey::Character('z'), true, Modifiers::default(), true);
        let _ = rt.key(AppKey::Character('z'), true, Modifiers::default());
        assert_eq!(rt.app().key_repeats, vec![false, true, false]);
        assert!(!rt.context().is_key_repeat());

        // OS 失焦与重新聚焦应向应用派发 WindowFocused(false/true)，重复同值不重复派发。
        let _ = rt.set_window_focused(false);
        let _ = rt.set_window_focused(false);
        let _ = rt.set_window_focused(true);
        assert_eq!(rt.app().focus_events, vec![false, true]);
    }

    #[test]
    fn node_cursor_icon_overrides_default_hit_cursor_and_falls_back_when_unset() {
        const SPLIT_KEY: u64 = 0x3910_0001;
        const GRAB_KEY: u64 = 0x3910_0002;
        const DEFAULT_BTN_KEY: u64 = 0x3910_0003;

        struct CursorApp;
        impl Application for CursorApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, view: &mut ViewBuilder<'_>) {
                view.container(
                    0x3910_0000,
                    RawNodeDesc::container().size(400.0, 200.0),
                    |v| {
                        v.container(
                            SPLIT_KEY,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(10.0, 10.0, 60.0, 80.0)
                                .flags(NodeFlags::INTERACTIVE)
                                .cursor_icon(NodeCursorIcon::EwResize),
                            |_| {},
                        );
                        v.container(
                            GRAB_KEY,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(100.0, 10.0, 60.0, 80.0)
                                .cursor_icon(NodeCursorIcon::Grab),
                            |_| {},
                        );
                        v.container(
                            DEFAULT_BTN_KEY,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(190.0, 10.0, 60.0, 80.0)
                                .flags(NodeFlags::INTERACTIVE),
                            |_| {},
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(CursorApp, Vec2::new(400.0, 200.0));
        let _ = rt.frame(0.0);

        // 显式声明 EwResize 的交互节点应优先解析为 ResizeEastWest。
        let _ = rt.pointer_move(Vec2::new(30.0, 40.0));
        assert_eq!(rt.cursor(), CursorKind::ResizeEastWest);
        assert_eq!(
            cursor_icon_from_kind(rt.cursor()),
            unbound_platform::CursorIcon::EwResize
        );

        // 仅声明 Grab 的节点也应命中并呈现 Grab 光标。
        let _ = rt.pointer_move(Vec2::new(120.0, 40.0));
        assert_eq!(rt.cursor(), CursorKind::Grab);

        // 未声明 cursor_icon 的交互节点保持默认 Pointer 行为。
        let _ = rt.pointer_move(Vec2::new(210.0, 40.0));
        assert_eq!(rt.cursor(), CursorKind::Pointer);

        // 移出至空白区域恢复 Default。
        let _ = rt.pointer_move(Vec2::new(350.0, 180.0));
        assert_eq!(rt.cursor(), CursorKind::Default);
    }

    #[test]
    fn node_pointer_enter_move_leave_events_dispatch_with_local_coordinates() {
        const NODE_A: u64 = 0x3911_0001;
        const NODE_B: u64 = 0x3911_0002;

        struct LocalHoverApp {
            events: Vec<AppEvent>,
        }
        impl Application for LocalHoverApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                if matches!(
                    event,
                    AppEvent::NodePointerEnter { .. }
                        | AppEvent::NodePointerMove { .. }
                        | AppEvent::NodePointerLeave { .. }
                ) {
                    self.events.push(event);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, view: &mut ViewBuilder<'_>) {
                view.container(
                    0x3911_0000,
                    RawNodeDesc::container().size(400.0, 200.0),
                    |v| {
                        v.container(
                            NODE_A,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(40.0, 20.0, 100.0, 60.0)
                                .flags(NodeFlags::INTERACTIVE),
                            |_| {},
                        );
                        v.container(
                            NODE_B,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(180.0, 20.0, 100.0, 60.0)
                                .flags(NodeFlags::INTERACTIVE),
                            |_| {},
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(
            LocalHoverApp { events: Vec::new() },
            Vec2::new(400.0, 200.0),
        );
        let _ = rt.frame(0.0);

        // 进入 NODE_A (40, 20)：世界坐标 (55, 35) -> 局部坐标 (15, 15)。
        let _ = rt.pointer_move(Vec2::new(55.0, 35.0));
        // 在 NODE_A 内移动：世界坐标 (70, 50) -> 局部坐标 (30, 30)。
        let _ = rt.pointer_move(Vec2::new(70.0, 50.0));
        // 直接切入 NODE_B (180, 20)：世界坐标 (190, 25) -> 先 Leave(A) 再 Enter(B, (10, 5))。
        let _ = rt.pointer_move(Vec2::new(190.0, 25.0));
        // 窗口失焦：应自动清理悬停态并派发 Leave(B)。
        let _ = rt.set_window_focused(false);

        assert_eq!(
            rt.app().events,
            vec![
                AppEvent::NodePointerEnter {
                    node: NODE_A,
                    local_pos: Vec2::new(15.0, 15.0),
                },
                AppEvent::NodePointerMove {
                    node: NODE_A,
                    local_pos: Vec2::new(30.0, 30.0),
                },
                AppEvent::NodePointerLeave { node: NODE_A },
                AppEvent::NodePointerEnter {
                    node: NODE_B,
                    local_pos: Vec2::new(10.0, 5.0),
                },
                AppEvent::NodePointerLeave { node: NODE_B },
            ]
        );
        assert_eq!(rt.local_hover().hovered_node(), None);
    }

    #[test]
    fn tiled_external_image_offsets_local_viewport_without_mutating_external_sampler() {
        struct TiledOffsetState {
            handle: Option<ExternalTextureHandle>,
        }
        struct TiledOffsetApp;
        impl Application for TiledOffsetApp {
            type State = TiledOffsetState;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                TiledOffsetState { handle: None }
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x4280_0001,
                    RawNodeDesc::container().size(800.0, 600.0),
                    |ui| {
                        // 模拟顶栏 + 左侧栏偏移后的画布容器：原点位于 (40, 72)。
                        ui.container(
                            0x4280_0002,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(40.0, 72.0, 400.0, 300.0),
                            |ui| {
                                if let Some(handle) = state.handle {
                                    let desc = ExternalTextureDesc::sharp(
                                        handle,
                                        Vec2::new(64.0, 64.0),
                                        unbound_widgets::ObjectFit::Fill,
                                    )
                                    .with_filter(unbound_gpu::ExternalTextureFilter::Linear)
                                    .with_address_mode(unbound_gpu::TextureAddressMode::Repeat)
                                    .with_tiling_mode(unbound_widgets::TilingMode::FourWay)
                                    .with_tiling_viewport(Rect::new(0.0, 0.0, 320.0, 240.0));
                                    ui.image_external_with(0x4280_0003, desc);
                                }
                            },
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(TiledOffsetApp, Vec2::new(800.0, 600.0));
        // 使用默认 upload_external_rgba8（ClampToEdge）上传外部纹理。
        let handle = rt
            .asset_hub_mut()
            .upload_external_rgba8(4, 4, true, vec![255u8; 4 * 4 * 4]);
        assert_eq!(
            rt.asset_hub().external_texture_sampler(handle),
            Some((
                unbound_gpu::ExternalTextureFilter::Linear,
                unbound_gpu::TextureAddressMode::ClampToEdge,
            ))
        );
        let _ = rt.frame(0.0);

        // 提交槽位后渲染平铺节点：走着色器子区平铺，不改写共享外部纹理硬件采样器，且裁剪视口按容器原点 (40, 72) 偏移。
        rt.asset_hub_mut()
            .commit_external_texture_slot(handle, Ok(52));
        rt.state_mut().handle = Some(handle);
        rt.invalidate();
        let report = rt.frame(0.0);

        assert!(
            !report
                .external_texture_ops
                .iter()
                .any(|op| matches!(op, ExternalTextureOp::SetSampler { .. })),
            "tiled external image must not emit SetSampler ops: {:?}",
            report.external_texture_ops
        );
        assert_eq!(
            rt.asset_hub().external_texture_sampler(handle),
            Some((
                unbound_gpu::ExternalTextureFilter::Linear,
                unbound_gpu::TextureAddressMode::ClampToEdge,
            ))
        );

        let scene = rt.scene();
        let tiled_prim = scene
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 52)
            .expect("tiled image primitive must be emitted");
        let tiled_pl = scene.payloads[tiled_prim.extra_payload_idx as usize];
        assert_eq!(tiled_pl.p0, [0.0, 0.0]);
        assert_eq!(tiled_pl.p1, [1.0, 1.0]);
        assert_eq!(
            tiled_pl.image_address_mode(),
            unbound_gpu::TextureAddressMode::Repeat
        );
        assert!(tiled_pl.image_subrect_tiling().is_some());
        let clip = scene.clips[tiled_prim.clip_idx as usize];
        assert!((clip.aabb_clip[0] - 40.0).abs() < 1e-3);
        assert!((clip.aabb_clip[1] - 72.0).abs() < 1e-3);
        assert!((clip.aabb_clip[2] - 360.0).abs() < 1e-3);
        assert!((clip.aabb_clip[3] - 312.0).abs() < 1e-3);

        // 下一帧同样不应入队任何 SetSampler 操作。
        rt.invalidate();
        let report_next = rt.frame(0.0);
        assert!(report_next.external_texture_ops.is_empty());
    }

    #[test]
    fn external_image_and_video_surface_emit_blur_requests_and_bind_blurred_slots() {
        struct BlurState {
            ext_handle: Option<ExternalTextureHandle>,
            video_handle: Option<VideoSurfaceHandle>,
            blur_radius: f32,
        }
        struct BlurApp;
        impl Application for BlurApp {
            type State = BlurState;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                BlurState {
                    ext_handle: None,
                    video_handle: None,
                    blur_radius: 16.0,
                }
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x4281_0001,
                    RawNodeDesc::container().size(640.0, 480.0),
                    |ui| {
                        if let Some(handle) = state.ext_handle {
                            let desc = ExternalTextureDesc::sharp(
                                handle,
                                Vec2::new(200.0, 120.0),
                                unbound_widgets::ObjectFit::Cover,
                            )
                            .with_blur(
                                unbound_gpu::TextureBlurParams::new(state.blur_radius)
                                    .with_darken_alpha(0.35),
                            );
                            ui.image_external_with(0x4281_0002, desc);
                        }
                        if let Some(video) = state.video_handle {
                            let desc = VideoSurfaceDesc::new(video, Vec2::new(320.0, 180.0))
                                .with_blur_radius(state.blur_radius);
                            ui.video_surface(0x4281_0003, desc);
                        }
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(BlurApp, Vec2::new(640.0, 480.0));
        let ext = rt
            .asset_hub_mut()
            .upload_external_rgba8(16, 16, true, vec![128u8; 16 * 16 * 4]);
        let video = rt.asset_hub_mut().create_video_surface();
        rt.asset_hub_mut().commit_external_texture_slot(ext, Ok(54));
        let _ = rt.asset_hub_mut().commit_video_surface_slot(
            video,
            55,
            320,
            180,
            unbound_asset::VideoPixelFormat::Nv12,
            320 * 180 * 4,
        );
        rt.state_mut().ext_handle = Some(ext);
        rt.state_mut().video_handle = Some(video);
        rt.invalidate();

        let report1 = rt.frame(0.0);
        assert_eq!(report1.texture_blurs.len(), 2);
        assert!(
            report1
                .texture_blurs
                .iter()
                .any(|r| r.source_slot == 54 && (r.params.radius - 16.0).abs() < 1e-4)
        );
        assert!(
            report1
                .texture_blurs
                .iter()
                .any(|r| r.source_slot == 55 && (r.params.radius - 16.0).abs() < 1e-4)
        );

        // 模拟 GPU 运行器完成零拷贝模糊并回写模糊输出槽位。
        let _ = rt.asset_hub_mut().commit_blurred_texture_slot_for_key(
            unbound_gpu::TextureBlurSourceKey::full_with_radius(54, 16.0),
            Some(64),
        );
        let _ = rt.asset_hub_mut().commit_blurred_texture_slot_for_key(
            unbound_gpu::TextureBlurSourceKey::full_with_radius(55, 16.0),
            Some(65),
        );
        rt.invalidate();
        let _ = rt.frame(0.0);

        let image_slots: Vec<u32> = rt
            .scene()
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .map(|p| p.border_token_or_tex)
            .collect();
        assert!(image_slots.contains(&64));
        assert!(image_slots.contains(&65));
        assert!(!image_slots.contains(&54));
        assert!(!image_slots.contains(&55));

        // 切回 radius = 0.0（直通模式）：不发射模糊请求，且直接绑定源纹理槽位。
        rt.state_mut().blur_radius = 0.0;
        rt.invalidate();
        let report_passthrough = rt.frame(0.0);
        assert!(report_passthrough.texture_blurs.is_empty());
        let passthrough_slots: Vec<u32> = rt
            .scene()
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .map(|p| p.border_token_or_tex)
            .collect();
        assert!(passthrough_slots.contains(&54));
        assert!(passthrough_slots.contains(&55));
    }

    #[test]
    fn video_surface_blur_first_frame_miss_does_not_bind_raw_source_slot() {
        struct VideoBlurState {
            video_handle: Option<VideoSurfaceHandle>,
            blur: unbound_gpu::TextureBlurParams,
        }
        struct VideoBlurApp;
        impl Application for VideoBlurApp {
            type State = VideoBlurState;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                VideoBlurState {
                    video_handle: None,
                    blur: unbound_gpu::TextureBlurParams::new(16.0)
                        .with_quality_tier(unbound_gpu::BlurQualityTier::High),
                }
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x4281_1001,
                    RawNodeDesc::container().size(640.0, 480.0),
                    |ui| {
                        if let Some(video) = state.video_handle {
                            let desc = VideoSurfaceDesc::new(video, Vec2::new(320.0, 180.0))
                                .with_blur(state.blur);
                            ui.video_surface(0x4281_1002, desc);
                        }
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(VideoBlurApp, Vec2::new(640.0, 480.0));
        let video = rt.asset_hub_mut().create_video_surface();
        let _ = rt.asset_hub_mut().commit_video_surface_slot(
            video,
            70,
            320,
            180,
            unbound_asset::VideoPixelFormat::Nv12,
            320 * 180 * 4,
        );
        rt.state_mut().video_handle = Some(video);
        rt.invalidate();

        // 绝对首帧无任何模糊输出槽位：仍发射模糊请求，但绝不将清晰原视频槽位 70 作为图像图元绘制。
        let report1 = rt.frame(0.0);
        assert_eq!(report1.texture_blurs.len(), 1);
        assert_eq!(
            report1.texture_blurs[0].source_key().quality_tier,
            unbound_gpu::BlurQualityTier::High
        );
        let first_frame_image_slots: Vec<u32> = rt
            .scene()
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .map(|p| p.border_token_or_tex)
            .collect();
        assert!(
            first_frame_image_slots.is_empty(),
            "first frame without blur output must not emit sharp raw video slot: {first_frame_image_slots:?}"
        );

        // 模糊结果提交后，下一帧正常绑定模糊输出槽位 80。
        let _ = rt.asset_hub_mut().commit_blurred_texture_slot_for_key(
            unbound_gpu::TextureBlurSourceKey::full_with_radius_and_tier(
                70,
                16.0,
                unbound_gpu::BlurQualityTier::High,
            ),
            Some(80),
        );
        rt.invalidate();
        let _ = rt.frame(0.0);
        let ready_slots: Vec<u32> = rt
            .scene()
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .map(|p| p.border_token_or_tex)
            .collect();
        assert_eq!(ready_slots, vec![80]);
    }

    #[test]
    fn video_surface_blur_tier_and_radius_switch_retains_previous_blurred_slot_until_ready() {
        struct VideoBlurState {
            video_handle: Option<VideoSurfaceHandle>,
            blur: unbound_gpu::TextureBlurParams,
        }
        struct VideoBlurApp;
        impl Application for VideoBlurApp {
            type State = VideoBlurState;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                VideoBlurState {
                    video_handle: None,
                    blur: unbound_gpu::TextureBlurParams::new(16.0)
                        .with_quality_tier(unbound_gpu::BlurQualityTier::Low),
                }
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x4281_2001,
                    RawNodeDesc::container().size(640.0, 480.0),
                    |ui| {
                        if let Some(video) = state.video_handle {
                            let desc = VideoSurfaceDesc::new(video, Vec2::new(320.0, 180.0))
                                .with_blur(state.blur);
                            ui.video_surface(0x4281_2002, desc);
                        }
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(VideoBlurApp, Vec2::new(640.0, 480.0));
        let video = rt.asset_hub_mut().create_video_surface();
        let _ = rt.asset_hub_mut().commit_video_surface_slot(
            video,
            71,
            320,
            180,
            unbound_asset::VideoPixelFormat::Nv12,
            320 * 180 * 4,
        );
        let _ = rt.asset_hub_mut().commit_blurred_texture_slot_for_key(
            unbound_gpu::TextureBlurSourceKey::full_with_radius_and_tier(
                71,
                16.0,
                unbound_gpu::BlurQualityTier::Low,
            ),
            Some(81),
        );
        rt.state_mut().video_handle = Some(video);
        rt.invalidate();
        let _ = rt.frame(0.0);

        // 切换至 High 档位但新档位模糊尚未提交：保留上一有效模糊槽位 81，绝不闪回原视频槽位 71。
        rt.state_mut().blur = unbound_gpu::TextureBlurParams::new(16.0)
            .with_quality_tier(unbound_gpu::BlurQualityTier::High);
        rt.invalidate();
        let report_tier_switch = rt.frame(0.0);
        assert_eq!(report_tier_switch.texture_blurs.len(), 1);
        assert_eq!(
            report_tier_switch.texture_blurs[0].params.quality_tier,
            unbound_gpu::BlurQualityTier::High
        );
        let tier_switch_slots: Vec<u32> = rt
            .scene()
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .map(|p| p.border_token_or_tex)
            .collect();
        assert_eq!(tier_switch_slots, vec![81]);

        // 同帧回填 High 档位模糊槽位 82 后，场景图元原地切换至 82。
        let _ = rt.asset_hub_mut().commit_blurred_texture_slot_for_key(
            unbound_gpu::TextureBlurSourceKey::full_with_radius_and_tier(
                71,
                16.0,
                unbound_gpu::BlurQualityTier::High,
            ),
            Some(82),
        );
        rt.backfill_blurred_texture_slots();
        let backfilled_slots: Vec<u32> = rt
            .scene()
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .map(|p| p.border_token_or_tex)
            .collect();
        assert_eq!(backfilled_slots, vec![82]);

        // 继续调整模糊半径至 28.0 且新结果尚未就绪：保留上一有效模糊槽位 82。
        rt.state_mut().blur = unbound_gpu::TextureBlurParams::new(28.0)
            .with_quality_tier(unbound_gpu::BlurQualityTier::High);
        rt.invalidate();
        let _ = rt.frame(0.0);
        let radius_switch_slots: Vec<u32> = rt
            .scene()
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .map(|p| p.border_token_or_tex)
            .collect();
        assert_eq!(radius_switch_slots, vec![82]);
    }

    #[test]
    fn redirect_blur_primitive_targets_source_retargets_backfill_to_new_slot() {
        struct VideoBlurState {
            video_handle: Option<VideoSurfaceHandle>,
            blur: unbound_gpu::TextureBlurParams,
        }
        struct VideoBlurApp;
        impl Application for VideoBlurApp {
            type State = VideoBlurState;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                VideoBlurState {
                    video_handle: None,
                    blur: unbound_gpu::TextureBlurParams::new(16.0)
                        .with_quality_tier(unbound_gpu::BlurQualityTier::High),
                }
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x4281_3001,
                    RawNodeDesc::container().size(640.0, 480.0),
                    |ui| {
                        if let Some(video) = state.video_handle {
                            let desc = VideoSurfaceDesc::new(video, Vec2::new(320.0, 180.0))
                                .with_blur(state.blur);
                            ui.video_surface(0x4281_3002, desc);
                        }
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(VideoBlurApp, Vec2::new(640.0, 480.0));
        let video = rt.asset_hub_mut().create_video_surface();
        let _ = rt.asset_hub_mut().commit_video_surface_slot(
            video,
            72,
            320,
            180,
            unbound_asset::VideoPixelFormat::Nv12,
            320 * 180 * 4,
        );
        let _ = rt.asset_hub_mut().commit_blurred_texture_slot_for_key(
            unbound_gpu::TextureBlurSourceKey::full_with_radius_and_tier(
                72,
                16.0,
                unbound_gpu::BlurQualityTier::High,
            ),
            Some(92),
        );
        rt.state_mut().video_handle = Some(video);
        rt.invalidate();
        let _ = rt.frame(0.0);

        // 模拟同帧视频表面从旧槽位 72 切换至新槽位 73，并销毁旧槽位模糊输出 92。
        let old = rt.asset_hub_mut().commit_video_surface_slot(
            video,
            73,
            640,
            360,
            unbound_asset::VideoPixelFormat::Nv12,
            640 * 360 * 4,
        );
        assert_eq!(old, Some(72));
        rt.asset_hub_mut()
            .clear_blurred_texture_slots_for_source(72);
        rt.redirect_blur_primitive_targets_source(72, 73);
        let _ = rt.asset_hub_mut().commit_blurred_texture_slot_for_key(
            unbound_gpu::TextureBlurSourceKey::full_with_radius_and_tier(
                73,
                16.0,
                unbound_gpu::BlurQualityTier::High,
            ),
            Some(93),
        );

        // 回填后场景图元必须准确切换至新模糊输出槽位 93，绝不残留已销毁的旧槽位 92。
        rt.backfill_blurred_texture_slots();
        let slots: Vec<u32> = rt
            .scene()
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .map(|p| p.border_token_or_tex)
            .collect();
        assert_eq!(slots, vec![93]);
    }

    #[test]
    fn video_surface_rotation_and_flip_pushes_affine_transform() {
        struct VideoTfApp {
            handle: Option<VideoSurfaceHandle>,
        }
        impl Application for VideoTfApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                if let Some(handle) = self.handle {
                    ui.container(
                        1,
                        RawNodeDesc::container()
                            .size(400.0, 300.0)
                            .padding(unbound_abi::Edges::all(40.0)),
                        |ui| {
                            ui.video_surface(
                                2,
                                VideoSurfaceDesc::new(handle, Vec2::new(160.0, 90.0))
                                    .with_rotation(core::f32::consts::FRAC_PI_2)
                                    .with_flip(true, false),
                            );
                        },
                    );
                }
            }
        }

        let mut rt = AppRuntime::new(VideoTfApp { handle: None }, Vec2::new(640.0, 480.0));
        let handle = rt.asset_hub_mut().create_video_surface();
        let _ = rt.asset_hub_mut().commit_video_surface_slot(
            handle,
            77,
            160,
            90,
            unbound_asset::VideoPixelFormat::Nv12,
            160 * 90 * 4,
        );
        rt.app.handle = Some(handle);
        rt.invalidate();
        let _ = rt.frame(0.0);

        let img_prim = rt
            .scene()
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 77)
            .expect("video surface image primitive");
        let tf_idx = img_prim.transform_index() as usize;
        assert!(tf_idx > 0, "expected non-identity transform index");
        let tf = rt.scene().transforms[tf_idx];
        assert!(!tf.is_identity());
    }

    #[test]
    fn card_uses_explicit_width_when_positive() {
        struct CardWidthApp;
        impl Application for CardWidthApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.card(
                    0x4380_0001,
                    unbound_widgets::CardDesc::new(Rect::new(0.0, 0.0, 220.0, 0.0)),
                    |ui| {
                        ui.text(0x4380_0002, "Explicit Card", TextStyle::default());
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(CardWidthApp, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);
        let card_prim = rt
            .scene()
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::RoundedRect && p.size[0] > 0.0)
            .expect("card BoxSurface primitive");
        assert!(
            (card_prim.size[0] - 220.0).abs() < 1e-2,
            "expected explicit card width 220.0, got {}",
            card_prim.size[0]
        );
    }

    #[test]
    fn container_with_clip_flag_emits_clip_node_and_clips_children() {
        struct ClipContainerApp;
        impl Application for ClipContainerApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x4381_0001,
                    RawNodeDesc::container()
                        .size(120.0, 80.0)
                        .radius(12.0)
                        .flags(NodeFlags::CLIP),
                    |ui| {
                        ui.container(
                            0x4381_0002,
                            RawNodeDesc::container()
                                .size(240.0, 160.0)
                                .fill(u32::from(unbound_theme::Token::ACCENT.raw())),
                            |_| {},
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(ClipContainerApp, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);
        assert!(
            !rt.scene().clips.is_empty(),
            "NodeFlags::CLIP container must emit a GpuClipNode"
        );
        let child_prim = rt
            .scene()
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::RoundedRect && (p.size[0] - 240.0).abs() < 1e-2)
            .expect("clipped child primitive");
        assert_ne!(child_prim.clip_idx, CLIP_NONE);
        let clip = rt.scene().clips[child_prim.clip_idx as usize];
        assert!((clip.aabb_clip[2] - clip.aabb_clip[0] - 120.0).abs() < 1e-2);
        assert!((clip.aabb_clip[3] - clip.aabb_clip[1] - 80.0).abs() < 1e-2);
    }

    #[test]
    fn border_only_box_surface_uses_stroke_without_fill_occlusion() {
        struct BorderOnlyApp;
        impl Application for BorderOnlyApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x4382_0001,
                    RawNodeDesc::container()
                        .size(200.0, 120.0)
                        .border(u32::from(unbound_theme::Token::OUTLINE.raw()), 2.0),
                    |ui| {
                        ui.image_external_with(
                            0x4382_0002,
                            ExternalTextureDesc::new(
                                ExternalTextureHandle(1),
                                Vec2::new(100.0, 60.0),
                                unbound_widgets::ObjectFit::Contain,
                            )
                            .with_z(10),
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(BorderOnlyApp, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);
        let stroke_prim = rt
            .scene()
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke && (p.size[0] - 200.0).abs() < 1e-2)
            .expect("border-only BoxSurface should emit PrimType::Stroke");
        assert_eq!(stroke_prim.fill_token_or_uv, 0);
    }

    #[test]
    fn paint_only_dirty_frame_skips_redundant_layout() {
        struct PaintOnlyApp;
        impl Application for PaintOnlyApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x4383_0001,
                    RawNodeDesc::container()
                        .size(200.0, 100.0)
                        .fill(u32::from(unbound_theme::Token::SURFACE.raw())),
                    |ui| {
                        ui.text(0x4383_0002, "Static Layout", TextStyle::default());
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(PaintOnlyApp, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);
        rt.dirty |= DirtyFlags::PAINT;
        let report = rt.frame(0.0);
        assert!(report.dirty.contains(DirtyFlags::PAINT));
        assert!(!report.dirty.contains(DirtyFlags::LAYOUT));
        assert_eq!(rt.last_layout_stats, LayoutStats::default());
    }

    #[test]
    fn invalidate_paint_marks_only_paint_without_layout_rebuild_or_click_loss() {
        const BTN_KEY: u64 = 0x5800_0001;

        #[derive(Default)]
        struct ClickProbeApp {
            clicks: usize,
        }

        impl Application for ClickProbeApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) {}

            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                if matches!(event, AppEvent::Click { node, .. } if node == BTN_KEY) {
                    self.clicks += 1;
                }
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    BTN_KEY,
                    RawNodeDesc::container()
                        .size(160.0, 64.0)
                        .flags(NodeFlags::INTERACTIVE)
                        .fill(u32::from(unbound_theme::Token::SURFACE.raw())),
                    |_| {},
                );
            }
        }

        let mut rt = AppRuntime::new(ClickProbeApp::default(), Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);
        assert_eq!(rt.dirty(), DirtyFlags::NONE);
        assert!(!rt.force_rebuild);

        // 调用 invalidate_paint() 仅设置 PAINT，不触发 LAYOUT 与 force_rebuild。
        rt.invalidate_paint();
        assert_eq!(rt.dirty(), DirtyFlags::PAINT);
        assert!(!rt.dirty().contains(DirtyFlags::LAYOUT));
        assert!(!rt.force_rebuild);

        let report = rt.frame(0.0);
        assert!(report.dirty.contains(DirtyFlags::PAINT));
        assert!(!report.dirty.contains(DirtyFlags::LAYOUT));
        assert_eq!(rt.last_layout_stats, LayoutStats::default());

        // 指针按下与松手之间连续触发 invalidate_paint() 并出帧，不得丢失 Click 事件。
        let _ = rt.pointer_down(Vec2::new(40.0, 24.0), PointerButton::Left);
        rt.invalidate_paint();
        let mid_report = rt.frame(0.0);
        assert!(mid_report.dirty.contains(DirtyFlags::PAINT));
        assert!(!mid_report.dirty.contains(DirtyFlags::LAYOUT));
        let _ = rt.pointer_up(Vec2::new(40.0, 24.0), PointerButton::Left);
        assert_eq!(rt.app().clicks, 1);
    }

    #[test]
    fn middle_mouse_auto_scroll_hold_drag_and_click_locked_lifecycle() {
        const SCROLL_KEY: u64 = 0x5500_0001;
        const BTN_KEY: u64 = 0x5500_0002;

        struct AutoScrollTestApp {
            clicks: usize,
            moves: usize,
        }
        impl Application for AutoScrollTestApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::Click { node, .. } if node == BTN_KEY => {
                        self.clicks += 1;
                    }
                    AppEvent::PointerMove { .. } => {
                        self.moves += 1;
                    }
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, view: &mut ViewBuilder<'_>) {
                view.scroll_view(SCROLL_KEY, ScrollViewConfig::vertical(), |sv| {
                    sv.button(BTN_KEY, ButtonDesc::label("Item 1"));
                    sv.container(
                        0x5500_0003,
                        RawNodeDesc::container()
                            .width(Dim::px(200.0))
                            .height(Dim::px(1200.0)),
                        |_| {},
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(
            AutoScrollTestApp {
                clicks: 0,
                moves: 0,
            },
            Vec2::new(400.0, 300.0),
        );
        let _ = rt.frame(0.0);
        let prim_before = rt.scene().primitives.len();

        // 1. 按住拖拽模式：中键按下并移动超过阈值，推进帧产生滚动，松开中键立即退出。
        let _ = rt.pointer_down(Vec2::new(200.0, 100.0), PointerButton::Middle);
        assert!(rt.is_auto_scrolling());
        assert_eq!(rt.auto_scroll_anchor(), Some(Vec2::new(200.0, 100.0)));
        let _ = rt.frame(0.0);
        assert!(rt.scene().primitives.len() > prim_before);

        // 死区内移动不产生滚动，也不请求短唤醒。
        let _ = rt.pointer_move(Vec2::new(200.0, 108.0));
        assert!(rt.next_wake_in().is_none());

        // 移出死区后推进帧应持续滚动并请求短唤醒。
        let _ = rt.pointer_move(Vec2::new(200.0, 180.0));
        assert!(rt.next_wake_in().is_some());
        let moves_before = rt.application().moves;
        let _ = rt.tick(0.1);
        assert_eq!(rt.application().moves, moves_before);
        let offset_after_hold = rt
            .widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(SCROLL_KEY)
            .map(|s| s.offset().y)
            .unwrap_or(0.0);
        assert!(offset_after_hold > 5.0);

        let _ = rt.pointer_up(Vec2::new(200.0, 180.0), PointerButton::Middle);
        assert!(!rt.is_auto_scrolling());

        // 2. 单击锁定模式：原地按下并松开中键，保持锁定；左键点击退出且不误触底层按钮。
        let _ = rt.pointer_down(Vec2::new(200.0, 100.0), PointerButton::Middle);
        let _ = rt.pointer_up(Vec2::new(200.0, 100.0), PointerButton::Middle);
        assert!(rt.is_auto_scrolling());

        let _ = rt.pointer_move(Vec2::new(200.0, 190.0));
        let _ = rt.tick(0.1);
        let offset_after_locked = rt
            .widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(SCROLL_KEY)
            .map(|s| s.offset().y)
            .unwrap_or(0.0);
        assert!(offset_after_locked > offset_after_hold);

        // 滚轮在自动滚动期间被屏蔽。
        let _ = rt.wheel(Vec2::new(200.0, 190.0), Vec2::new(0.0, -10.0));
        assert!(rt.is_auto_scrolling());

        // 左键点击按钮位置退出自动滚动，按钮不得收到 Click。
        let _ = rt.pointer_down(Vec2::new(40.0, 20.0), PointerButton::Left);
        let _ = rt.pointer_up(Vec2::new(40.0, 20.0), PointerButton::Left);
        assert!(!rt.is_auto_scrolling());
        assert_eq!(rt.application().clicks, 0);

        // 3. Escape 与窗口失焦均能安全退出自动滚动。
        let _ = rt.pointer_down(Vec2::new(200.0, 100.0), PointerButton::Middle);
        let _ = rt.pointer_up(Vec2::new(200.0, 100.0), PointerButton::Middle);
        assert!(rt.is_auto_scrolling());
        let _ = rt.key(AppKey::Escape, true, Modifiers::default());
        assert!(!rt.is_auto_scrolling());

        let _ = rt.pointer_down(Vec2::new(200.0, 100.0), PointerButton::Middle);
        let _ = rt.pointer_up(Vec2::new(200.0, 100.0), PointerButton::Middle);
        assert!(rt.is_auto_scrolling());
        let _ = rt.set_window_focused(false);
        assert!(!rt.is_auto_scrolling());
    }

    #[test]
    fn middle_mouse_auto_scroll_respects_nested_scroll_and_opt_out() {
        const OUTER_SCROLL: u64 = 0x5501_0001;
        const INNER_SCROLL: u64 = 0x5501_0002;

        struct NestedScrollApp;
        impl Application for NestedScrollApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, view: &mut ViewBuilder<'_>) {
                view.scroll_view(OUTER_SCROLL, ScrollViewConfig::vertical(), |outer| {
                    outer.scroll_view(
                        INNER_SCROLL,
                        ScrollViewConfig::vertical().layout(
                            RawNodeDesc::container()
                                .width(Dim::px(200.0))
                                .height(Dim::px(150.0)),
                        ),
                        |inner| {
                            inner.container(
                                0x5501_0003,
                                RawNodeDesc::container()
                                    .width(Dim::px(200.0))
                                    .height(Dim::px(600.0)),
                                |_| {},
                            );
                        },
                    );
                    outer.container(
                        0x5501_0004,
                        RawNodeDesc::container()
                            .width(Dim::px(200.0))
                            .height(Dim::px(800.0)),
                        |_| {},
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(NestedScrollApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        // 内层区域中键应命中内层 ScrollView。
        let _ = rt.pointer_down(Vec2::new(100.0, 50.0), PointerButton::Middle);
        let _ = rt.pointer_move(Vec2::new(100.0, 120.0));
        let _ = rt.tick(0.1);
        let inner_y = rt
            .widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(INNER_SCROLL)
            .map(|s| s.offset().y)
            .unwrap_or(0.0);
        let outer_y = rt
            .widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(OUTER_SCROLL)
            .map(|s| s.offset().y)
            .unwrap_or(0.0);
        assert!(inner_y > 1.0);
        assert_eq!(outer_y, 0.0);
        let _ = rt.pointer_up(Vec2::new(100.0, 120.0), PointerButton::Middle);

        // 禁用内层自动滚动后，同一位置应向上冒泡至外层 ScrollView。
        rt.set_scroll_view_auto_scroll(INNER_SCROLL, false);
        let _ = rt.pointer_down(Vec2::new(100.0, 50.0), PointerButton::Middle);
        let _ = rt.pointer_move(Vec2::new(100.0, 120.0));
        let _ = rt.tick(0.1);
        let outer_y_after = rt
            .widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(OUTER_SCROLL)
            .map(|s| s.offset().y)
            .unwrap_or(0.0);
        assert!(outer_y_after > 1.0);
    }

    #[test]
    fn scroll_view_select_popup_tracks_scroll_offset_and_overflow_click_keeps_modal_open() {
        const OUTER_MODAL: u64 = 0x5601_0001;
        const INNER_MODAL: u64 = 0x5601_0002;
        const SCROLL_KEY: u64 = 0x5601_0003;
        const SELECT_KEY: u64 = 0x5601_0004;

        struct ModalScrollSelectApp {
            dismissed: usize,
        }

        impl Application for ModalScrollSelectApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::OverlayDismissed { .. } => {
                        self.dismissed += 1;
                        EventOutcome::new(DirtyFlags::PAINT)
                    }

                    _ => EventOutcome::new(DirtyFlags::NONE),
                }
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                let outer_bounds = Rect::new(20.0, 20.0, 400.0, 300.0);
                let inner_bounds = Rect::new(40.0, 40.0, 320.0, 200.0);
                ui.overlay_layer(
                    OUTER_MODAL,
                    unbound_widgets::overlay::OverlayEntry::modal(
                        OUTER_MODAL,
                        outer_bounds,
                        ScopeId::from_raw(OUTER_MODAL),
                    ),
                    |_| {},
                );
                ui.overlay_layer(
                    INNER_MODAL,
                    unbound_widgets::overlay::OverlayEntry::modal(
                        INNER_MODAL,
                        inner_bounds,
                        ScopeId::from_raw(INNER_MODAL),
                    ),
                    |ui| {
                        ui.scroll_view(
                            SCROLL_KEY,
                            ScrollViewConfig::vertical()
                                .layout(RawNodeDesc::container().size(320.0, 200.0).gap(0.0)),
                            |ui| {
                                ui.container(
                                    0x5601_0010,
                                    RawNodeDesc::container().size(280.0, 120.0),
                                    |_| {},
                                );
                                ui.select(
                                    SELECT_KEY,
                                    unbound_widgets::SelectDesc::new(
                                        Rect::new(0.0, 0.0, 200.0, 36.0),
                                        vec![
                                            "Alpha".to_string(),
                                            "Beta".to_string(),
                                            "Gamma".to_string(),
                                            "Delta".to_string(),
                                            "Epsilon".to_string(),
                                        ],
                                    ),
                                );
                                ui.container(
                                    0x5601_0011,
                                    RawNodeDesc::container().size(280.0, 400.0),
                                    |_| {},
                                );
                            },
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(
            ModalScrollSelectApp { dismissed: 0 },
            Vec2::new(640.0, 480.0),
        );
        let _ = rt.frame(0.0);
        let initial_select_y = rt
            .widget_rect(SELECT_KEY)
            .expect("initial select rect")
            .origin
            .y;

        // 先滚动内层 ScrollView，使 Select 视觉位置上移。
        let _ = rt.wheel(Vec2::new(150.0, 120.0), Vec2::new(0.0, -1.5));
        let _ = rt.frame(0.0);
        let scroll_y = rt
            .widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(SCROLL_KEY)
            .map_or(0.0, |st| st.offset().y);
        assert!(scroll_y > 10.0, "expected scroll_y > 10.0, got {scroll_y}");

        let select_visual_rect = rt.widget_rect(SELECT_KEY).expect("select visual rect");
        // 滚动后视觉 Y 应相对初始位置扣除 scroll_y。
        assert!(
            (select_visual_rect.origin.y - (initial_select_y - scroll_y)).abs() < 1.5,
            "unexpected select visual rect: {:?}",
            select_visual_rect
        );

        // 展开 Select 后，浮层应紧贴滚动后的视觉矩形，且 z_index 高于两层模态框（2100）。
        rt.set_select_open(SELECT_KEY, true);
        let _ = rt.frame(0.0);
        assert_eq!(rt.active_select_popups.len(), 1);
        let popup_bounds = rt.active_select_popups[0].bounds;
        let expected_popup_y = select_visual_rect.max().y + unbound_widgets::overlay::POPUP_GAP;
        assert!(
            (popup_bounds.origin.y - expected_popup_y).abs() < 2.0,
            "popup_bounds {:?} should anchor below scrolled select {:?}",
            popup_bounds,
            select_visual_rect
        );
        let popup_prim_max_z = rt
            .scene()
            .primitives
            .iter()
            .map(|p| p.depth_u16())
            .max()
            .unwrap_or(0);
        assert!(
            popup_prim_max_z >= 2200,
            "expected popup z >= 2200 above multi-layer modal, got {popup_prim_max_z}"
        );

        // 点击下拉浮层底部区域（超出内层模态框 y=240 边界的选项）不得误关外层模态框。
        let overflow_click = Vec2::new(popup_bounds.origin.x + 40.0, popup_bounds.max().y - 8.0);
        assert!(
            !Rect::new(40.0, 40.0, 320.0, 200.0).contains_point(overflow_click),
            "test point {overflow_click:?} must lie outside inner modal bounds"
        );
        let _ = rt.pointer_down(overflow_click, PointerButton::Left);
        let _ = rt.pointer_up(overflow_click, PointerButton::Left);
        assert_eq!(rt.app().dismissed, 0, "modal overlay must not be dismissed");
        assert!(
            rt.context().select_index(SELECT_KEY).is_some(),
            "option click should commit"
        );
    }

    #[test]
    fn external_texture_tiling_subpixel_tile_rect_avoids_layout_rounding_jello() {
        const SIDEBAR_KEY: u64 = 0x5602_0001;
        const CANVAS_KEY: u64 = 0x5602_0002;
        const TILED_KEY: u64 = 0x5602_0003;

        struct TiledZoomApp {
            handle: ExternalTextureHandle,
            tile_rect: Rect,
        }

        impl Application for TiledZoomApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x5602_0000,
                    RawNodeDesc::container()
                        .row()
                        .width(Dim::percent(100.0))
                        .height(Dim::percent(100.0)),
                    |ui| {
                        ui.container(
                            SIDEBAR_KEY,
                            RawNodeDesc::container().size(200.0, 480.0),
                            |_| {},
                        );
                        ui.container(
                            CANVAS_KEY,
                            RawNodeDesc::container()
                                .width(Dim::px(600.0))
                                .height(Dim::px(480.0)),
                            |ui| {
                                ui.image_external_with(
                                    TILED_KEY,
                                    ExternalTextureDesc::sharp(
                                        self.handle,
                                        Vec2::new(600.0, 480.0),
                                        unbound_widgets::ObjectFit::Fill,
                                    )
                                    .with_tiling_mode(unbound_widgets::TilingMode::Mirror)
                                    .with_tiling_viewport(Rect::new(0.0, 0.0, 600.0, 480.0))
                                    .with_tile_rect(self.tile_rect),
                                );
                            },
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(
            TiledZoomApp {
                handle: ExternalTextureHandle(0),
                tile_rect: Rect::new(10.25, 15.75, 120.37, 90.63),
            },
            Vec2::new(800.0, 480.0),
        );
        let handle =
            rt.asset_hub_mut()
                .upload_external_rgba8(64, 64, false, vec![255; 64 * 64 * 4]);
        rt.asset_hub_mut()
            .commit_external_texture_slot(handle, Ok(48));
        rt.application_mut().handle = handle;

        // 连续多步缩放使瓦片宽度跨越 .5px Taffy 整数取整边界。
        for step in 0..4 {
            let scale = 1.0 + step as f32 * 0.0021;
            let tr = Rect::new(10.25 * scale, 15.75 * scale, 120.37 * scale, 90.63 * scale);
            rt.application_mut().tile_rect = tr;
            rt.invalidate();
            let _ = rt.frame(0.0);

            let scene = rt.scene();
            let image_prims: Vec<&GpuPrimitiveInstance> = scene
                .primitives
                .iter()
                .filter(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 48)
                .collect();
            assert!(!image_prims.is_empty());
            if image_prims.len() == 1 {
                // 单扩展四边形着色器平铺快路径：总宽/总高必须严格等于未取整浮点瓦片尺寸的整数倍（零 Taffy 取整抖动）。
                let prim = image_prims[0];
                let span_x = (prim.size[0] / tr.width()).round().max(1.0);
                let span_y = (prim.size[1] / tr.height()).round().max(1.0);
                assert!(
                    (prim.size[0] - span_x * tr.width()).abs() < 1e-2,
                    "step {step}: expected subpixel expanded width {}x{}={}, got {}",
                    span_x,
                    tr.width(),
                    span_x * tr.width(),
                    prim.size[0]
                );
                assert!(
                    (prim.size[1] - span_y * tr.height()).abs() < 1e-2,
                    "step {step}: expected subpixel expanded height {}x{}={}, got {}",
                    span_y,
                    tr.height(),
                    span_y * tr.height(),
                    prim.size[1]
                );
            } else {
                // 每个发射的瓦片宽度必须精确保持亚像素浮点宽度，而非 Taffy 取整后的整数宽度。
                for prim in &image_prims {
                    assert!(
                        (prim.size[0] - tr.width()).abs() < 1e-3,
                        "step {step}: expected subpixel tile width {}, got {}",
                        tr.width(),
                        prim.size[0]
                    );
                    assert!(
                        (prim.size[1] - tr.height()).abs() < 1e-3,
                        "step {step}: expected subpixel tile height {}, got {}",
                        tr.height(),
                        prim.size[1]
                    );
                }
                // 相邻列中心间距必须严格等于未取整浮点宽度（消除 ix * ±0.5px 跳变）。
                let mut row_xs: Vec<f32> = image_prims
                    .iter()
                    .filter(|p| (p.local_pos[1] - image_prims[0].local_pos[1]).abs() < 1e-3)
                    .map(|p| p.local_pos[0])
                    .collect();
                row_xs.sort_by(|a, b| a.total_cmp(b));
                for pair in row_xs.windows(2) {
                    assert!(
                        ((pair[1] - pair[0]) - tr.width()).abs() < 1e-3,
                        "step {step}: expected spacing {}, got {}",
                        tr.width(),
                        pair[1] - pair[0]
                    );
                }
            }
        }
    }

    #[test]
    fn video_surface_upload_failure_marks_state_and_evicts_stale_slot() {
        let mut hub = AssetHub::new();
        let handle = hub.create_video_surface();
        let old_slot = hub.commit_video_surface_slot(
            handle,
            48,
            1920,
            1080,
            unbound_asset::VideoPixelFormat::Nv12,
            1920 * 1080 * 4,
        );
        assert_eq!(old_slot, None);
        assert_eq!(hub.video_surface_metrics().active_surfaces, 1);

        let stale = hub.mark_video_surface_upload_failed(
            handle,
            1920,
            1080,
            unbound_asset::VideoPixelFormat::Nv12,
        );
        assert_eq!(stale, Some(48));
        assert_eq!(
            hub.video_surface_state(handle),
            Some(&VideoSurfaceState::UploadFailed {
                width: 1920,
                height: 1080,
                format: unbound_asset::VideoPixelFormat::Nv12,
            })
        );
        assert_eq!(hub.video_surface_metrics().upload_failure_count, 1);
        assert_eq!(hub.video_surface_metrics().active_surfaces, 0);

        // 新帧上传成功后可无缝恢复为 Ready。
        let recovered = hub.commit_video_surface_slot(
            handle,
            49,
            1920,
            1080,
            unbound_asset::VideoPixelFormat::Nv12,
            1920 * 1080 * 4,
        );
        assert_eq!(recovered, None);
        assert!(matches!(
            hub.video_surface_state(handle),
            Some(VideoSurfaceState::Ready { slot: 49, .. })
        ));
    }

    #[test]
    fn backfill_blurred_texture_slots_updates_image_primitives_in_place() {
        struct BlurBackfillApp {
            handle: ExternalTextureHandle,
        }
        impl Application for BlurBackfillApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.image_external_with(
                    0x5603_0001,
                    ExternalTextureDesc::sharp(
                        self.handle,
                        Vec2::new(200.0, 120.0),
                        unbound_widgets::ObjectFit::Contain,
                    )
                    .with_blur_radius(16.0),
                );
            }
        }

        let mut rt = AppRuntime::new(
            BlurBackfillApp {
                handle: ExternalTextureHandle(0),
            },
            Vec2::new(400.0, 300.0),
        );
        let handle =
            rt.asset_hub_mut()
                .upload_external_rgba8(64, 64, false, vec![255; 64 * 64 * 4]);
        rt.asset_hub_mut()
            .commit_external_texture_slot(handle, Ok(48));
        rt.application_mut().handle = handle;

        let _ = rt.frame(0.0);
        assert!(
            rt.scene()
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 48)
        );

        let _ = rt.asset_hub_mut().commit_blurred_texture_slot_for_key(
            unbound_gpu::TextureBlurSourceKey::full_with_radius(48, 16.0),
            Some(49),
        );
        rt.backfill_blurred_texture_slots();

        assert!(
            rt.scene()
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 49)
        );
        assert!(
            !rt.scene()
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 48)
        );
    }

    #[test]
    fn image_asset_with_blur_emits_region_request_darken_and_backfills_uv_for_prerotated() {
        struct ImageBlurApp {
            asset_id: Option<unbound_asset::AssetId>,
        }
        impl Application for ImageBlurApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                if let Some(asset_id) = self.asset_id {
                    let desc = unbound_widgets::ImageDesc::new(
                        Rect::new(0.0, 0.0, 120.0, 240.0),
                        Vec2::new(128.0, 256.0),
                        0,
                    )
                    .with_asset(asset_id)
                    .with_fit(unbound_widgets::ObjectFit::Contain)
                    .with_pre_rotated_cw90(true)
                    .with_blur_radius(20.0)
                    .with_blur_darken(0.35, [0, 0, 0, 255]);
                    ui.image(0x5604_0001, desc);
                }
            }
        }

        let mut rt = AppRuntime::new(ImageBlurApp { asset_id: None }, Vec2::new(400.0, 300.0));
        rt.asset_hub_mut().set_bc7_gpu_backed(true);
        rt.asset_hub_mut()
            .set_bc7_capabilities(unbound_gpu::CompressedTextureCapabilities {
                supports_bc7: true,
                active_backend: unbound_gpu::CompressedTextureBackend::NativeBc7,
            });
        let block_count = (256 / 4) * (128 / 4);
        let mut bytes = Vec::with_capacity(block_count * 16);
        for _ in 0..block_count {
            bytes.extend_from_slice(&unbound_gpu::BC7_MODE6_TRANSPARENT_BLACK);
        }
        let payload = unbound_asset::CompressedTexturePayload::bc7_unorm(256, 128, bytes)
            .expect("valid BC7 payload");
        let asset_id = rt
            .asset_hub_mut()
            .submit_compressed_bc7(payload)
            .expect("submit BC7 asset");
        rt.application_mut().asset_id = Some(asset_id);

        // 首帧推进 BC7 节拍队列，取出建页操作并回写图集页 Bindless 槽位 52。
        let init_report = rt.frame(0.0);
        let page_id = init_report
            .bc7_ops
            .iter()
            .find_map(|op| match op {
                crate::Bc7GpuOp::CreateAtlasPage { page_id } => Some(*page_id),
                _ => None,
            })
            .expect("expected CreateAtlasPage op for BC7 atlas asset");
        rt.asset_hub_mut().commit_bc7_page_slot(page_id, Ok(52));
        rt.invalidate();

        // 资产就绪后的首帧：发射图集子区域模糊请求、暗化层图元，原图元暂采图集槽 52 与子区域 UV。
        let report = rt.frame(0.0);
        assert_eq!(report.texture_blurs.len(), 1);
        let req = report.texture_blurs[0];
        assert_eq!(req.source_slot, 52);
        assert!(req.source_uv_rect[2] > 0.0 && req.source_uv_rect[2] < 1.0);
        assert!(req.source_uv_rect[3] > 0.0 && req.source_uv_rect[3] < 1.0);
        assert!((req.params.radius - 20.0).abs() < 1e-4);

        let img_idx = rt
            .scene()
            .primitives
            .iter()
            .position(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 52)
            .expect("expected initial image primitive sampling BC7 atlas slot 52");
        let initial_payload =
            rt.scene().payloads[rt.scene().primitives[img_idx].extra_payload_idx as usize];
        assert!(initial_payload.image_rotate_ccw90());
        assert!(initial_payload.p1[0] < 1.0 && initial_payload.p1[1] < 1.0);
        assert!(rt.scene().primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.depth_u16() == rt.scene().primitives[img_idx].depth_u16().saturating_add(1)
        }));

        // 模拟 GPU 模糊完成后回写子区域模糊槽位 60 并执行原地回填：槽位与独立 [0, 1] UV 同步更新。
        let _ = rt
            .asset_hub_mut()
            .commit_blurred_texture_slot_for_key(req.source_key(), Some(60));
        rt.backfill_blurred_texture_slots();

        let updated_prim = rt.scene().primitives[img_idx];
        assert_eq!(updated_prim.border_token_or_tex, 60);
        let updated_payload = rt.scene().payloads[updated_prim.extra_payload_idx as usize];
        assert!(updated_payload.image_rotate_ccw90());
        assert_eq!(updated_payload.p0, [0.0, 0.0]);
        assert_eq!(updated_payload.p1, [1.0, 1.0]);
    }

    #[test]
    fn same_source_different_blur_radii_keep_isolated_requests_and_backfilled_slots() {
        struct DualRadiusBlurApp {
            handle: ExternalTextureHandle,
        }
        impl Application for DualRadiusBlurApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                // 同一源纹理在同帧请求 8.0（两处复用）与 56.0（独立背景模糊）。
                ui.image_external_with(
                    0x5605_0001,
                    ExternalTextureDesc::sharp(
                        self.handle,
                        Vec2::new(120.0, 80.0),
                        unbound_widgets::ObjectFit::Contain,
                    )
                    .with_blur_radius(8.0),
                );
                ui.image_external_with(
                    0x5605_0002,
                    ExternalTextureDesc::sharp(
                        self.handle,
                        Vec2::new(320.0, 200.0),
                        unbound_widgets::ObjectFit::Cover,
                    )
                    .with_blur_radius(56.0),
                );
                ui.image_external_with(
                    0x5605_0003,
                    ExternalTextureDesc::sharp(
                        self.handle,
                        Vec2::new(120.0, 80.0),
                        unbound_widgets::ObjectFit::Contain,
                    )
                    .with_blur_radius(8.0002),
                );
            }
        }

        let mut rt = AppRuntime::new(
            DualRadiusBlurApp {
                handle: ExternalTextureHandle(0),
            },
            Vec2::new(640.0, 480.0),
        );
        let handle =
            rt.asset_hub_mut()
                .upload_external_rgba8(64, 64, false, vec![255; 64 * 64 * 4]);
        rt.asset_hub_mut()
            .commit_external_texture_slot(handle, Ok(48));
        rt.application_mut().handle = handle;

        // 同源双半径必须产生恰好 2 条独立模糊请求（8.0 与 8.0002 去重合并，56.0 独立保留）。
        let report = rt.frame(0.0);
        assert_eq!(report.texture_blurs.len(), 2);
        let key_small = unbound_gpu::TextureBlurSourceKey::full_with_radius(48, 8.0);
        let key_large = unbound_gpu::TextureBlurSourceKey::full_with_radius(48, 56.0);
        assert!(
            report
                .texture_blurs
                .iter()
                .any(|r| r.source_key() == key_small)
        );
        assert!(
            report
                .texture_blurs
                .iter()
                .any(|r| r.source_key() == key_large)
        );

        // 模拟 GPU 分别输出槽位 60（r=8.0）与 61（r=56.0）并原地回填。
        let _ = rt
            .asset_hub_mut()
            .commit_blurred_texture_slot_for_key(key_small, Some(60));
        let _ = rt
            .asset_hub_mut()
            .commit_blurred_texture_slot_for_key(key_large, Some(61));
        rt.backfill_blurred_texture_slots();

        let image_slots: Vec<u32> = rt
            .scene()
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .map(|p| p.border_token_or_tex)
            .collect();
        assert_eq!(image_slots.iter().filter(|&&s| s == 60).count(), 2);
        assert_eq!(image_slots.iter().filter(|&&s| s == 61).count(), 1);
        assert!(!image_slots.contains(&48));

        // 清理源槽位时应同时移除全部半径对应的模糊槽位映射。
        rt.asset_hub_mut()
            .clear_blurred_texture_slots_for_source(48);
        assert_eq!(rt.asset_hub().blurred_texture_slot_for_key(key_small), None);
        assert_eq!(rt.asset_hub().blurred_texture_slot_for_key(key_large), None);
    }

    #[test]
    fn scrollable_area_register_synthesizes_scrollbar_and_supports_chrome_interactions() {
        struct AreaApp {
            content_h: f32,
            content_w: f32,
            last_offset: Vec2,
            cmd_scroll_to: Option<Vec2>,
            cmd_reset: bool,
        }
        impl Application for AreaApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if let Some(target) = self.cmd_scroll_to.take() {
                    ctx.scroll_to(7001, target);
                }
                if self.cmd_reset {
                    self.cmd_reset = false;
                    ctx.reset_scroll(7001);
                }
                EventOutcome::new(DirtyFlags::LAYOUT)
            }
            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                self.last_offset = view.scroll_offset(7001);
                view.register_scroll_area(
                    unbound_widgets::ScrollableArea::both(
                        7001,
                        Rect::new(0.0, 0.0, 300.0, 200.0),
                        Vec2::new(self.content_w, self.content_h),
                        unbound_widgets::ScrollPersistence::Ephemeral,
                    )
                    .with_z(20),
                );
            }
        }

        let mut rt = AppRuntime::new(
            AreaApp {
                content_h: 1200.0,
                content_w: 900.0,
                last_offset: Vec2::ZERO,
                cmd_scroll_to: None,
                cmd_reset: false,
            },
            Vec2::new(400.0, 300.0),
        );
        let frame = rt.frame(0.0);
        // 统一基础设施自动合成了垂直+水平叠加滚动条图元与命中区。
        assert!(
            frame.primitives >= 4,
            "expected synthesized vertical + horizontal overlay scrollbars"
        );
        assert_eq!(rt.scroll_areas().len(), 1);

        // 1. Shift + 滚轮自动转为水平滚动（对齐 Chrome）。
        rt.set_modifiers(Modifiers {
            shift: true,
            ..Modifiers::default()
        });
        rt.wheel(Vec2::new(100.0, 100.0), Vec2::new(0.0, -2.0));
        let _ = rt.frame(0.016);
        assert!(
            rt.app().last_offset.x > 10.0,
            "Shift+Wheel must scroll horizontally on horizontal-capable ScrollableArea"
        );
        rt.set_modifiers(Modifiers::default());

        // 2. 中键点击滚动条轨道直接跳转，不启动自动滚动（对齐 Chrome）。
        let track_pt = Vec2::new(294.0, 150.0);
        rt.pointer_down(track_pt, PointerButton::Middle);
        assert!(
            !rt.is_auto_scrolling(),
            "middle-click on scrollbar track must jump instead of starting auto-scroll"
        );
        let _ = rt.frame(0.032);
        assert!(rt.app().last_offset.y > 200.0);

        // 3. 中键点击内容区启动自动滚动并驱动 ScrollableArea 推进。
        let y_before = rt.app().last_offset.y;
        rt.pointer_down(Vec2::new(100.0, 100.0), PointerButton::Middle);
        assert!(rt.is_auto_scrolling());
        rt.pointer_move(Vec2::new(100.0, 160.0));
        rt.tick(0.1);
        let _ = rt.frame(0.15);
        assert!(rt.app().last_offset.y > y_before);
        rt.pointer_up(Vec2::new(100.0, 160.0), PointerButton::Middle);
        assert!(!rt.is_auto_scrolling());

        // 4. 内容收缩时自动 Clamp 越界偏移。
        rt.application_mut().content_h = 250.0;
        let _ = rt.frame(0.2);
        let _ = rt.frame(0.216);
        assert!(
            rt.app().last_offset.y <= 50.5,
            "offset must be clamped to new max_scroll=50, got {}",
            rt.app().last_offset.y
        );
    }

    #[test]
    fn scrollable_area_scroll_chaining_and_overscroll_contain() {
        struct NestedApp {
            inner_behavior: unbound_widgets::OverscrollBehavior,
            inner_content_h: f32,
            outer_y: f32,
            inner_y: f32,
        }
        impl Application for NestedApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                self.outer_y = view.scroll_offset(8001).y;
                self.inner_y = view.scroll_offset(8002).y;
                view.register_scroll_area(unbound_widgets::ScrollableArea::vertical(
                    8001,
                    Rect::new(0.0, 0.0, 400.0, 300.0),
                    1500.0,
                    unbound_widgets::ScrollPersistence::Ephemeral,
                ));
                view.register_scroll_area(
                    unbound_widgets::ScrollableArea::vertical(
                        8002,
                        Rect::new(20.0, 20.0, 200.0, 120.0),
                        self.inner_content_h,
                        unbound_widgets::ScrollPersistence::Ephemeral,
                    )
                    .with_overscroll_behavior(self.inner_behavior),
                );
            }
        }

        let mut rt = AppRuntime::new(
            NestedApp {
                inner_behavior: unbound_widgets::OverscrollBehavior::Auto,
                inner_content_h: 120.0, // 未溢出
                outer_y: 0.0,
                inner_y: 0.0,
            },
            Vec2::new(400.0, 300.0),
        );
        let _ = rt.frame(0.0);

        // 内层未溢出时：中键自动滚动自动穿透至外层可滚动区域。
        rt.pointer_down(Vec2::new(60.0, 60.0), PointerButton::Middle);
        assert!(rt.is_auto_scrolling());
        rt.pointer_move(Vec2::new(60.0, 130.0));
        rt.tick(0.1);
        let _ = rt.frame(0.1);
        assert!(rt.app().outer_y > 0.0);
        rt.pointer_up(Vec2::new(60.0, 130.0), PointerButton::Middle);

        // 内层设为 OverscrollBehavior::Contain 时，滚轮触顶不冒泡给外层。
        rt.application_mut().inner_behavior = unbound_widgets::OverscrollBehavior::Contain;
        let _ = rt.frame(0.12);
        let outer_before = rt.app().outer_y;
        rt.wheel(Vec2::new(60.0, 60.0), Vec2::new(0.0, 2.0));
        let _ = rt.frame(0.14);
        assert!(
            (rt.app().outer_y - outer_before).abs() < 0.01,
            "OverscrollBehavior::Contain must block wheel chaining to outer area"
        );
    }

    #[test]
    fn relayout_boundary_absolute_bounds_zoom_updates_origin_and_size_in_sync() {
        struct FilmstripBoundaryApp {
            scale: f32,
            handle: ExternalTextureHandle,
        }
        impl Application for FilmstripBoundaryApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                let stage = RawNodeDesc::container()
                    .absolute()
                    .bounds(0.0, 0.0, 1000.0, 600.0)
                    .flags(NodeFlags::CLIP);
                ui.container(0x5700_0001, stage, |ui| {
                    let s = self.scale;
                    let w = 200.0 * s;
                    let h = 150.0 * s;
                    let gap = 20.0 * s;
                    let start_x = 500.0 - (3.0 * w + 2.0 * gap) * 0.5;
                    let y = 300.0 - h * 0.5;
                    for i in 0..3_usize {
                        let x = start_x + i as f32 * (w + gap);
                        let mut desc = RawNodeDesc::container()
                            .absolute()
                            .bounds(x, y, w, h)
                            .align(unbound_abi::Align::Center)
                            .justify(unbound_abi::Justify::Center)
                            .flags(NodeFlags::CLIP);
                        if i == 1 {
                            desc = desc.border(unbound_theme::Token::PRIMARY.raw(), 2.0);
                        }
                        ui.container(0x5700_0100 + i as u64, desc, |box_ui| {
                            box_ui.image_external(
                                0x5700_0200 + i as u64,
                                self.handle,
                                Vec2::new(w, h),
                                unbound_widgets::ObjectFit::Contain,
                            );
                        });
                    }
                });
            }
        }

        let mut rt = AppRuntime::new(
            FilmstripBoundaryApp {
                scale: 1.0,
                handle: ExternalTextureHandle(0),
            },
            Vec2::new(1000.0, 600.0),
        );
        let handle =
            rt.asset_hub_mut()
                .upload_external_rgba8(64, 48, false, vec![255; 64 * 48 * 4]);
        rt.asset_hub_mut()
            .commit_external_texture_slot(handle, Ok(48));
        rt.application_mut().handle = handle;
        let _ = rt.frame(0.0);

        // 连续缩放（无拓扑变化：节点键集合恒定），断言每个 RELAYOUT_BOUNDARY 条目 origin 与 size 同步更新、零重叠
        for scale in [1.45_f32, 0.65_f32, 1.25_f32] {
            rt.application_mut().scale = scale;
            rt.invalidate();
            let _ = rt.frame(0.0);

            let r0 = rt.widget_rect(0x5700_0100).expect("item 0");
            let r1 = rt.widget_rect(0x5700_0101).expect("item 1");
            let r2 = rt.widget_rect(0x5700_0102).expect("item 2");
            let expected_w = 200.0 * scale;
            let expected_gap = 20.0 * scale;

            assert!(
                (r0.width() - expected_w).abs() <= 1.5,
                "scale={scale} r0={r0:?}"
            );
            assert!(
                (r1.width() - expected_w).abs() <= 1.5,
                "scale={scale} r1={r1:?}"
            );
            assert!(
                (r2.width() - expected_w).abs() <= 1.5,
                "scale={scale} r2={r2:?}"
            );

            let gap01 = r1.origin.x - (r0.origin.x + r0.width());
            let gap12 = r2.origin.x - (r1.origin.x + r1.width());
            assert!(
                (gap01 - expected_gap).abs() <= 2.0 && (gap12 - expected_gap).abs() <= 2.0,
                "scale={scale}: 相邻条目间距必须随缩放严格同步且零重叠，期望={expected_gap} 实际=({gap01}, {gap12}) rects=({r0:?}, {r1:?}, {r2:?})"
            );
        }
    }

    #[test]
    fn wheel_emits_scroll_changed_and_overlay_occlusion_preserves_scroll_state() {
        const SCROLL_KEY: u64 = 0x5343_524F_4C4C_0001;
        const OVERLAY_KEY: u64 = 0x4F56_4552_4C41_0001;

        #[derive(Default)]
        struct TestApp {
            overlay_open: bool,
            scroll_events: Vec<(u64, Vec2)>,
            last_view_offset: Vec2,
        }

        impl Application for TestApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) {}

            fn view(&mut self, _: &Self::State, view: &mut ViewBuilder<'_>) {
                if self.overlay_open {
                    view.window_content_overlay(
                        WindowContentOverlayDesc::new(OVERLAY_KEY).opaque_occludes_background(true),
                        |ov, _| {
                            ov.text_primary(OVERLAY_KEY + 1, "Overlay", 16.0, 600);
                        },
                    );
                }
                view.workspace_content(|ws| {
                    let _ = ws.scroll_offset(SCROLL_KEY);
                    ws.scroll_view(SCROLL_KEY, ScrollViewConfig::vertical(), |sc| {
                        let tall = RawNodeDesc::container()
                            .width(Dim::percent(100.0))
                            .height(Dim::px(2400.0));
                        sc.container(SCROLL_KEY + 2, tall, |_| {});
                    });
                });
            }

            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::ScrollChanged { target, offset } => {
                        self.scroll_events.push((target, offset));
                        self.last_view_offset = ctx.scroll_offset(target);
                        EventOutcome::new(DirtyFlags::NONE)
                    }
                    AppEvent::Custom { id: 1, .. } => {
                        self.overlay_open = true;
                        EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
                    }
                    AppEvent::Custom { id: 2, .. } => {
                        self.overlay_open = false;
                        EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
                    }
                    AppEvent::Custom { id: 3, .. } => {
                        ctx.set_scroll_offset(SCROLL_KEY, Vec2::new(0.0, 900.0));
                        EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
                    }
                    _ => EventOutcome::new(DirtyFlags::NONE),
                }
            }
        }

        let mut rt = AppRuntime::new(TestApp::default(), Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        let _ = rt.wheel(Vec2::new(150.0, 150.0), Vec2::new(0.0, -5.0));
        let _ = rt.frame(0.0);
        assert_eq!(rt.app().scroll_events.len(), 1);
        let (target, scrolled) = rt.app().scroll_events[0];
        assert_eq!(target, SCROLL_KEY);
        assert!(scrolled.y > 100.0);
        assert!((rt.app().last_view_offset.y - scrolled.y).abs() < 1e-3);

        let _ = rt.dispatch(AppEvent::Custom {
            id: 1,
            payload: String::new(),
        });
        let _ = rt.frame(0.0);
        let _ = rt.frame(0.0);
        let _ = rt.dispatch(AppEvent::Custom {
            id: 2,
            payload: String::new(),
        });
        let _ = rt.frame(0.0);
        let restored = rt
            .widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(SCROLL_KEY)
            .map(|s| s.offset().y)
            .unwrap_or(0.0);
        assert!(
            (restored - scrolled.y).abs() < 1e-3,
            "退出不透明窗口内容覆盖层后必须保留滚动偏移：期望={}，实际={}",
            scrolled.y,
            restored
        );

        let _ = rt.dispatch(AppEvent::Custom {
            id: 3,
            payload: String::new(),
        });
        let _ = rt.frame(0.0);
        let jumped = rt
            .widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(SCROLL_KEY)
            .map(|s| s.offset().y)
            .unwrap_or(0.0);
        assert!((jumped - 900.0).abs() < 1e-3);
    }

    #[test]
    fn window_content_overlay_scrim_does_not_occlude_interactive_child_containers() {
        const OVERLAY_KEY: u64 = 0x7710_0001;
        const HANDLE_KEY: u64 = 0x7710_0002;

        #[derive(Default)]
        struct OverlayHandleApp {
            pointer_down_targets: Vec<Option<u64>>,
        }

        impl Application for OverlayHandleApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) {}

            fn view(&mut self, _: &Self::State, view: &mut ViewBuilder<'_>) {
                view.window_content_overlay(
                    WindowContentOverlayDesc::new(OVERLAY_KEY)
                        .full_window()
                        .opaque_occludes_background(true),
                    |ov, _| {
                        let scrim_desc = RawNodeDesc::container()
                            .absolute()
                            .inset(unbound_abi::Edges::all(0.0))
                            .width(Dim::percent(100.0))
                            .height(Dim::percent(100.0));
                        ov.add_with_layout(
                            WORKSPACE_CONTENT_OVERLAY_NODE_KEY,
                            scrim_desc,
                            unbound_widgets::WorkspaceContentOverlayScrim { scrim_opacity: 0.0 },
                        );
                        let handle_desc = RawNodeDesc::container()
                            .absolute()
                            .bounds(100.0, 200.0, 40.0, 28.0)
                            .cursor_icon(NodeCursorIcon::Grab)
                            .flags(NodeFlags::INTERACTIVE);
                        ov.container(HANDLE_KEY, handle_desc, |_| {});
                    },
                );
            }

            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::PointerDown { target, .. } = event {
                    self.pointer_down_targets.push(target);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        let mut rt = AppRuntime::new(OverlayHandleApp::default(), Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);

        let handle_center = Vec2::new(120.0, 214.0);
        let _ = rt.pointer_move(handle_center);
        assert_eq!(
            rt.context().hovered,
            Some(HANDLE_KEY),
            "Portal 覆盖层内的 WorkspaceContentOverlayScrim 不得遮挡子交互容器的悬停命中"
        );
        assert_eq!(rt.cursor(), CursorKind::Grab);

        let _ = rt.pointer_down(handle_center, PointerButton::Left);
        assert_eq!(
            rt.app().pointer_down_targets.first().copied(),
            Some(Some(HANDLE_KEY)),
            "点击 Portal 覆盖层内的交互把手必须首先命中把手本身而非底层 Scrim"
        );
        let _ = rt.pointer_up(handle_center, PointerButton::Left);

        let empty_scrim_pos = Vec2::new(16.0, 16.0);
        let _ = rt.pointer_move(empty_scrim_pos);
        assert_eq!(
            rt.context().hovered,
            Some(WORKSPACE_CONTENT_OVERLAY_NODE_KEY),
            "覆盖层空白处仍应由 WorkspaceContentOverlayScrim 兜底拦截"
        );
    }

    #[test]
    fn scroll_view_scrollbar_expands_on_hover_and_collapses_on_leave() {
        const SCROLL_KEY: u64 = 0x5C01_1B4A;

        #[derive(Default)]
        struct HoverBarApp;

        impl Application for HoverBarApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                view.scroll_view(SCROLL_KEY, ScrollViewConfig::vertical(), |sc| {
                    sc.container(
                        0x5C01_1B4B,
                        RawNodeDesc::container()
                            .width(Dim::px(400.0))
                            .height(Dim::px(1500.0)),
                        |_| {},
                    );
                });
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        let mut rt = AppRuntime::new(HoverBarApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        let bar_primitives =
            |rt: &AppRuntime<HoverBarApp>| -> Vec<unbound_gpu::GpuPrimitiveInstance> {
                rt.previous_primitives
                    .iter()
                    .copied()
                    .filter(|p| p.size[1] > 10.0 && p.local_pos[0] >= 380.0)
                    .collect()
            };

        // 1. 初始未悬停：滑块应保持 2px 静止态，轨道胶囊透明
        let idle = bar_primitives(&rt);
        assert!(
            idle.len() >= 2,
            "滚动条应发射轨道胶囊与滑块两个图元，实际={}",
            idle.len()
        );
        let idle_track = idle[0];
        let idle_thumb = idle[1];
        assert!(
            (idle_thumb.size[0] - unbound_widgets::SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.25,
            "未悬停时滑块应为 2px 静止宽，实际={}",
            idle_thumb.size[0]
        );
        assert!(
            idle_track.opacity() < 0.01,
            "未悬停时轨道胶囊应透明，实际 opacity={}",
            idle_track.opacity()
        );

        // 2. 鼠标悬停到滚动条轨道/滑块上（不按下拖拽）：必须立即展开为 6px 滑块与半透明轨道胶囊
        let hover_pos = Vec2::new(
            idle_track.local_pos[0] + idle_track.size[0] * 0.5,
            idle_thumb.local_pos[1] + idle_thumb.size[1] * 0.5,
        );
        let _ = rt.pointer_move(hover_pos);
        let _ = rt.frame(0.016);
        let hovered = bar_primitives(&rt);
        assert!(hovered.len() >= 2);
        let hovered_track = hovered[0];
        let hovered_thumb = hovered[1];
        assert!(
            (hovered_thumb.size[0] - unbound_widgets::SCROLLBAR_THUMB_WIDTH).abs() < 0.25,
            "悬停滚动条时滑块必须展开为 6px，实际={}",
            hovered_thumb.size[0]
        );
        assert!(
            hovered_track.opacity() > 0.05,
            "悬停滚动条时轨道胶囊必须显现，实际 opacity={}",
            hovered_track.opacity()
        );

        // 3. 鼠标移离滚动条：必须收起回 2px 静止态
        let _ = rt.pointer_move(Vec2::new(100.0, 100.0));
        let _ = rt.frame(0.032);
        let left = bar_primitives(&rt);
        assert!(left.len() >= 2);
        assert!(
            (left[1].size[0] - unbound_widgets::SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.25,
            "离开滚动条后滑块应收起回 2px，实际={}",
            left[1].size[0]
        );
        assert!(
            left[0].opacity() < 0.01,
            "离开滚动条后轨道胶囊应恢复透明，实际 opacity={}",
            left[0].opacity()
        );
    }

    #[test]
    fn scroll_view_scrollbar_drags_immediately_on_first_frame_without_prior_click() {
        const SCROLL_KEY: u64 = 0x5C01_1B50;

        #[derive(Default)]
        struct ImmediateDragApp {
            drag_start_leaked: usize,
            scroll_changes: Vec<Vec2>,
        }

        impl Application for ImmediateDragApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                view.scroll_view(SCROLL_KEY, ScrollViewConfig::vertical(), |sc| {
                    sc.container(
                        0x5C01_1B51,
                        RawNodeDesc::container()
                            .width(Dim::px(400.0))
                            .height(Dim::px(2000.0)),
                        |_| {},
                    );
                });
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::DragStart { .. } => self.drag_start_leaked += 1,
                    AppEvent::ScrollChanged { target, offset } if target == SCROLL_KEY => {
                        self.scroll_changes.push(offset);
                    }
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        let mut rt = AppRuntime::new(ImmediateDragApp::default(), Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        // 首帧直接按下并拖动滚动条滑块，不先点击任何视图元素
        let bar_primitives: Vec<unbound_gpu::GpuPrimitiveInstance> = rt
            .previous_primitives
            .iter()
            .copied()
            .filter(|p| p.size[1] > 10.0 && p.local_pos[0] >= 380.0)
            .collect();
        assert!(bar_primitives.len() >= 2);
        let track = bar_primitives[0];
        let thumb = bar_primitives[1];
        let press_pos = Vec2::new(
            track.local_pos[0] + track.size[0] * 0.5,
            thumb.local_pos[1] + thumb.size[1] * 0.5,
        );

        let _ = rt.pointer_move(press_pos);
        let _ = rt.pointer_down(press_pos, PointerButton::Left);
        assert!(
            rt.context().is_scrollbar_dragging(SCROLL_KEY),
            "按下滑块后必须立即进入滚动条拖拽态"
        );

        // 即便只拖动 2px（小于 drag_slop）也应立即响应，不依赖点击预热
        let _ = rt.pointer_move(Vec2::new(press_pos.x, press_pos.y + 2.0));
        let offset_2px = rt.context().scroll_offset(SCROLL_KEY).y;
        assert!(
            offset_2px > 0.0,
            "微小拖动(2px)应立即产生滚动偏移，实际={offset_2px}"
        );

        // 继续拖动 80px（跨越 drag_slop）不得向应用层泄漏 AppEvent::DragStart
        let _ = rt.pointer_move(Vec2::new(press_pos.x, press_pos.y + 80.0));
        let offset_80px = rt.context().scroll_offset(SCROLL_KEY).y;
        assert!(
            offset_80px > offset_2px + 100.0,
            "连续拖动 80px 后偏移应明显增大：2px={offset_2px}, 80px={offset_80px}"
        );
        assert_eq!(
            rt.app().drag_start_leaked,
            0,
            "滚动条拖拽期间不得向应用层泄漏 AppEvent::DragStart"
        );
        assert!(!rt.app().scroll_changes.is_empty());

        let _ = rt.pointer_up(
            Vec2::new(press_pos.x, press_pos.y + 80.0),
            PointerButton::Left,
        );
        assert!(!rt.context().is_scrollbar_dragging(SCROLL_KEY));
    }

    #[test]
    fn select_action_cross_frame_click_commits_and_syncs_controlled_selection() {
        const SELECT_KEY: u64 = 0x5701_0001;

        #[derive(Clone, Debug, PartialEq, Eq)]
        enum PickAction {
            Choose(usize),
        }

        struct SelectActionApp {
            received: Vec<usize>,
        }

        impl Application for SelectActionApp {
            type State = usize;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                0
            }
            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if matches!(event, AppEvent::Click { .. }) {
                    if let Some(PickAction::Choose(idx)) = event.action::<PickAction>(ctx) {
                        self.received.push(idx);
                        *state = idx;
                        return EventOutcome::new(DirtyFlags::ALL);
                    }
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x5701_0000,
                    RawNodeDesc::container()
                        .column()
                        .size(400.0, 300.0)
                        .padding(unbound_abi::Edges::all(24.0)),
                    |ui| {
                        let desc = unbound_widgets::SelectDesc::new(
                            Rect::new(0.0, 0.0, 180.0, 32.0),
                            vec!["Alpha".to_string(), "Beta".to_string(), "Gamma".to_string()],
                        )
                        .selected(*state);
                        ui.select_action(SELECT_KEY, desc, PickAction::Choose);
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(
            SelectActionApp {
                received: Vec::new(),
            },
            Vec2::new(400.0, 300.0),
        );
        let _ = rt.frame(0.0);

        // 1. 点击触发器展开下拉浮层。
        let trigger_rect = rt.widget_rect(SELECT_KEY).expect("select trigger rect");
        let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
        let _ = rt.frame(0.016);
        let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
        let _ = rt.frame(0.032);
        assert_eq!(rt.active_select_popups.len(), 1);

        // 2. 真实跨帧点击第 3 项（索引 2）：pointer_down -> frame -> pointer_up -> frame。
        let popup_bounds = rt.active_select_popups[0].bounds;
        let row_h = unbound_widgets::select::SELECT_ROW_HEIGHT;
        let opt2_pos = Vec2::new(
            popup_bounds.origin.x + popup_bounds.width() * 0.5,
            popup_bounds.origin.y + row_h * 2.5,
        );
        let _ = rt.pointer_down(opt2_pos, PointerButton::Left);
        let _ = rt.frame(0.048);
        assert_eq!(
            rt.active_select_popups.len(),
            1,
            "pointer_down 不应提前销毁下拉浮层"
        );
        let _ = rt.pointer_up(opt2_pos, PointerButton::Left);
        let _ = rt.frame(0.064);

        assert_eq!(rt.app().received, vec![2]);
        assert_eq!(*rt.state(), 2);
        assert_eq!(rt.context().select_index(SELECT_KEY), Some(2));
        assert!(
            rt.active_select_popups.is_empty(),
            "Click 提交选项后应关闭下拉浮层"
        );

        // 3. 再次展开后点击外部空白区域应关闭浮层且不触发选项 Action。
        let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
        let _ = rt.frame(0.080);
        let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
        let _ = rt.frame(0.096);
        assert_eq!(rt.active_select_popups.len(), 1);
        let _ = rt.pointer_down(Vec2::new(380.0, 280.0), PointerButton::Left);
        let _ = rt.frame(0.112);
        assert!(rt.active_select_popups.is_empty());
        assert_eq!(rt.app().received, vec![2]);
    }

    #[test]
    fn select_popup_follows_all_four_global_surface_styles() {
        const SELECT_KEY: u64 = 0x5701_9999;

        struct SelectSurfaceApp;
        impl Application for SelectSurfaceApp {
            type State = usize;
            fn init(&mut self, _ctx: &mut AppContext) -> usize {
                0
            }
            fn reduce(
                &mut self,
                _state: &mut usize,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &usize, ui: &mut ViewBuilder<'_>) {
                let mut desc = unbound_widgets::SelectDesc::new(
                    Rect::new(0.0, 0.0, 200.0, 32.0),
                    vec![
                        "Acrylic".into(),
                        "Solid".into(),
                        "Translucent".into(),
                        "Flat".into(),
                    ],
                );
                desc.initial_selection = Some(*state);
                let _ = ui.select(SELECT_KEY, desc);
            }
        }

        let mut rt = AppRuntime::new(SelectSurfaceApp, Vec2::new(480.0, 360.0));
        let _ = rt.frame(0.0);
        let trigger_rect = rt.widget_rect(SELECT_KEY).expect("select trigger rect");
        let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
        let _ = rt.frame(0.016);
        let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
        let _ = rt.frame(0.032);
        assert_eq!(rt.active_select_popups.len(), 1);

        // 1. Acrylic：浮层应发出 Transient 亚克力模糊请求。
        rt.context_mut()
            .set_surface_style(unbound_theme::SurfaceStyle::Acrylic);
        let report_acrylic = rt.frame(0.048);
        assert_eq!(report_acrylic.backdrops.len(), 1);
        assert_eq!(
            report_acrylic.backdrops[0].preset,
            unbound_theme::AcrylicPreset::Transient
        );

        // 2. Solid：零模糊请求。
        rt.context_mut()
            .set_surface_style(unbound_theme::SurfaceStyle::Solid);
        let report_solid = rt.frame(0.064);
        assert!(report_solid.backdrops.is_empty());

        // 3. Translucent：零模糊请求。
        rt.context_mut()
            .set_surface_style(unbound_theme::SurfaceStyle::Translucent);
        let report_translucent = rt.frame(0.080);
        assert!(report_translucent.backdrops.is_empty());

        // 4. Flat：零模糊请求且浮层底板阴影归零。
        rt.context_mut()
            .set_surface_style(unbound_theme::SurfaceStyle::Flat);
        let report_flat = rt.frame(0.096);
        assert!(report_flat.backdrops.is_empty());
        let popup_key = select_popup_key(SELECT_KEY);
        let (start, end) = rt
            .collector
            .node_spans
            .get(&popup_key)
            .copied()
            .expect("select popup surface chrome span");
        assert!(
            rt.collector.primitives[start as usize..end as usize]
                .iter()
                .all(|p| p.shadow_blur == 0),
            "Flat surface style should zero select popup elevation shadow"
        );
    }

    #[test]
    fn select_action_inside_non_root_scope_dispatches_action_without_double_salting() {
        const SELECT_KEY: u64 = 0x5702_0001;

        #[derive(Clone, Debug, PartialEq, Eq)]
        enum ScopedPick {
            Item(usize),
        }

        struct ScopedSelectApp {
            received: Vec<usize>,
        }

        impl Application for ScopedSelectApp {
            type State = usize;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                0
            }
            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if matches!(event, AppEvent::Click { .. }) {
                    if let Some(ScopedPick::Item(idx)) = event.action::<ScopedPick>(ctx) {
                        self.received.push(idx);
                        *state = idx;
                        return EventOutcome::new(DirtyFlags::ALL);
                    }
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x5702_0000,
                    RawNodeDesc::container()
                        .column()
                        .size(400.0, 300.0)
                        .padding(unbound_abi::Edges::all(24.0)),
                    |ui| {
                        ui.scope("nested_panel", |ui| {
                            let desc = unbound_widgets::SelectDesc::new(
                                Rect::new(0.0, 0.0, 180.0, 32.0),
                                vec!["One".to_string(), "Two".to_string(), "Three".to_string()],
                            )
                            .selected(*state);
                            ui.select_action(SELECT_KEY, desc, ScopedPick::Item);
                        });
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(
            ScopedSelectApp {
                received: Vec::new(),
            },
            Vec2::new(400.0, 300.0),
        );
        let _ = rt.frame(0.0);

        let scoped_select_key = KeyScope::root().scope("nested_panel").key(SELECT_KEY);
        let trigger_rect = rt
            .widget_rect(scoped_select_key)
            .expect("scoped select trigger rect");
        let _ = rt.pointer_down(trigger_rect.center(), PointerButton::Left);
        let _ = rt.frame(0.016);
        let _ = rt.pointer_up(trigger_rect.center(), PointerButton::Left);
        let _ = rt.frame(0.032);
        assert_eq!(rt.active_select_popups.len(), 1);
        assert_eq!(rt.active_select_popups[0].select_key, scoped_select_key);

        let popup_bounds = rt.active_select_popups[0].bounds;
        let row_h = unbound_widgets::select::SELECT_ROW_HEIGHT;
        let opt1_pos = Vec2::new(
            popup_bounds.origin.x + popup_bounds.width() * 0.5,
            popup_bounds.origin.y + row_h * 1.5,
        );
        let _ = rt.pointer_down(opt1_pos, PointerButton::Left);
        let _ = rt.frame(0.048);
        let _ = rt.pointer_up(opt1_pos, PointerButton::Left);
        let _ = rt.frame(0.064);

        assert_eq!(rt.app().received, vec![1]);
        assert_eq!(*rt.state(), 1);
        assert_eq!(rt.context().select_index(scoped_select_key), Some(1));
        assert!(rt.active_select_popups.is_empty());
    }

    #[test]
    fn external_texture_tiling_rotated_eccentric_preserves_screen_viewport_clip() {
        use core::f32::consts::FRAC_PI_4;
        const CONTAINER_KEY: u64 = 0x5703_0001;
        const TILED_KEY: u64 = 0x5703_0002;

        struct RotatedTilingApp {
            handle: ExternalTextureHandle,
        }

        impl Application for RotatedTilingApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    CONTAINER_KEY,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(50.0, 30.0, 400.0, 240.0),
                    |ui| {
                        ui.image_external_with(
                            TILED_KEY,
                            ExternalTextureDesc::sharp(
                                self.handle,
                                Vec2::new(400.0, 240.0),
                                unbound_widgets::ObjectFit::Fill,
                            )
                            .with_tiling_mode(unbound_widgets::TilingMode::FourWay)
                            .with_address_mode(unbound_gpu::TextureAddressMode::Repeat)
                            .with_rotation(FRAC_PI_4)
                            .with_tile_rect(Rect::new(280.0, 150.0, 80.0, 60.0))
                            .with_tiling_viewport(Rect::new(0.0, 0.0, 400.0, 240.0)),
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(
            RotatedTilingApp {
                handle: ExternalTextureHandle(0),
            },
            Vec2::new(640.0, 480.0),
        );
        let handle =
            rt.asset_hub_mut()
                .upload_external_rgba8(64, 64, false, vec![255; 64 * 64 * 4]);
        rt.asset_hub_mut()
            .commit_external_texture_slot(handle, Ok(49));
        rt.application_mut().handle = handle;
        let _ = rt.frame(0.0);

        let image_prims: Vec<&GpuPrimitiveInstance> = rt
            .scene()
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 49)
            .collect();
        assert!(!image_prims.is_empty(), "expected emitted tiled primitives");
        let expected = [50.0, 30.0, 450.0, 270.0];
        for prim in image_prims {
            assert_ne!(prim.clip_idx, unbound_gpu::CLIP_NONE);
            let clip = rt.scene().clips[prim.clip_idx as usize];
            for (i, (&got, &exp)) in clip.aabb_clip.iter().zip(&expected).enumerate() {
                assert!((got - exp).abs() < 1e-3, "clip[{i}]={got} expected={exp}",);
            }
            assert_ne!(prim.transform_idx, 0);
        }
    }

    #[test]
    fn pointer_cancel_focus_loss_live_modifiers_and_controlled_capture_work_end_to_end() {
        const BG_KEY: u64 = 0x5230_0001;
        const ALT_KEY: u64 = 0x5230_0002;

        #[derive(Default)]
        struct CaptureProbeApp {
            cancelled_targets: Vec<Option<u64>>,
            observed_modifiers: Vec<Modifiers>,
            request_grab: Option<u64>,
            request_release: bool,
        }

        impl Application for CaptureProbeApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::PointerCancel { target } => {
                        self.cancelled_targets.push(target);
                        self.observed_modifiers.push(ctx.modifiers());
                    }
                    AppEvent::DragStart { .. } | AppEvent::Drag { .. } => {
                        self.observed_modifiers.push(ctx.modifiers());
                        if let Some(node) = self.request_grab.take() {
                            ctx.request_capture(node);
                        } else if core::mem::take(&mut self.request_release) {
                            ctx.release_capture();
                        }
                    }
                    AppEvent::PointerDown { .. } => {
                        self.observed_modifiers.push(ctx.modifiers());
                    }
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    BG_KEY,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(0.0, 0.0, 400.0, 300.0)
                        .flags(NodeFlags::INTERACTIVE),
                    |_| {},
                );
            }
        }

        let mut rt = AppRuntime::new(CaptureProbeApp::default(), Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        // 1. 实时修饰键在派发前同步至 AppContext。
        let shift_ctrl = Modifiers {
            shift: true,
            ctrl: true,
            alt: false,
            meta: false,
        };
        rt.set_modifiers(shift_ctrl);
        assert_eq!(rt.context().modifiers(), shift_ctrl);

        let _ = rt.pointer_down(Vec2::new(40.0, 40.0), PointerButton::Left);
        let _ = rt.pointer_move(Vec2::new(80.0, 80.0));
        assert_eq!(rt.app().observed_modifiers, vec![shift_ctrl, shift_ctrl]);

        // 2. cancel_pointer() 必须产出 PointerCancel { target: Some(BG_KEY) }。
        let _ = rt.cancel_pointer();
        assert_eq!(rt.app().cancelled_targets, vec![Some(BG_KEY)]);
        assert_eq!(rt.router.pointer().capture(), None);

        // 3. 再次按下拖拽后，窗口失焦应重置修饰键并触发 cancel_pointer()。
        rt.set_modifiers(shift_ctrl);
        let _ = rt.pointer_down(Vec2::new(40.0, 40.0), PointerButton::Left);
        let _ = rt.pointer_move(Vec2::new(90.0, 90.0));
        let _ = rt.set_window_focused(false);
        assert_eq!(rt.context().modifiers(), Modifiers::default());
        assert_eq!(rt.app().cancelled_targets, vec![Some(BG_KEY), Some(BG_KEY)]);
        assert_eq!(rt.router.pointer().capture(), None);

        // 4. 受控捕获请求：request_capture(ALT_KEY) 接管 BG_KEY 并触发原持有者取消，
        // 随后 release_capture() 释放 ALT_KEY。
        let _ = rt.set_window_focused(true);
        rt.application_mut().request_grab = Some(ALT_KEY);
        let _ = rt.pointer_down(Vec2::new(40.0, 40.0), PointerButton::Left);
        let _ = rt.pointer_move(Vec2::new(90.0, 90.0));
        assert_eq!(rt.router.pointer().capture(), Some(ALT_KEY));
        assert_eq!(
            rt.app().cancelled_targets,
            vec![Some(BG_KEY), Some(BG_KEY), Some(BG_KEY)]
        );

        rt.application_mut().request_release = true;
        let _ = rt.pointer_move(Vec2::new(110.0, 110.0));
        assert_eq!(rt.router.pointer().capture(), None);
        assert_eq!(
            rt.app().cancelled_targets,
            vec![Some(BG_KEY), Some(BG_KEY), Some(BG_KEY), Some(ALT_KEY)]
        );

        // 5. 边界场景：window_focused 此前已为 false，但仍存在活跃指针拖拽时，
        // 再次调用 set_window_focused(false) 必须执行 cancel_pointer() 清理。
        let _ = rt.pointer_up(Vec2::new(110.0, 110.0), PointerButton::Left);
        let _ = rt.set_window_focused(false);
        let _ = rt.pointer_down(Vec2::new(40.0, 40.0), PointerButton::Left);
        let _ = rt.pointer_move(Vec2::new(90.0, 90.0));
        assert!(rt.router.pointer().is_dragging());
        let _ = rt.set_window_focused(false);
        assert!(!rt.router.pointer().is_dragging());
        assert_eq!(rt.router.pointer().capture(), None);
        assert_eq!(
            rt.app().cancelled_targets,
            vec![
                Some(BG_KEY),
                Some(BG_KEY),
                Some(BG_KEY),
                Some(ALT_KEY),
                None,
                Some(BG_KEY),
            ]
        );
    }

    #[test]
    fn app_event_drag_start_preserves_initiating_pointer_button() {
        const TARGET_KEY: u64 = 0x5240_9241;

        #[derive(Default)]
        struct DragButtonApp {
            drag_start_buttons: Vec<PointerButton>,
        }

        impl Application for DragButtonApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn view(&mut self, _state: &(), view: &mut ViewBuilder<'_>) {
                view.container(
                    TARGET_KEY,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(0.0, 0.0, 300.0, 200.0)
                        .flags(NodeFlags::INTERACTIVE),
                    |_| {},
                );
            }

            fn reduce(
                &mut self,
                _state: &mut (),
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::DragStart {
                    node: TARGET_KEY,
                    button,
                    ..
                } = event
                {
                    self.drag_start_buttons.push(button);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        let mut rt = AppRuntime::new(DragButtonApp::default(), Vec2::new(300.0, 200.0));
        let _ = rt.frame(0.0);

        for button in [
            PointerButton::Left,
            PointerButton::Right,
            PointerButton::Middle,
        ] {
            let _ = rt.pointer_down(Vec2::new(40.0, 40.0), button);
            let _ = rt.pointer_move(Vec2::new(80.0, 40.0));
            let _ = rt.pointer_up(Vec2::new(80.0, 40.0), button);
        }

        assert_eq!(
            rt.app().drag_start_buttons,
            vec![
                PointerButton::Left,
                PointerButton::Right,
                PointerButton::Middle,
            ]
        );
    }

    #[test]
    fn edge_autoscroll_lease_wakes_8ms_advances_scroll_before_tick_and_clears_on_cancel_or_blur() {
        const SCROLL_KEY: u64 = 0x5240_0001;

        #[derive(Default)]
        struct EdgeScrollApp {
            events: Vec<(&'static str, Vec2)>,
            pending_lease: Option<Option<EdgeAutoScrollLease>>,
        }

        impl Application for EdgeScrollApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn view(&mut self, _state: &(), view: &mut ViewBuilder<'_>) {
                let area = unbound_widgets::ScrollableArea::both(
                    SCROLL_KEY,
                    Rect::new(0.0, 0.0, 400.0, 300.0),
                    Vec2::new(1200.0, 1200.0),
                    unbound_widgets::ScrollPersistence::Ephemeral,
                );
                view.register_scroll_area(area);
            }

            fn reduce(
                &mut self,
                _state: &mut (),
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if let Some(req) = self.pending_lease.take() {
                    ctx.set_edge_autoscroll(req);
                }
                match event {
                    AppEvent::ScrollChanged { target, offset } if target == SCROLL_KEY => {
                        self.events.push(("scroll", offset));
                    }
                    AppEvent::Tick { .. } => {
                        self.events.push(("tick", ctx.scroll_offset(SCROLL_KEY)));
                    }
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        let mut rt = AppRuntime::new(EdgeScrollApp::default(), Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);
        assert_eq!(rt.next_wake_in(), None);

        let vp = Rect::new(0.0, 0.0, 400.0, 300.0);

        // 1. 安全区内指针不触发短唤醒。
        rt.set_edge_autoscroll(Some(EdgeAutoScrollLease::new(
            SCROLL_KEY,
            vp,
            Vec2::new(200.0, 150.0),
            unbound_widgets::EdgeScrollAxes::BOTH,
        )));
        assert_eq!(rt.next_wake_in(), None);

        // 2. 指针进入右下角热区：next_wake_in 必须返回 8ms。
        rt.set_edge_autoscroll(Some(EdgeAutoScrollLease::new(
            SCROLL_KEY,
            vp,
            Vec2::new(395.0, 295.0),
            unbound_widgets::EdgeScrollAxes::BOTH,
        )));
        assert_eq!(rt.next_wake_in(), Some(Duration::from_millis(8)));

        // 3. tick 推进时应先更新 ScrollState 并派发 ScrollChanged，随后才派发 Tick。
        let _ = rt.tick(0.05);
        assert_eq!(rt.application().events.len(), 2);
        assert_eq!(rt.application().events[0].0, "scroll");
        assert_eq!(rt.application().events[1].0, "tick");
        assert!(rt.application().events[0].1.x > 0.0);
        assert!(rt.application().events[0].1.y > 0.0);
        assert_eq!(rt.application().events[0].1, rt.application().events[1].1);

        // 4. 抵达最大内容边界后，next_wake_in 应恢复为 None（不空转）。
        let _ = rt.tick(2.0);
        assert_eq!(
            rt.context().scroll_offset(SCROLL_KEY),
            Vec2::new(800.0, 900.0)
        );
        assert_eq!(rt.next_wake_in(), None);

        // 5. 切回左上角热区后恢复 8ms 短唤醒，cancel_pointer 自动清理租约。
        rt.set_edge_autoscroll(Some(EdgeAutoScrollLease::new(
            SCROLL_KEY,
            vp,
            Vec2::new(5.0, 5.0),
            unbound_widgets::EdgeScrollAxes::BOTH,
        )));
        assert_eq!(rt.next_wake_in(), Some(Duration::from_millis(8)));
        let _ = rt.cancel_pointer();
        assert_eq!(rt.edge_autoscroll(), None);
        assert_eq!(rt.next_wake_in(), None);

        // 6. set_window_focused(false) 自动清理租约。
        rt.set_edge_autoscroll(Some(EdgeAutoScrollLease::new(
            SCROLL_KEY,
            vp,
            Vec2::new(5.0, 5.0),
            unbound_widgets::EdgeScrollAxes::BOTH,
        )));
        assert_eq!(rt.next_wake_in(), Some(Duration::from_millis(8)));
        let _ = rt.set_window_focused(false);
        assert_eq!(rt.edge_autoscroll(), None);
        assert_eq!(rt.next_wake_in(), None);
    }

    #[test]
    fn runtime_marquee_select_blocks_middle_autoscroll_and_auto_releases_on_cancel_paths() {
        const SCROLL_KEY: u64 = 0x5251_0001;

        struct MarqueeArbitrationApp;

        impl Application for MarqueeArbitrationApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn view(&mut self, _state: &(), v: &mut ViewBuilder<'_>) {
                let area = unbound_widgets::ScrollableArea::vertical(
                    SCROLL_KEY,
                    Rect::new(0.0, 0.0, 300.0, 200.0),
                    1200.0,
                    unbound_widgets::ScrollPersistence::Ephemeral,
                );
                v.register_scroll_area(area);
            }

            fn reduce(
                &mut self,
                _state: &mut (),
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        let mut rt = AppRuntime::new(MarqueeArbitrationApp, Vec2::new(320.0, 240.0));
        let _ = rt.frame(0.0);

        // 激活 MarqueeSelect 期间：静音文件投放、工作区停靠，并阻止中键自动滚动。
        assert!(rt.begin_marquee_select(SCROLL_KEY).is_ok());
        assert!(rt.active_drag_kind().is_marquee_select());
        assert!(!rt.drag_arbitrator().allows_file_drop_zone());
        assert!(!rt.drag_arbitrator().allows_workspace_docking());
        assert!(!rt.drag_arbitrator().allows_middle_auto_scroll());

        let _ = rt.pointer_down(Vec2::new(100.0, 100.0), PointerButton::Middle);
        assert!(!rt.is_auto_scrolling());

        // 1. Esc 自动释放 MarqueeSelect 锁。
        let _ = rt.key(AppKey::Escape, true, Modifiers::default());
        assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);

        // 2. 右键自动释放 MarqueeSelect 锁。
        assert!(rt.begin_marquee_select(SCROLL_KEY).is_ok());
        let _ = rt.pointer_down(Vec2::new(100.0, 100.0), PointerButton::Right);
        assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);

        // 3. PointerCancel (cancel_pointer) 自动释放 MarqueeSelect 锁。
        assert!(rt.begin_marquee_select(SCROLL_KEY).is_ok());
        let _ = rt.cancel_pointer();
        assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);

        // 4. WindowFocused(false) 自动释放 MarqueeSelect 锁。
        assert!(rt.begin_marquee_select(SCROLL_KEY).is_ok());
        let _ = rt.set_window_focused(false);
        assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);
    }

    #[test]
    fn virtual_masonry_registers_interactive_hit_and_renders_clipped_marquee_overlay() {
        const MASONRY_KEY: u64 = 0x5252_0001;

        struct MasonryMarqueeApp {
            marquee: Option<Rect>,
        }

        impl Application for MasonryMarqueeApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn view(&mut self, _state: &(), v: &mut ViewBuilder<'_>) {
                let items = vec![
                    unbound_widgets::virtual_masonry::MasonryItem {
                        id: 1,
                        aspect_ratio: 1.0,
                    },
                    unbound_widgets::virtual_masonry::MasonryItem {
                        id: 2,
                        aspect_ratio: 1.0,
                    },
                ];
                let desc =
                    unbound_widgets::VirtualMasonryDesc::new(Rect::new(0.0, 0.0, 300.0, 240.0), 2)
                        .with_marquee_rect(self.marquee);
                v.virtual_masonry(MASONRY_KEY, desc, &items, 40.0, |cell, idx, _r| {
                    cell.text_primary(0x5252_1000 + idx as u64, format!("Item {idx}"), 14.0, 400);
                });
            }

            fn reduce(
                &mut self,
                _state: &mut (),
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        let mut rt_idle =
            AppRuntime::new(MasonryMarqueeApp { marquee: None }, Vec2::new(320.0, 260.0));
        let _ = rt_idle.frame(0.0);
        let idle_prim_count = rt_idle.scene().primitives.len();

        // 空白区可命中虚拟瀑布流背景容器（NodeFlags::INTERACTIVE）。
        let blank_hit = rt_idle
            .router()
            .pick(Vec2::new(150.0, 220.0))
            .expect("virtual_masonry blank area must be interactive");
        assert_eq!(blank_hit.node, MASONRY_KEY);

        // 开启 desc.marquee_rect 后，经标准 Fluent 选框原语追加裁剪后的选框图元。
        let mut rt_marquee = AppRuntime::new(
            MasonryMarqueeApp {
                marquee: Some(Rect::new(20.0, 30.0, 120.0, 90.0)),
            },
            Vec2::new(320.0, 260.0),
        );
        let _ = rt_marquee.frame(0.0);
        assert_eq!(rt_marquee.scene().primitives.len(), idle_prim_count + 1);
        let overlay_prim = rt_marquee
            .scene()
            .primitives
            .last()
            .expect("marquee primitive");
        assert_ne!(overlay_prim.clip_idx, unbound_gpu::data::CLIP_NONE);
    }

    #[test]
    fn declaration_order_reconciliation_preserves_toolbar_and_icon_slot_geometry() {
        const TOOLBAR_ROW: u64 = 0x6600_0001;
        const LEFT_A: u64 = 0x6600_0002;
        const LEFT_B: u64 = 0x6600_0003;
        const SPACER: u64 = 0x6600_0004;
        const RIGHT_BTN: u64 = 0x6600_0005;

        const ITEM_ROW: u64 = 0x6600_0010;
        const PLACEHOLDER_ICON: u64 = 0x6600_0011;
        const REAL_ICON: u64 = 0x6600_0012;
        const ITEM_LABEL: u64 = 0x6600_0013;

        #[derive(Default)]
        struct ReorderState {
            show_left_buttons: bool,
            icon_loaded: bool,
            reverse_left: bool,
        }

        struct ReorderApp;

        impl Application for ReorderApp {
            type State = ReorderState;

            fn init(&mut self, _ctx: &mut AppContext) -> ReorderState {
                ReorderState::default()
            }

            fn view(&mut self, state: &ReorderState, v: &mut ViewBuilder<'_>) {
                v.container(
                    0x6600_0000,
                    RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .height(Dim::percent(100.0)),
                    |root| {
                        // 1. 模拟命令栏：首帧窄窗隐藏左侧按钮，次帧宽窗恢复后不得跑到 spacer / 右侧按钮后面
                        root.container(
                            TOOLBAR_ROW,
                            RawNodeDesc::container()
                                .row()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(40.0))
                                .gap(4.0),
                            |bar| {
                                if state.show_left_buttons {
                                    if state.reverse_left {
                                        bar.container(
                                            LEFT_B,
                                            RawNodeDesc::container()
                                                .width(Dim::px(40.0))
                                                .height(Dim::px(32.0)),
                                            |_| {},
                                        );
                                        bar.container(
                                            LEFT_A,
                                            RawNodeDesc::container()
                                                .width(Dim::px(40.0))
                                                .height(Dim::px(32.0)),
                                            |_| {},
                                        );
                                    } else {
                                        bar.container(
                                            LEFT_A,
                                            RawNodeDesc::container()
                                                .width(Dim::px(40.0))
                                                .height(Dim::px(32.0)),
                                            |_| {},
                                        );
                                        bar.container(
                                            LEFT_B,
                                            RawNodeDesc::container()
                                                .width(Dim::px(40.0))
                                                .height(Dim::px(32.0)),
                                            |_| {},
                                        );
                                    }
                                }
                                bar.spacer(SPACER);
                                bar.container(
                                    RIGHT_BTN,
                                    RawNodeDesc::container()
                                        .width(Dim::px(60.0))
                                        .height(Dim::px(32.0)),
                                    |_| {},
                                );
                            },
                        );

                        // 2. 模拟详情行：首帧渲染占位图标 + 名称，次帧替换为真实图标键后图标必须仍在名称左侧
                        root.container(
                            ITEM_ROW,
                            RawNodeDesc::container()
                                .row()
                                .width(Dim::px(300.0))
                                .height(Dim::px(28.0))
                                .gap(6.0),
                            |row| {
                                if state.icon_loaded {
                                    row.container(
                                        REAL_ICON,
                                        RawNodeDesc::container()
                                            .width(Dim::px(16.0))
                                            .height(Dim::px(16.0)),
                                        |_| {},
                                    );
                                } else {
                                    row.container(
                                        PLACEHOLDER_ICON,
                                        RawNodeDesc::container()
                                            .width(Dim::px(16.0))
                                            .height(Dim::px(16.0)),
                                        |_| {},
                                    );
                                }
                                row.container(
                                    ITEM_LABEL,
                                    RawNodeDesc::container()
                                        .width(Dim::px(120.0))
                                        .height(Dim::px(16.0)),
                                    |_| {},
                                );
                            },
                        );
                    },
                );
            }

            fn reduce(
                &mut self,
                _state: &mut ReorderState,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        let mut rt = AppRuntime::new(ReorderApp, Vec2::new(600.0, 200.0));

        // Frame 1: 窄窗状态（仅 spacer + RIGHT_BTN）+ 占位图标
        let _ = rt.frame(0.0);
        let ph_rect = rt.widget_rect(PLACEHOLDER_ICON).expect("placeholder rect");
        let label_rect_1 = rt.widget_rect(ITEM_LABEL).expect("label rect frame 1");
        assert!(ph_rect.origin.x < label_rect_1.origin.x);

        // Frame 2: 宽窗恢复左侧按钮 + 异步图标加载完成切换为 REAL_ICON
        rt.state_mut().show_left_buttons = true;
        rt.state_mut().icon_loaded = true;
        rt.force_rebuild = true;
        let _ = rt.frame(0.016);

        let left_a = rt.widget_rect(LEFT_A).expect("LEFT_A rect");
        let left_b = rt.widget_rect(LEFT_B).expect("LEFT_B rect");
        let spacer = rt.widget_rect(SPACER).expect("SPACER rect");
        let right_btn = rt.widget_rect(RIGHT_BTN).expect("RIGHT_BTN rect");
        assert!(
            left_a.origin.x < left_b.origin.x
                && left_b.origin.x < spacer.origin.x
                && spacer.origin.x < right_btn.origin.x,
            "工具栏恢复后应严格遵循声明序：left_a={:?} left_b={:?} spacer={:?} right={:?}",
            left_a,
            left_b,
            spacer,
            right_btn,
        );
        assert!(
            left_a.origin.x < 10.0,
            "左侧按钮不得被 spacer 推到右侧：left_a={:?}",
            left_a
        );

        let real_icon = rt.widget_rect(REAL_ICON).expect("REAL_ICON rect");
        let label_rect_2 = rt.widget_rect(ITEM_LABEL).expect("label rect frame 2");
        assert!(
            real_icon.origin.x < label_rect_2.origin.x,
            "异步图标就绪后必须保持在名称左侧：icon={:?} label={:?}",
            real_icon,
            label_rect_2
        );

        // Frame 3: 兄弟顺序反转（LEFT_B 在 LEFT_A 之前）
        rt.state_mut().reverse_left = true;
        rt.force_rebuild = true;
        let _ = rt.frame(0.032);
        let left_a_3 = rt.widget_rect(LEFT_A).expect("LEFT_A rect frame 3");
        let left_b_3 = rt.widget_rect(LEFT_B).expect("LEFT_B rect frame 3");
        assert!(
            left_b_3.origin.x < left_a_3.origin.x,
            "兄弟声明序反转后坐标应同步反转：left_b={:?} left_a={:?}",
            left_b_3,
            left_a_3
        );
    }
    #[test]
    fn flyout_window_overlay_and_popover_keep_children_above_surface_without_blocking_scroll() {
        use unbound_icons::FluentIcon;
        use unbound_widgets::overlay::OverlayKind;
        use unbound_widgets::{ShellIconDesc, SliderDesc, SwitchDesc, WidgetIcon};

        const BG_BTN: u64 = 71_001;
        const SCROLL_KEY: u64 = 71_002;
        const ROW_ISLAND: u64 = 71_010;
        const ROW_INNER: u64 = 71_016;
        const ROW_ICON: u64 = 71_011;
        const ROW_BTN: u64 = 71_012;
        const ROW_SWITCH: u64 = 71_013;
        const ROW_SLIDER: u64 = 71_014;
        const ROW_TEXT: u64 = 71_015;
        const COL_ISLAND: u64 = 71_020;
        const COL_ICON: u64 = 71_021;
        const COL_BTN: u64 = 71_022;
        const OVERLAY_FLYOUT: u64 = 71_031;
        const OVERLAY_BTN: u64 = 71_032;

        #[derive(Default)]
        struct FloatingState {
            clicked: Vec<u64>,
            show_overlay: bool,
        }

        struct FloatingApp;

        impl Application for FloatingApp {
            type State = FloatingState;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                FloatingState::default()
            }

            fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
                view.container(
                    71_000,
                    RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .height(Dim::percent(100.0)),
                    |stage| {
                        // 底层常规流按钮与兄弟滚动区
                        stage.button(BG_BTN, ButtonDesc::label("Background"));
                        stage.container(
                            71_004,
                            RawNodeDesc::container()
                                .column()
                                .width(Dim::px(240.0))
                                .height(Dim::px(180.0)),
                            |box_sc| {
                                box_sc.scroll_view(
                                    SCROLL_KEY,
                                    ScrollViewConfig::vertical(),
                                    |sc| {
                                        sc.container(
                                            71_003,
                                            RawNodeDesc::container()
                                                .width(Dim::px(220.0))
                                                .height(Dim::px(900.0)),
                                            |_| {},
                                        );
                                    },
                                );
                            },
                        );

                        // 横向全悬浮浮岛（统一经 Flyout + WindowOverlay 承载）
                        stage.flyout_simple(
                            ROW_ISLAND,
                            FlyoutDesc::floating(Vec2::new(120.0, 16.0), 480.0)
                                .with_height(FlyoutExtent::fixed(40.0))
                                .with_kind(OverlayKind::WindowOverlay)
                                .with_padding(FlyoutPadding::Compact)
                                .with_gap(0.0),
                            |body| {
                                body.container(
                                    ROW_INNER,
                                    RawNodeDesc::container()
                                        .row()
                                        .align(unbound_abi::Align::Center)
                                        .gap(6.0),
                                    |row| {
                                        row.shell_icon(
                                            ROW_ICON,
                                            ShellIconDesc::new(FluentIcon::DragHandle).size(14.0),
                                        );
                                        row.button(
                                            ROW_BTN,
                                            ButtonDesc::label("Place").with_widget_icon(
                                                WidgetIcon::fluent(FluentIcon::Pictures),
                                            ),
                                        );
                                        row.switch(ROW_SWITCH, SwitchDesc::new(Rect::ZERO, "Grid"));
                                        row.slider(
                                            ROW_SLIDER,
                                            SliderDesc::new(Rect::ZERO, "Zoom", 1.0, 0.2, 4.0),
                                        );
                                        row.text_primary(ROW_TEXT, "100%", 12.0, 500);
                                    },
                                );
                            },
                        );

                        // 纵向全悬浮浮岛（统一经 Flyout + WindowOverlay 承载）
                        stage.flyout_simple(
                            COL_ISLAND,
                            FlyoutDesc::floating(Vec2::new(16.0, 80.0), 48.0)
                                .with_height(FlyoutExtent::fixed(140.0))
                                .with_kind(OverlayKind::WindowOverlay)
                                .with_padding(FlyoutPadding::Compact)
                                .with_gap(6.0),
                            |col| {
                                col.shell_icon(
                                    COL_ICON,
                                    ShellIconDesc::new(FluentIcon::Layers).size(16.0),
                                );
                                col.button(
                                    COL_BTN,
                                    ButtonDesc::label("")
                                        .with_widget_icon(WidgetIcon::fluent(FluentIcon::Save)),
                                );
                            },
                        );
                    },
                );

                if state.show_overlay {
                    view.flyout_simple(
                        OVERLAY_FLYOUT,
                        FlyoutDesc::floating(Vec2::new(200.0, 64.0), 180.0)
                            .with_height(FlyoutExtent::fixed(80.0))
                            .with_padding(FlyoutPadding::Compact)
                            .with_gap(4.0),
                        |menu| {
                            menu.button(OVERLAY_BTN, ButtonDesc::label("Menu Action"));
                        },
                    );
                }
            }

            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Click { node, .. } = event {
                    state.clicked.push(node);
                    return EventOutcome::new(DirtyFlags::LAYOUT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        let mut rt = AppRuntime::new(FloatingApp, Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);

        // 1. 两个浮岛背板必须拥有正的 split_z >= WINDOW_OVERLAY_BASE 且 < POPUP_BASE。
        let row_bd = rt
            .scene()
            .backdrops
            .iter()
            .find(|b| b.node == ROW_ISLAND)
            .expect("row flyout must emit an acrylic backdrop");
        let col_bd = rt
            .scene()
            .backdrops
            .iter()
            .find(|b| b.node == COL_ISLAND)
            .expect("column flyout must emit an acrylic backdrop");
        assert!(row_bd.z >= unbound_abi::LayerTier::GLOBAL_ISLAND_BASE);
        assert!(col_bd.z >= unbound_abi::LayerTier::GLOBAL_ISLAND_BASE);
        assert!(row_bd.z < unbound_abi::LayerTier::TRANSIENT_POPUP_BASE);
        assert!(col_bd.z < unbound_abi::LayerTier::TRANSIENT_POPUP_BASE);

        // 2. 浮岛内全部子控件图元深度均必须 >= 背板深度且 < LayerTier::TRANSIENT_POPUP_BASE。
        for child_key in [
            ROW_ICON, ROW_BTN, ROW_SWITCH, ROW_SLIDER, ROW_TEXT, COL_ICON, COL_BTN,
        ] {
            let span = rt
                .scene()
                .node_spans
                .get(&child_key)
                .copied()
                .unwrap_or_else(|| panic!("missing primitive span for child {child_key}"));
            let prims = &rt.scene().primitives[span.0 as usize..span.1 as usize];
            assert!(
                !prims.is_empty(),
                "child {child_key} inside floating flyout must emit primitives"
            );
            for prim in prims {
                let z = prim.depth_u16();
                assert!(
                    (unbound_abi::LayerTier::GLOBAL_ISLAND_BASE
                        ..unbound_abi::LayerTier::TRANSIENT_POPUP_BASE)
                        .contains(&z),
                    "child {child_key} primitive z={z} must lie in [WINDOW_OVERLAY_BASE, POPUP_BASE)"
                );
            }
        }

        // 3. 底层常规流按钮图元深度必须严格低于浮岛背板。
        let bg_span = rt
            .scene()
            .node_spans
            .get(&BG_BTN)
            .copied()
            .expect("background button span");
        for prim in &rt.scene().primitives[bg_span.0 as usize..bg_span.1 as usize] {
            assert!(
                prim.depth_u16() < unbound_abi::LayerTier::GLOBAL_ISLAND_BASE,
                "background primitive z={} must be < WINDOW_OVERLAY_BASE",
                prim.depth_u16()
            );
        }

        // 4. 点击浮岛按钮与滚动兄弟滚动区均正常生效。
        let row_btn_rect = rt.widget_rect(ROW_BTN).expect("ROW_BTN rect");
        assert!(row_btn_rect.width() > 0.0 && row_btn_rect.height() > 0.0);
        let btn_center = Vec2::new(
            row_btn_rect.origin.x + row_btn_rect.width() * 0.5,
            row_btn_rect.origin.y + row_btn_rect.height() * 0.5,
        );
        rt.pointer_move(btn_center);
        rt.pointer_down(btn_center, PointerButton::Left);
        rt.pointer_up(btn_center, PointerButton::Left);
        assert!(
            rt.state().clicked.contains(&ROW_BTN),
            "clicking button inside floating flyout must dispatch Click"
        );

        let scroll_rect = rt.widget_rect(SCROLL_KEY).expect("SCROLL_KEY rect");
        let scroll_center = Vec2::new(
            scroll_rect.origin.x + scroll_rect.width() * 0.5,
            scroll_rect.origin.y + scroll_rect.height() * 0.5,
        );
        let before_scroll = rt.ctx.scroll_offset(SCROLL_KEY).y;
        rt.wheel(scroll_center, Vec2::new(0.0, -60.0));
        let after_scroll = rt.ctx.scroll_offset(SCROLL_KEY).y;
        assert!(
            after_scroll > before_scroll,
            "floating flyout must not block sibling scroll areas: before={before_scroll}, after={after_scroll}"
        );

        // 5. 同帧打开 Popover 级 Flyout 时，弹层背板与子控件层级严格高于 WindowOverlay 浮岛。
        rt.state_mut().show_overlay = true;
        rt.force_rebuild = true;
        let _ = rt.frame(0.016);
        let overlay_bd = rt
            .scene()
            .backdrops
            .iter()
            .find(|b| b.node == OVERLAY_FLYOUT)
            .expect("popover flyout backdrop");
        assert!(
            overlay_bd.z >= unbound_abi::LayerTier::TRANSIENT_POPUP_BASE,
            "popover flyout must inherit overlay_z >= POPUP_BASE, got {}",
            overlay_bd.z
        );
        let overlay_btn_span = rt
            .scene()
            .node_spans
            .get(&OVERLAY_BTN)
            .copied()
            .expect("OVERLAY_BTN span");
        for prim in &rt.scene().primitives[overlay_btn_span.0 as usize..overlay_btn_span.1 as usize]
        {
            assert!(
                prim.depth_u16() >= overlay_bd.z,
                "overlay button primitive z={} must be >= overlay backdrop z={}",
                prim.depth_u16(),
                overlay_bd.z
            );
        }
    }

    #[test]
    fn flyout_solid_override_keeps_children_above_fallback_surface() {
        use unbound_theme::{SurfaceOverride, SurfaceStyle};

        const ACRYLIC_FLYOUT: u64 = 71_100;
        const ACRYLIC_BTN: u64 = 71_101;
        const SOLID_FLYOUT: u64 = 71_110;
        const SOLID_BTN: u64 = 71_111;

        struct StandaloneFlyoutApp;

        impl Application for StandaloneFlyoutApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                view.flyout_simple(
                    ACRYLIC_FLYOUT,
                    FlyoutDesc::floating(Vec2::new(16.0, 16.0), 200.0)
                        .with_height(FlyoutExtent::fixed(64.0))
                        .with_padding(FlyoutPadding::Compact),
                    |flyout| {
                        flyout.button(ACRYLIC_BTN, ButtonDesc::label("Acrylic"));
                    },
                );
                view.flyout_simple(
                    SOLID_FLYOUT,
                    FlyoutDesc::floating(Vec2::new(16.0, 120.0), 200.0)
                        .with_height(FlyoutExtent::fixed(64.0))
                        .with_padding(FlyoutPadding::Compact)
                        .with_surface_override(SurfaceOverride::Style(SurfaceStyle::Solid)),
                    |flyout| {
                        flyout.button(SOLID_BTN, ButtonDesc::label("Solid Fallback"));
                    },
                );
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        let mut rt = AppRuntime::new(StandaloneFlyoutApp, Vec2::new(500.0, 400.0));
        let _ = rt.frame(0.0);

        let flyout_bd = rt
            .scene()
            .backdrops
            .iter()
            .find(|b| b.node == ACRYLIC_FLYOUT)
            .expect("acrylic flyout must emit backdrop");
        assert!(flyout_bd.z >= unbound_abi::LayerTier::TRANSIENT_POPUP_BASE);

        assert!(
            !rt.scene().backdrops.iter().any(|b| b.node == SOLID_FLYOUT),
            "Solid override must use surface fallback instead of GPU backdrop"
        );
        let solid_bg_span = rt
            .scene()
            .node_spans
            .get(&SOLID_FLYOUT)
            .copied()
            .expect("SOLID_FLYOUT fallback span");
        let solid_bg_max_z = rt.scene().primitives
            [solid_bg_span.0 as usize..solid_bg_span.1 as usize]
            .iter()
            .map(GpuPrimitiveInstance::depth_u16)
            .max()
            .expect("fallback surface primitive");

        let solid_btn_span = rt
            .scene()
            .node_spans
            .get(&SOLID_BTN)
            .copied()
            .expect("SOLID_BTN span");
        for prim in &rt.scene().primitives[solid_btn_span.0 as usize..solid_btn_span.1 as usize] {
            assert!(
                prim.depth_u16() >= solid_bg_max_z,
                "Solid fallback child z={} must be >= fallback surface z={}",
                prim.depth_u16(),
                solid_bg_max_z
            );
        }
    }

    #[test]
    fn flyout_surface_blocks_stage_hover_and_preserves_app_cursor_override() {
        use unbound_widgets::overlay::OverlayKind;

        const STAGE_KEY: u64 = 0xAC10_0001;
        const ISLAND_KEY: u64 = 0xAC10_0002;
        const ISLAND_BTN: u64 = 0xAC10_0003;

        struct App;
        impl Application for App {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                let stage_desc = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0))
                    .flags(NodeFlags::INTERACTIVE)
                    .cursor_icon(NodeCursorIcon::Default);
                view.container(STAGE_KEY, stage_desc, |stage| {
                    stage.flyout_simple(
                        ISLAND_KEY,
                        FlyoutDesc::floating(Vec2::new(40.0, 40.0), 220.0)
                            .with_height(FlyoutExtent::fixed(48.0))
                            .with_kind(OverlayKind::WindowOverlay)
                            .with_scroll(FlyoutScrollBody::None)
                            .with_padding(FlyoutPadding::Comfortable)
                            .with_gap(8.0),
                        |island| {
                            island.button(ISLAND_BTN, ButtonDesc::label("Action"));
                        },
                    );
                });
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::PointerMove { hovered, .. } = event {
                    if hovered == Some(STAGE_KEY) {
                        ctx.cursor = CursorKind::Grab;
                    }
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        let mut rt = AppRuntime::new(App, Vec2::new(640.0, 400.0));
        rt.frame(0.0);

        // 1. 悬停底层舞台：应用层覆写为 Grab，且后续重绘帧不得冲刷回 Default。
        rt.pointer_move(Vec2::new(10.0, 10.0));
        assert_eq!(rt.cursor(), CursorKind::Grab);
        rt.force_rebuild = true;
        rt.frame(0.016);
        assert_eq!(
            rt.cursor(),
            CursorKind::Grab,
            "app cursor override must persist across frame rebuilds without flickering"
        );

        // 2. 悬停浮岛内边距留白：由 SurfaceChrome 命中区接管为 Default，严禁穿透到底层舞台。
        rt.pointer_move(Vec2::new(44.0, 60.0));
        assert_eq!(rt.context().hovered, Some(ISLAND_KEY));
        assert_eq!(rt.cursor(), CursorKind::Default);

        // 3. 悬停浮岛内部按钮：命中子按钮并稳定呈现 Pointer 光标。
        let btn_rect = rt.widget_rect(ISLAND_BTN).expect("ISLAND_BTN rect");
        let btn_center = Vec2::new(
            btn_rect.origin.x + btn_rect.width() * 0.5,
            btn_rect.origin.y + btn_rect.height() * 0.5,
        );
        rt.pointer_move(btn_center);
        assert_eq!(rt.context().hovered, Some(ISLAND_BTN));
        assert_eq!(rt.cursor(), CursorKind::Pointer);
        rt.force_rebuild = true;
        rt.frame(0.016);
        assert_eq!(rt.cursor(), CursorKind::Pointer);
    }

    #[test]
    fn app_context_overlay_node_and_point_queries_track_open_and_close() {
        use unbound_widgets::overlay::OverlayEntry;

        const CANVAS_BOX_KEY: u64 = 73_101;
        const ANCHOR_BTN_KEY: u64 = 73_102;
        const OVERLAY_KEY: u64 = 73_103;
        const OVERLAY_SLIDER_KEY: u64 = 73_104;

        struct OverlayQueryApp {
            show_overlay: bool,
        }

        impl Application for OverlayQueryApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), ui: &mut ViewBuilder<'_>) {
                ui.container(
                    CANVAS_BOX_KEY,
                    RawNodeDesc::container().column().size(800.0, 600.0),
                    |c| {
                        c.button(
                            ANCHOR_BTN_KEY,
                            ButtonDesc::new(Rect::new(20.0, 20.0, 100.0, 32.0), "Anchor"),
                        );
                    },
                );
                if self.show_overlay {
                    let bounds = Rect::new(200.0, 120.0, 260.0, 140.0);
                    ui.overlay_layer(
                        OVERLAY_KEY,
                        OverlayEntry::popover(
                            OVERLAY_KEY,
                            unbound_widgets::overlay::OverlayAnchor::Mounted(
                                unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_BTN_KEY),
                            ),
                            bounds,
                        ),
                        |ov| {
                            ov.slider(
                                OVERLAY_SLIDER_KEY,
                                SliderDesc::new(
                                    Rect::new(0.0, 0.0, 220.0, 28.0),
                                    "Opacity",
                                    0.5,
                                    0.0,
                                    1.0,
                                ),
                            );
                        },
                    );
                }
            }
        }

        let mut rt = AppRuntime::new(
            OverlayQueryApp { show_overlay: true },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt.frame(0.0);

        // 浮层开启期间：浮层根与其嵌套滑块命中浮层，主画布容器与按钮不命中。
        assert!(rt.context().is_node_in_overlay(OVERLAY_KEY));
        assert!(rt.context().is_node_in_overlay(OVERLAY_SLIDER_KEY));
        assert!(!rt.context().is_node_in_overlay(CANVAS_BOX_KEY));
        assert!(!rt.context().is_node_in_overlay(ANCHOR_BTN_KEY));

        // 坐标命中查询：浮层内返回 true，浮层外返回 false。
        assert!(rt.context().is_point_in_overlay(Vec2::new(250.0, 160.0)));
        assert!(!rt.context().is_point_in_overlay(Vec2::new(30.0, 30.0)));
        assert!(!rt.context().is_point_in_overlay(Vec2::new(700.0, 500.0)));

        // 通过 Esc 关闭浮层后（即使尚未重建下一帧），节点与坐标查询均立即清理为 false。
        let _ = rt.key(AppKey::Escape, true, Modifiers::default());
        assert!(!rt.context().is_node_in_overlay(OVERLAY_KEY));
        assert!(!rt.context().is_node_in_overlay(OVERLAY_SLIDER_KEY));
        assert!(!rt.context().is_point_in_overlay(Vec2::new(250.0, 160.0)));

        // 重建下一帧（关闭状态）后保持 false，无陈旧状态残留。
        rt.application_mut().show_overlay = false;
        rt.invalidate();
        let _ = rt.frame(0.016);
        assert!(!rt.context().is_node_in_overlay(OVERLAY_KEY));
        assert!(!rt.context().is_node_in_overlay(OVERLAY_SLIDER_KEY));
        assert!(!rt.context().is_point_in_overlay(Vec2::new(250.0, 160.0)));
    }

    #[test]
    fn app_context_is_mounted_widget_distinguishes_widgets_and_containers() {
        const CONTAINER_KEY: u64 = 73_201;
        const SLIDER_KEY: u64 = 73_202;
        const CHECKBOX_KEY: u64 = 73_203;

        struct MountedWidgetApp;
        impl Application for MountedWidgetApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), ui: &mut ViewBuilder<'_>) {
                ui.container(
                    CONTAINER_KEY,
                    RawNodeDesc::container()
                        .column()
                        .size(400.0, 300.0)
                        .gap(8.0),
                    |c| {
                        c.slider(
                            SLIDER_KEY,
                            SliderDesc::new(
                                Rect::new(0.0, 0.0, 200.0, 28.0),
                                "Volume",
                                0.5,
                                0.0,
                                1.0,
                            ),
                        );
                        c.checkbox(
                            CHECKBOX_KEY,
                            CheckboxDesc::new(Rect::new(0.0, 0.0, 120.0, 28.0), "Mute"),
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(MountedWidgetApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        assert!(rt.context().is_mounted_widget(SLIDER_KEY));
        assert!(rt.context().is_mounted_widget(CHECKBOX_KEY));
        assert!(!rt.context().is_mounted_widget(CONTAINER_KEY));
        assert!(!rt.context().is_mounted_widget(999_999));
    }

    #[test]
    fn slider_drag_start_and_drag_update_value_and_set_widget_consumed() {
        const CANVAS_KEY: u64 = 73_301;
        const SLIDER_KEY: u64 = 73_302;

        struct SliderDragApp {
            drag_start_consumed: Vec<(u64, bool, Option<f32>)>,
            drag_consumed: Vec<(u64, bool, Option<f32>)>,
            pointer_move_consumed: Vec<bool>,
        }

        impl Application for SliderDragApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut (),
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::DragStart { node, .. } => {
                        self.drag_start_consumed.push((
                            node,
                            ctx.is_widget_consumed(),
                            ctx.slider_value(SLIDER_KEY),
                        ));
                    }
                    AppEvent::Drag { node, .. } => {
                        self.drag_consumed.push((
                            node,
                            ctx.is_widget_consumed(),
                            ctx.slider_value(SLIDER_KEY),
                        ));
                    }
                    AppEvent::PointerMove { .. } => {
                        self.pointer_move_consumed.push(ctx.is_widget_consumed());
                    }
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), ui: &mut ViewBuilder<'_>) {
                ui.container(
                    CANVAS_KEY,
                    RawNodeDesc::container()
                        .column()
                        .size(500.0, 300.0)
                        .flags(NodeFlags::INTERACTIVE),
                    |c| {
                        c.slider(
                            SLIDER_KEY,
                            SliderDesc::new(Rect::new(0.0, 0.0, 240.0, 32.0), "", 0.0, 0.0, 100.0),
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(
            SliderDragApp {
                drag_start_consumed: Vec::new(),
                drag_consumed: Vec::new(),
                pointer_move_consumed: Vec::new(),
            },
            Vec2::new(500.0, 300.0),
        );
        let _ = rt.frame(0.0);

        let slider_rect = rt
            .widget_rect(SLIDER_KEY)
            .expect("slider layout rect must exist");
        let y = slider_rect.origin.y + slider_rect.size.y * 0.5;
        let x_start = slider_rect.origin.x + slider_rect.size.x * 0.10;
        let x_mid = slider_rect.origin.x + slider_rect.size.x * 0.50;
        let x_end = slider_rect.origin.x + slider_rect.size.x * 0.85;

        // 按下并拖动滑块：DragStart 与 Drag 期间均应标记 widget_consumed == true 且同步更新滑块值。
        let _ = rt.pointer_move(Vec2::new(x_start, y));
        let _ = rt.pointer_down(Vec2::new(x_start, y), PointerButton::Left);
        let _ = rt.pointer_move(Vec2::new(x_mid, y));
        let _ = rt.pointer_move(Vec2::new(x_end, y));
        let _ = rt.pointer_up(Vec2::new(x_end, y), PointerButton::Left);

        // 派发返回后标志必须复位为 false，杜绝跨事件泄漏。
        assert!(!rt.context().is_widget_consumed());

        let slider_drag_starts: Vec<_> = rt
            .app()
            .drag_start_consumed
            .iter()
            .copied()
            .filter(|(node, _, _)| *node == SLIDER_KEY)
            .collect();
        assert_eq!(
            slider_drag_starts.len(),
            1,
            "SliderDesc drag must fire DragStart into app.reduce"
        );
        assert!(
            slider_drag_starts[0].1,
            "is_widget_consumed() must be true during SliderDesc DragStart"
        );
        let drag_start_val = slider_drag_starts[0]
            .2
            .expect("slider value must be present during DragStart");
        assert!(
            drag_start_val > 30.0 && drag_start_val < 70.0,
            "SliderDesc value must already be updated on DragStart, got {drag_start_val}"
        );

        let slider_drags: Vec<_> = rt
            .app()
            .drag_consumed
            .iter()
            .copied()
            .filter(|(node, _, _)| *node == SLIDER_KEY)
            .collect();
        assert!(
            !slider_drags.is_empty(),
            "SliderDesc drag must fire Drag into app.reduce"
        );
        assert!(
            slider_drags.iter().all(|(_, consumed, _)| *consumed),
            "is_widget_consumed() must be true during SliderDesc Drag"
        );
        let drag_end_val = slider_drags
            .last()
            .and_then(|(_, _, val)| *val)
            .expect("slider value must be present during Drag");
        assert!(
            drag_end_val > drag_start_val,
            "SliderDesc value must advance on Drag: start={drag_start_val}, end={drag_end_val}"
        );

        // 普通 PointerMove 事件期间 is_widget_consumed() 必须为 false。
        assert!(
            !rt.app().pointer_move_consumed.is_empty()
                && rt.app().pointer_move_consumed.iter().all(|c| !*c),
            "is_widget_consumed() must be false during plain PointerMove"
        );

        // 在非控件普通容器上拖拽：DragStart 与 Drag 期间 is_widget_consumed() 必须为 false。
        let canvas_start = Vec2::new(400.0, 200.0);
        let canvas_mid = Vec2::new(440.0, 220.0);
        let canvas_end = Vec2::new(470.0, 240.0);
        let _ = rt.pointer_move(canvas_start);
        let _ = rt.pointer_down(canvas_start, PointerButton::Left);
        let _ = rt.pointer_move(canvas_mid);
        let _ = rt.pointer_move(canvas_end);
        let _ = rt.pointer_up(canvas_end, PointerButton::Left);

        let canvas_drag_starts: Vec<_> = rt
            .app()
            .drag_start_consumed
            .iter()
            .copied()
            .filter(|(node, _, _)| *node == CANVAS_KEY)
            .collect();
        assert_eq!(canvas_drag_starts.len(), 1);
        assert!(
            !canvas_drag_starts[0].1,
            "is_widget_consumed() must be false when dragging non-widget container"
        );
    }

    #[test]
    fn visible_surface_blocks_pointer_while_transparent_and_pointer_through_pass_through() {
        const STAGE_KEY: u64 = 75_901;
        const SURFACE_PANEL_KEY: u64 = 75_902;
        const THROUGH_PANEL_KEY: u64 = 75_903;
        const LAYOUT_WRAPPER_KEY: u64 = 75_904;

        struct SurfaceHitApp {
            clicked: Vec<u64>,
        }

        impl Application for SurfaceHitApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), event: AppEvent, _: &mut AppContext) -> EventOutcome {
                if let AppEvent::Click { node, .. } = event {
                    self.clicked.push(node);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), ui: &mut ViewBuilder<'_>) {
                ui.container(
                    STAGE_KEY,
                    RawNodeDesc::container()
                        .size(600.0, 400.0)
                        .flags(NodeFlags::INTERACTIVE),
                    |stage| {
                        // 1. 有可见背景表面、未设 INTERACTIVE 且未设 POINTER_THROUGH：默认拦截指针。
                        stage.container(
                            SURFACE_PANEL_KEY,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(20.0, 20.0, 140.0, 100.0)
                                .fill_rgba([32, 32, 36, 240])
                                .stop_pointer_bubble(),
                            |_| {},
                        );
                        // 2. 有可见背景表面、显式设 POINTER_THROUGH：允许指针穿透至底层舞台。
                        stage.container(
                            THROUGH_PANEL_KEY,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(200.0, 20.0, 140.0, 100.0)
                                .fill_rgba([32, 32, 36, 180])
                                .pointer_through(),
                            |_| {},
                        );
                        // 3. 纯透明无填充布局包装容器：绝不拦截指针，点击穿透至底层舞台。
                        stage.container(
                            LAYOUT_WRAPPER_KEY,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(380.0, 20.0, 140.0, 100.0),
                            |_| {},
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(
            SurfaceHitApp {
                clicked: Vec::new(),
            },
            Vec2::new(600.0, 400.0),
        );
        let _ = rt.frame(0.016);

        // 点击可见表面面板：命中面板且不穿透/不冒泡到底层舞台。
        let on_surface = Vec2::new(60.0, 60.0);
        assert_eq!(
            rt.router.pick(on_surface).map(|h| h.node),
            Some(SURFACE_PANEL_KEY)
        );
        let _ = rt.pointer_down(on_surface, PointerButton::Left);
        let _ = rt.pointer_up(on_surface, PointerButton::Left);
        assert_eq!(rt.app().clicked, vec![SURFACE_PANEL_KEY]);

        // 点击 POINTER_THROUGH 面板：穿透直接命中底层舞台。
        rt.app.clicked.clear();
        let on_through = Vec2::new(240.0, 60.0);
        assert_eq!(rt.router.pick(on_through).map(|h| h.node), Some(STAGE_KEY));
        let _ = rt.pointer_down(on_through, PointerButton::Left);
        let _ = rt.pointer_up(on_through, PointerButton::Left);
        assert_eq!(rt.app().clicked, vec![STAGE_KEY]);

        // 点击纯透明无填充包装容器：穿透直接命中底层舞台。
        rt.app.clicked.clear();
        let on_wrapper = Vec2::new(420.0, 60.0);
        assert_eq!(rt.router.pick(on_wrapper).map(|h| h.node), Some(STAGE_KEY));
        let _ = rt.pointer_down(on_wrapper, PointerButton::Left);
        let _ = rt.pointer_up(on_wrapper, PointerButton::Left);
        assert_eq!(rt.app().clicked, vec![STAGE_KEY]);
    }

    #[test]
    fn stop_pointer_bubble_cuts_off_click_double_click_and_wheel_before_stage() {
        const STAGE_KEY: u64 = 75_911;
        const TOOLBAR_KEY: u64 = 75_912;
        const TOOL_BTN_KEY: u64 = 75_913;

        struct BubbleBarrierApp {
            downs: Vec<u64>,
            clicks: Vec<u64>,
            double_clicks: Vec<u64>,
            wheels: Vec<u64>,
        }

        impl Application for BubbleBarrierApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), event: AppEvent, _: &mut AppContext) -> EventOutcome {
                match event {
                    AppEvent::PointerDown {
                        target: Some(node), ..
                    } => self.downs.push(node),
                    AppEvent::Click { node, .. } => self.clicks.push(node),
                    AppEvent::DoubleClick { node, .. } => self.double_clicks.push(node),
                    AppEvent::Wheel {
                        target: Some(node), ..
                    } => self.wheels.push(node),
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), ui: &mut ViewBuilder<'_>) {
                ui.container(
                    STAGE_KEY,
                    RawNodeDesc::container()
                        .size(600.0, 400.0)
                        .flags(NodeFlags::INTERACTIVE),
                    |stage| {
                        stage.container(
                            TOOLBAR_KEY,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(40.0, 40.0, 200.0, 60.0)
                                .fill_rgba([40, 40, 44, 255])
                                .stop_pointer_bubble()
                                .stop_wheel_bubble(),
                            |bar| {
                                bar.container(
                                    TOOL_BTN_KEY,
                                    RawNodeDesc::container()
                                        .size(80.0, 40.0)
                                        .flags(NodeFlags::INTERACTIVE),
                                    |_| {},
                                );
                            },
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(
            BubbleBarrierApp {
                downs: Vec::new(),
                clicks: Vec::new(),
                double_clicks: Vec::new(),
                wheels: Vec::new(),
            },
            Vec2::new(600.0, 400.0),
        );
        let _ = rt.frame(0.016);

        let pt = Vec2::new(70.0, 55.0);
        // 连续两次点击触发 DoubleClick。
        let _ = rt.pointer_down(pt, PointerButton::Left);
        let _ = rt.pointer_up(pt, PointerButton::Left);
        let _ = rt.frame(0.05);
        let _ = rt.pointer_down(pt, PointerButton::Left);
        let _ = rt.pointer_up(pt, PointerButton::Left);
        let _ = rt.wheel(pt, Vec2::new(0.0, -1.0));

        assert!(!rt.app().downs.contains(&STAGE_KEY));
        assert!(!rt.app().clicks.contains(&STAGE_KEY));
        assert!(!rt.app().double_clicks.contains(&STAGE_KEY));
        assert!(!rt.app().wheels.contains(&STAGE_KEY));
        assert!(rt.app().double_clicks.contains(&TOOL_BTN_KEY));
        assert!(rt.app().double_clicks.contains(&TOOLBAR_KEY));
    }

    #[test]
    fn double_click_guard_stops_bubbling_when_click_or_down_was_consumed() {
        const STAGE_KEY: u64 = 75_921;
        const CHILD_STOP_KEY: u64 = 75_922;

        struct DoubleClickGuardApp {
            double_clicks: Vec<u64>,
        }

        impl Application for DoubleClickGuardApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), event: AppEvent, _: &mut AppContext) -> EventOutcome {
                match event {
                    AppEvent::Click { node, .. } if node == CHILD_STOP_KEY => {
                        return EventOutcome::new(DirtyFlags::NONE).stop();
                    }
                    AppEvent::DoubleClick { node, .. } => {
                        self.double_clicks.push(node);
                    }
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), ui: &mut ViewBuilder<'_>) {
                ui.container(
                    STAGE_KEY,
                    RawNodeDesc::container()
                        .size(600.0, 400.0)
                        .flags(NodeFlags::INTERACTIVE),
                    |stage| {
                        stage.container(
                            CHILD_STOP_KEY,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(30.0, 30.0, 120.0, 60.0)
                                .flags(NodeFlags::INTERACTIVE),
                            |_| {},
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(
            DoubleClickGuardApp {
                double_clicks: Vec::new(),
            },
            Vec2::new(600.0, 400.0),
        );
        let _ = rt.frame(0.016);

        let pt = Vec2::new(60.0, 50.0);
        let _ = rt.pointer_down(pt, PointerButton::Left);
        let _ = rt.pointer_up(pt, PointerButton::Left);
        let _ = rt.frame(0.05);
        let _ = rt.pointer_down(pt, PointerButton::Left);
        let _ = rt.pointer_up(pt, PointerButton::Left);

        assert!(
            !rt.app().double_clicks.contains(&STAGE_KEY),
            "DoubleClick must not bubble to ancestor stage after child consumed Click with Propagation::Stop"
        );
    }

    #[test]
    fn primary_title_bar_buttons_arbitrates_by_z_order_then_seq_and_syncs_height() {
        struct MultiBindingApp {
            include_overlay: bool,
        }

        impl Application for MultiBindingApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::default()
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                // 同 Z 序先后登记两个标题栏：后登记者（seq 更大）应胜出。
                ui.register_title_bar_binding_with_meta(
                    0x9001, 0x9101, 0x9102, 0x9103, false, 100, 32.0,
                );
                ui.register_title_bar_binding_with_meta(
                    0x9002, 0x9201, 0x9202, 0x9203, false, 100, 36.0,
                );
                if self.include_overlay {
                    // 高 Z 序覆盖层标题栏无论顺序如何都应确定性胜出。
                    ui.register_title_bar_binding_with_meta(
                        0x9003, 0x9301, 0x9302, 0x9303, false, 704, 48.0,
                    );
                }
            }
        }

        let mut rt = AppRuntime::new(
            MultiBindingApp {
                include_overlay: false,
            },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt.frame(0.016);
        assert_eq!(
            rt.primary_title_bar_buttons(),
            Some((0x9201, 0x9202, 0x9203)),
            "same z_order bindings must deterministically pick the higher seq"
        );
        assert_eq!(rt.active_title_bar_height(), 36.0);
        assert_eq!(rt.context().title_bar_height(), 36.0);

        let mut rt_overlay = AppRuntime::new(
            MultiBindingApp {
                include_overlay: true,
            },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt_overlay.frame(0.016);
        assert_eq!(
            rt_overlay.primary_title_bar_buttons(),
            Some((0x9301, 0x9302, 0x9303)),
            "higher z_order title bar binding must deterministically win"
        );
        assert_eq!(rt_overlay.active_title_bar_height(), 48.0);
        assert_eq!(rt_overlay.context().title_bar_height(), 48.0);
    }

    #[test]
    fn title_bar_overlay_inherits_height_and_blank_right_click_emits_system_menu() {
        struct OverlayTitleBarApp {
            with_overlay: bool,
        }

        impl Application for OverlayTitleBarApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::default()
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.column(ui_key!("root_col"), |col| {
                    col.title_bar_custom(
                        unbound_widgets::TitleBarDesc::new("Main Window")
                            .subtitle("Workspace")
                            .height_preset(unbound_widgets::TitleBarHeight::Tall),
                        TitleBarSlots::default().actions(|act| {
                            act.button(
                                ui_key!("tb_action_btn"),
                                unbound_widgets::ButtonDesc::new(
                                    unbound_math::Rect::ZERO,
                                    "Action",
                                ),
                            );
                        }),
                    );
                    if self.with_overlay {
                        col.title_bar_overlay(None);
                    }
                });
            }
        }

        // 1. 验证空白拖拽区在右键抬起（未消费 ContextMenu）时触发 ShowSystemMenu，
        //    而在按下阶段、控制按钮或插槽子按钮上右键均不会误弹系统菜单。
        let mut rt = AppRuntime::new(
            OverlayTitleBarApp {
                with_overlay: false,
            },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt.frame(0.016);
        assert_eq!(
            rt.active_title_bar_height(),
            unbound_widgets::TITLE_BAR_FUSED_HEIGHT
        );

        let drag_pt = Vec2::new(300.0, 20.0);
        let _ = rt.pointer_move(drag_pt);
        let _ = rt.pointer_down(drag_pt, PointerButton::Right);
        assert!(
            rt.drain_window_commands().is_empty(),
            "right pointer_down must not prematurely emit ShowSystemMenu before ContextMenu"
        );
        let _ = rt.pointer_up(drag_pt, PointerButton::Right);
        let cmds = rt.drain_window_commands();
        assert_eq!(
            cmds,
            vec![WindowCommand::ShowSystemMenu {
                pos: Some((drag_pt.x, drag_pt.y)),
            }],
            "right-clicking blank title bar drag area must emit ShowSystemMenu on ContextMenu"
        );

        let action_rect = rt
            .widget_rect(ui_key!("tb_action_btn"))
            .expect("title bar action button must have a laid-out rect");
        let _ = rt.pointer_move(action_rect.center());
        let _ = rt.pointer_down(action_rect.center(), PointerButton::Right);
        let _ = rt.pointer_up(action_rect.center(), PointerButton::Right);
        assert!(
            rt.drain_window_commands().is_empty(),
            "right-clicking a child widget inside title bar slots must not emit ShowSystemMenu"
        );

        let close_rect = rt
            .widget_rect(unbound_widgets::TITLE_BAR_CLOSE_ID)
            .expect("close button must have a laid-out rect");
        let _ = rt.pointer_move(close_rect.center());
        let _ = rt.pointer_down(close_rect.center(), PointerButton::Right);
        let _ = rt.pointer_up(close_rect.center(), PointerButton::Right);
        assert!(
            rt.drain_window_commands().is_empty(),
            "right-clicking caption button must not emit ShowSystemMenu"
        );

        // 2. 验证 title_bar_overlay(None) 自动继承 48px 高度并以高 Z 序胜出主绑定。
        let mut rt_ov = AppRuntime::new(
            OverlayTitleBarApp { with_overlay: true },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt_ov.frame(0.016);
        assert_eq!(
            rt_ov.active_title_bar_height(),
            unbound_widgets::TITLE_BAR_FUSED_HEIGHT
        );
        assert_ne!(
            rt_ov.primary_title_bar_buttons(),
            Some((
                unbound_widgets::TITLE_BAR_MINIMIZE_ID,
                unbound_widgets::TITLE_BAR_MAXIMIZE_ID,
                unbound_widgets::TITLE_BAR_CLOSE_ID,
            )),
            "overlay title bar must supersede base title bar as primary binding"
        );
    }

    #[test]
    fn title_bar_center_in_window_stays_centered_and_passes_through_drag() {
        struct CenterInWindowApp;

        impl Application for CenterInWindowApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::default()
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.column(ui_key!("center_win_root"), |col| {
                    col.title_bar_custom(
                        unbound_widgets::TitleBarDesc::new("Win")
                            .height_preset(unbound_widgets::TitleBarHeight::Tall),
                        TitleBarSlots::default()
                            .left(|left| {
                                // 故意放入远宽于右侧的占位按钮，模拟非对称多标签条。
                                let mut wide_desc = RawNodeDesc::container()
                                    .width(Dim::px(320.0))
                                    .height(Dim::px(28.0));
                                wide_desc.flex_shrink = 0.0;
                                left.container(ui_key!("wide_left_spacer"), wide_desc, |_| {});
                            })
                            .center_in_window(|center| {
                                let mut btn_desc = RawNodeDesc::container()
                                    .width(Dim::px(200.0))
                                    .height(Dim::px(28.0));
                                btn_desc.flex_shrink = 0.0;
                                center.container(ui_key!("centered_search_box"), btn_desc, |c| {
                                    c.button(
                                        ui_key!("centered_search_btn"),
                                        unbound_widgets::ButtonDesc::new(
                                            unbound_math::Rect::ZERO,
                                            "Search",
                                        ),
                                    );
                                });
                            }),
                    );
                });
            }
        }

        let viewport_w = 1200.0;
        let mut rt = AppRuntime::new(CenterInWindowApp, Vec2::new(viewport_w, 600.0));
        let _ = rt.frame(0.016);

        let box_rect = rt
            .widget_rect(ui_key!("centered_search_box"))
            .expect("center_in_window content container must have a laid-out rect");
        assert!(
            (box_rect.center().x - viewport_w * 0.5).abs() < 0.5,
            "center_in_window box center {} must match viewport center {} regardless of asymmetric left slot",
            box_rect.center().x,
            viewport_w * 0.5
        );

        // 外层全宽透明壳不得挂载 shield：点击居中按钮右侧的空白区域必须穿透到 TitleBarChrome 弹出系统菜单。
        let blank_pt = Vec2::new(box_rect.max().x + 120.0, box_rect.center().y);
        let _ = rt.pointer_move(blank_pt);
        let _ = rt.pointer_down(blank_pt, PointerButton::Right);
        let _ = rt.pointer_up(blank_pt, PointerButton::Right);
        assert_eq!(
            rt.drain_window_commands(),
            vec![WindowCommand::ShowSystemMenu {
                pos: Some((blank_pt.x, blank_pt.y)),
            }],
            "blank area inside center_in_window full-width overlay must pass through to TitleBarChrome"
        );

        // 紧缩内容容器内部（含交互按钮）仍受 shield 保护，不误弹系统菜单。
        let inner_pt = rt
            .widget_rect(ui_key!("centered_search_btn"))
            .expect("centered_search_btn must have a laid-out rect")
            .center();
        let _ = rt.pointer_move(inner_pt);
        let _ = rt.pointer_down(inner_pt, PointerButton::Right);
        let _ = rt.pointer_up(inner_pt, PointerButton::Right);
        assert!(
            rt.drain_window_commands().is_empty(),
            "clicking inside center_in_window tight content container must not emit ShowSystemMenu"
        );
    }

    #[test]
    fn title_bar_safe_insets_syncs_dynamic_caption_width_and_ltr_rtl_direction() {
        use unbound_abi::Edges;

        struct SafeInsetsApp {
            has_title_bar: bool,
            show_minimize: bool,
            observed_view_caption_w: f32,
            observed_view_insets: Edges,
        }

        impl Application for SafeInsetsApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::default()
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                self.observed_view_caption_w = ui.ctx.caption_buttons_width();
                self.observed_view_insets = ui.ctx.title_bar_safe_insets();
                if self.has_title_bar {
                    ui.title_bar_custom(
                        unbound_widgets::TitleBarDesc::new("Safe Insets")
                            .height_preset(unbound_widgets::TitleBarHeight::Tall)
                            .show_minimize(self.show_minimize),
                        TitleBarSlots::default(),
                    );
                }
            }
        }

        // 1. 无自定义标题栏时安全区与三键宽度均为零。
        let mut rt_none = AppRuntime::new(
            SafeInsetsApp {
                has_title_bar: false,
                show_minimize: true,
                observed_view_caption_w: -1.0,
                observed_view_insets: Edges::all(1.0),
            },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt_none.frame(0.016);
        assert_eq!(rt_none.context().caption_buttons_width(), 0.0);
        assert_eq!(rt_none.context().title_bar_safe_insets(), Edges::ZERO);

        // 2. 标准三键标题栏（LTR）：宽度动态等于 WindowCaptionButtons::total_width()，安全区预留在右侧。
        let expected_3btn_w = unbound_widgets::title_bar::WindowCaptionButtons::new().total_width();
        let mut rt_ltr = AppRuntime::new(
            SafeInsetsApp {
                has_title_bar: true,
                show_minimize: true,
                observed_view_caption_w: 0.0,
                observed_view_insets: Edges::ZERO,
            },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt_ltr.frame(0.016);
        assert_eq!(rt_ltr.active_caption_buttons_width(), expected_3btn_w);
        assert_eq!(rt_ltr.context().caption_buttons_width(), expected_3btn_w);
        assert_eq!(
            rt_ltr.context().title_bar_safe_insets(),
            Edges::ltrb(
                0.0,
                unbound_widgets::TITLE_BAR_FUSED_HEIGHT,
                expected_3btn_w,
                0.0
            )
        );
        // 下一帧 ViewContext 同步收到相同安全区数值。
        rt_ltr.invalidate();
        let _ = rt_ltr.frame(0.016);
        assert_eq!(rt_ltr.app().observed_view_caption_w, expected_3btn_w);
        assert_eq!(
            rt_ltr.app().observed_view_insets,
            Edges::ltrb(
                0.0,
                unbound_widgets::TITLE_BAR_FUSED_HEIGHT,
                expected_3btn_w,
                0.0
            )
        );

        // 3. 隐藏最小化按钮（仅 2 键）且切换至 RTL：宽度动态缩减，安全区自动切至左侧。
        let expected_2btn_w = unbound_widgets::title_bar::WindowCaptionButtons::new()
            .show_minimize(false)
            .total_width();
        let mut rt_rtl = AppRuntime::new(
            SafeInsetsApp {
                has_title_bar: true,
                show_minimize: false,
                observed_view_caption_w: 0.0,
                observed_view_insets: Edges::ZERO,
            },
            Vec2::new(800.0, 600.0),
        );
        rt_rtl
            .context_mut()
            .i18n
            .borrow_mut()
            .set_rtl_override(Some(true));
        let _ = rt_rtl.frame(0.016);
        assert_eq!(rt_rtl.context().caption_buttons_width(), expected_2btn_w);
        assert_eq!(
            rt_rtl.context().title_bar_safe_insets(),
            Edges::ltrb(
                expected_2btn_w,
                unbound_widgets::TITLE_BAR_FUSED_HEIGHT,
                0.0,
                0.0
            )
        );
        rt_rtl.invalidate();
        let _ = rt_rtl.frame(0.016);
        assert_eq!(
            rt_rtl.app().observed_view_insets,
            Edges::ltrb(
                expected_2btn_w,
                unbound_widgets::TITLE_BAR_FUSED_HEIGHT,
                0.0,
                0.0
            )
        );
    }

    #[test]
    fn multiline_text_hard_breaks_long_url_and_alert_dialog_footer_wraps_in_narrow_viewport() {
        const URL_TEXT_KEY: u64 = 0x7E20;
        const DIALOG_KEY: u64 = 0x7E30;
        const SEC_BTN_KEY: u64 = 0x7E31;
        const CANCEL_BTN_KEY: u64 = 0x7E32;
        const CONFIRM_BTN_KEY: u64 = 0x7E33;
        const LONG_URL: &str = "https://example.com/very/long/unbroken/resource/path/that/exceeds/container/width?token=0123456789abcdef0123456789abcdef";

        struct WrapAndDialogApp;

        impl Application for WrapAndDialogApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::default()
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.column(ui_key!("wrap_root"), |col| {
                    let narrow_box = RawNodeDesc::container().column().width(Dim::px(180.0));
                    col.container(ui_key!("narrow_url_box"), narrow_box, |box_ui| {
                        box_ui.text(URL_TEXT_KEY, LONG_URL, TextStyle::sized(14.0));
                    });
                    col.alert_dialog(
                        StandardAlertDialog::new(DIALOG_KEY, "Authorization Required", LONG_URL)
                            .secondary_action(SEC_BTN_KEY, "Inspect Source Details")
                            .cancel_action(CANCEL_BTN_KEY, "Deny Remote Request")
                            .confirm_action(CONFIRM_BTN_KEY, "Allow Once For Session"),
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(WrapAndDialogApp, Vec2::new(300.0, 480.0));
        let _ = rt.frame(0.016);

        // 1. 多行文本节点在 180px 容器内应对长无空格 URL 硬断行，宽度不超容器且高度大于单行。
        let url_rect = rt
            .widget_rect(URL_TEXT_KEY)
            .expect("multiline URL text must be laid out");
        assert!(
            url_rect.width() <= 180.5,
            "multiline text with long URL must not overflow 180px container, got {}",
            url_rect.width()
        );
        assert!(
            url_rect.height() >= 36.0,
            "multiline text with long URL must wrap into at least 2 lines, got height {}",
            url_rect.height()
        );

        // 2. StandardAlertDialog 底部按钮栏应启用 NodeFlags::WRAP，窄视口下按钮折行不挤压。
        let footer_key = mix_key(DIALOG_KEY, 8);
        let footer_node = *rt
            .node_keys
            .get(&footer_key)
            .expect("alert dialog footer node must exist");
        let footer_desc = rt.world.get(footer_node).expect("footer node data").desc;
        assert!(
            footer_desc.has(NodeFlags::WRAP),
            "StandardAlertDialog footer must enable NodeFlags::WRAP"
        );
        let sec_rect = rt.widget_rect(SEC_BTN_KEY).expect("secondary button rect");
        let confirm_rect = rt
            .widget_rect(CONFIRM_BTN_KEY)
            .expect("confirm button rect");
        assert!(
            confirm_rect.origin.y > sec_rect.origin.y + 4.0,
            "long buttons in narrow alert dialog must wrap onto a new row (sec_y={}, confirm_y={})",
            sec_rect.origin.y,
            confirm_rect.origin.y
        );
    }

    #[test]
    fn text_elided_shrinks_and_ellipsizes_while_text_inline_stays_fixed() {
        const ELIDED_KEY: u64 = 0x7E01;
        const CLIP_KEY: u64 = 0x7E02;
        const LONG_LABEL: &str =
            "Super Long Declarative Title Bar Label That Must Ellipsize Cleanly";

        struct OverflowTestApp;

        impl Application for OverflowTestApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::default()
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.column(ui_key!("overflow_root"), |col| {
                    let narrow_row = RawNodeDesc::container()
                        .row()
                        .width(Dim::px(120.0))
                        .height(Dim::px(32.0))
                        .flags(unbound_abi::NodeFlags::CLIP);
                    col.container(ui_key!("row_elided"), narrow_row, |row| {
                        row.text_elided(
                            ELIDED_KEY,
                            LONG_LABEL,
                            TextStyle::sized(13.0),
                            unbound_theme::Token::TEXT_PRIMARY,
                        );
                    });
                    col.container(ui_key!("row_clip"), narrow_row, |row| {
                        row.text_inline(
                            CLIP_KEY,
                            LONG_LABEL,
                            TextStyle::sized(13.0),
                            unbound_theme::Token::TEXT_PRIMARY,
                        );
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(OverflowTestApp, Vec2::new(600.0, 200.0));
        let _ = rt.frame(0.016);

        let elided_node = *rt
            .node_keys
            .get(&ELIDED_KEY)
            .expect("elided text node must be reconciled");
        let clip_node = *rt
            .node_keys
            .get(&CLIP_KEY)
            .expect("clip text node must be reconciled");

        let elided_desc = rt.world.get(elided_node).expect("elided node data").desc;
        let clip_desc = rt.world.get(clip_node).expect("clip node data").desc;
        assert_eq!(elided_desc.flex_shrink, 1.0);
        assert_eq!(elided_desc.min_width, Dim::px(0.0));
        assert_eq!(clip_desc.flex_shrink, 0.0);

        let elided_rect = rt.widget_rect(ELIDED_KEY).expect("elided layout rect");
        let clip_rect = rt.widget_rect(CLIP_KEY).expect("clip layout rect");
        assert!(
            elided_rect.width() <= 120.5,
            "text_elided must shrink within narrow 120px row, got {}",
            elided_rect.width()
        );
        assert!(
            clip_rect.width() > 120.0,
            "text_inline with default Clip must keep intrinsic width > 120px, got {}",
            clip_rect.width()
        );
        assert!(
            elided_rect.width() < clip_rect.width(),
            "elided text width ({}) must be strictly narrower than fixed text width ({})",
            elided_rect.width(),
            clip_rect.width()
        );
    }

    #[test]
    fn title_bar_slot_gap_absorbs_drag_while_blank_area_and_buttons_work() {
        const BTN_A: u64 = 0x7A01;
        const BTN_B: u64 = 0x7A02;

        struct SlotShieldApp {
            clicked: Vec<u64>,
        }

        impl Application for SlotShieldApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Click { node, .. } = event {
                    self.clicked.push(node);
                }
                EventOutcome::default()
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.column(ui_key!("shield_root"), |col| {
                    col.title_bar_custom(
                        unbound_widgets::TitleBarDesc::new("Shield Test"),
                        TitleBarSlots::default().actions(|act| {
                            act.button(
                                BTN_A,
                                unbound_widgets::ButtonDesc::new(unbound_math::Rect::ZERO, "One"),
                            );
                            act.button(
                                BTN_B,
                                unbound_widgets::ButtonDesc::new(unbound_math::Rect::ZERO, "Two"),
                            );
                        }),
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(
            SlotShieldApp {
                clicked: Vec::new(),
            },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt.frame(0.016);

        let rect_a = rt.widget_rect(BTN_A).expect("BTN_A must be laid out");
        let rect_b = rt.widget_rect(BTN_B).expect("BTN_B must be laid out");
        assert!(
            rect_b.origin.x > rect_a.max().x + 2.0,
            "actions buttons must have a gap between them"
        );
        let gap_pt = Vec2::new((rect_a.max().x + rect_b.origin.x) * 0.5, rect_a.center().y);

        // 1. 点击两枚 actions 按钮之间的 8px 缝隙：既不触发 StartDrag 也不触发 ShowSystemMenu。
        let _ = rt.pointer_move(gap_pt);
        let _ = rt.pointer_down(gap_pt, PointerButton::Left);
        let _ = rt.pointer_up(gap_pt, PointerButton::Left);
        assert!(
            rt.drain_window_commands().is_empty(),
            "left-clicking the 8px gap inside actions slot must not emit StartDrag"
        );

        let _ = rt.pointer_move(gap_pt);
        let _ = rt.pointer_down(gap_pt, PointerButton::Right);
        let _ = rt.pointer_up(gap_pt, PointerButton::Right);
        assert!(
            rt.drain_window_commands().is_empty(),
            "right-clicking the 8px gap inside actions slot must not emit ShowSystemMenu"
        );

        // 2. 点击标题栏空白伸缩带：单击触发 StartDrag，双击触发 ToggleMaximize，右键触发 ShowSystemMenu。
        let blank_pt = Vec2::new(260.0, 16.0);
        let _ = rt.pointer_move(blank_pt);
        let _ = rt.pointer_down(blank_pt, PointerButton::Left);
        assert_eq!(
            rt.drain_window_commands(),
            vec![WindowCommand::StartDrag],
            "left-clicking blank title bar area must emit StartDrag"
        );
        let _ = rt.pointer_up(blank_pt, PointerButton::Left);
        let _ = rt.frame(0.05);
        let _ = rt.pointer_down(blank_pt, PointerButton::Left);
        assert_eq!(
            rt.drain_window_commands(),
            vec![WindowCommand::ToggleMaximize],
            "double-clicking blank title bar area must emit ToggleMaximize"
        );
        let _ = rt.pointer_up(blank_pt, PointerButton::Left);

        let _ = rt.pointer_move(blank_pt);
        let _ = rt.pointer_down(blank_pt, PointerButton::Right);
        let _ = rt.pointer_up(blank_pt, PointerButton::Right);
        assert_eq!(
            rt.drain_window_commands(),
            vec![WindowCommand::ShowSystemMenu {
                pos: Some((blank_pt.x, blank_pt.y)),
            }],
            "right-clicking blank title bar area must emit ShowSystemMenu"
        );

        // 3. 点击按钮本身：正常触发 Click 且不发射窗口拖拽命令。
        let btn_pt = rect_a.center();
        let _ = rt.pointer_move(btn_pt);
        let _ = rt.pointer_down(btn_pt, PointerButton::Left);
        let _ = rt.pointer_up(btn_pt, PointerButton::Left);
        assert!(
            rt.drain_window_commands().is_empty(),
            "clicking actions button must not emit window commands"
        );
        assert!(
            rt.app().clicked.contains(&BTN_A),
            "clicking actions button must still deliver AppEvent::Click"
        );
    }

    #[test]
    fn persisted_scroll_area_keeps_offset_across_tab_switch_while_ephemeral_resets() {
        const PERSIST_SCROLL_KEY: u64 = 0x5c20_1101;
        const EPHEMERAL_SCROLL_KEY: u64 = 0x5c20_1102;

        struct TabScrollApp;
        impl Application for TabScrollApp {
            type State = usize;
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                0
            }
            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Custom { id: tab, .. } = event {
                    *state = tab as usize;
                    return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
                if *state == 0 {
                    view.register_scroll_area(unbound_widgets::ScrollableArea::vertical(
                        PERSIST_SCROLL_KEY,
                        Rect::new(0.0, 0.0, 400.0, 300.0),
                        2000.0,
                        unbound_widgets::ScrollPersistence::Persist(
                            unbound_widgets::PersistKey::new("test.tab_a.scroll"),
                        ),
                    ));
                    view.register_scroll_area(unbound_widgets::ScrollableArea::vertical(
                        EPHEMERAL_SCROLL_KEY,
                        Rect::new(0.0, 0.0, 400.0, 300.0),
                        2000.0,
                        unbound_widgets::ScrollPersistence::Ephemeral,
                    ));
                }
            }
        }

        let mut rt = AppRuntime::new(TabScrollApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);
        rt.context_mut()
            .set_scroll_offset(PERSIST_SCROLL_KEY, Vec2::new(0.0, 360.0));
        rt.context_mut()
            .set_scroll_offset(EPHEMERAL_SCROLL_KEY, Vec2::new(0.0, 240.0));
        rt.invalidate();
        let _ = rt.frame(0.0);
        assert!((rt.context().scroll_offset(PERSIST_SCROLL_KEY).y - 360.0).abs() < 0.5);
        assert!((rt.context().scroll_offset(EPHEMERAL_SCROLL_KEY).y - 240.0).abs() < 0.5);

        // 切离标签页 0 -> 1：持久化滚动区必须保留偏移，瞬态滚动区归零。
        let _ = rt.dispatch(AppEvent::Custom {
            id: 1,
            payload: String::new(),
        });
        let _ = rt.frame(0.0);
        assert!(
            (rt.context().scroll_offset(PERSIST_SCROLL_KEY).y - 360.0).abs() < 0.5,
            "persisted scroll area must keep offset when tab is switched away"
        );
        assert!(
            rt.context().scroll_offset(EPHEMERAL_SCROLL_KEY).y.abs() < 0.5,
            "ephemeral scroll area should reset to 0 when unmounted"
        );

        // 切回标签页 1 -> 0：持久化滚动区仍保持原位 360.0。
        let _ = rt.dispatch(AppEvent::Custom {
            id: 0,
            payload: String::new(),
        });
        let _ = rt.frame(0.0);
        assert!(
            (rt.context().scroll_offset(PERSIST_SCROLL_KEY).y - 360.0).abs() < 0.5,
            "persisted scroll area must remain at 360.0 after returning to tab"
        );
    }

    #[test]
    fn declarative_scroll_view_with_persistence_keeps_offset_across_tab_switch() {
        const SCROLL_KEY: u64 = 0x5c20_2201;

        struct DeclTabApp;
        impl Application for DeclTabApp {
            type State = usize;
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                0
            }
            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Custom { id: tab, .. } = event {
                    *state = tab as usize;
                    return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
                if *state == 0 {
                    let desc = RawNodeDesc::container()
                        .width(Dim::px(400.0))
                        .height(Dim::px(240.0));
                    view.scroll_view(
                        SCROLL_KEY,
                        ScrollViewConfig::vertical().layout(desc).persistence(
                            unbound_widgets::ScrollPersistence::persist("decl.tab0.content"),
                        ),
                        |sv| {
                            sv.container(
                                mix_key(SCROLL_KEY, 1),
                                RawNodeDesc::container()
                                    .width(Dim::px(380.0))
                                    .height(Dim::px(1200.0)),
                                |_| {},
                            );
                        },
                    );
                } else {
                    view.container(
                        0x5c20_2299,
                        RawNodeDesc::container()
                            .width(Dim::px(400.0))
                            .height(Dim::px(240.0)),
                        |_| {},
                    );
                }
            }
        }

        let mut rt = AppRuntime::new(DeclTabApp, Vec2::new(480.0, 320.0));
        let _ = rt.frame(0.016);
        rt.context_mut()
            .set_scroll_offset(SCROLL_KEY, Vec2::new(0.0, 300.0));
        rt.invalidate();
        let _ = rt.frame(0.016);
        let before = rt.context().scroll_offset(SCROLL_KEY).y;
        assert!((before - 300.0).abs() < 1.0, "expected ~300, got {before}");

        // 切离到无滚动区的标签页再切回
        let _ = rt.dispatch(AppEvent::Custom {
            id: 1,
            payload: String::new(),
        });
        let _ = rt.frame(0.016);
        let _ = rt.dispatch(AppEvent::Custom {
            id: 0,
            payload: String::new(),
        });
        let _ = rt.frame(0.016);
        let after = rt.context().scroll_offset(SCROLL_KEY).y;
        assert!(
            (after - before).abs() < 1.0,
            "declarative scroll_view_with_persistence must retain offset across tab switch: before={before}, after={after}"
        );
    }

    #[test]
    fn view_error_boundary_rolls_back_clip_scope_and_preserves_siblings() {
        struct BoundaryApp {
            last_ok: bool,
            last_summary: String,
        }
        impl Application for BoundaryApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                let mut captured = String::new();
                let ok = ui.with_error_boundary(
                    0xEB01_0001,
                    |inner| {
                        inner.container(
                            0xEB01_0002,
                            RawNodeDesc::container()
                                .size(100.0, 100.0)
                                .radius(8.0)
                                .flags(NodeFlags::CLIP),
                            |clipped| {
                                clipped.container(
                                    0xEB01_0003,
                                    RawNodeDesc::container()
                                        .size(50.0, 50.0)
                                        .fill(u32::from(unbound_theme::Token::ACCENT.raw())),
                                    |_| {
                                        panic!("boom inside nested clip");
                                    },
                                );
                            },
                        );
                    },
                    |summary, fallback_ui| {
                        captured = summary.to_owned();
                        fallback_ui.container(
                            0xEB01_0004,
                            RawNodeDesc::container()
                                .size(180.0, 60.0)
                                .fill(u32::from(unbound_theme::Token::SURFACE_RAISED.raw())),
                            |_| {},
                        );
                    },
                );
                self.last_ok = ok;
                self.last_summary = captured;

                // 兄弟容器不得被已回滚的裁剪栈或半成品父游标污染。
                ui.container(
                    0xEB01_0005,
                    RawNodeDesc::container()
                        .size(260.0, 90.0)
                        .fill(u32::from(unbound_theme::Token::PRIMARY.raw())),
                    |_| {},
                );
            }
        }

        let mut rt = AppRuntime::new(
            BoundaryApp {
                last_ok: true,
                last_summary: String::new(),
            },
            Vec2::new(640.0, 480.0),
        );
        let _ = rt.frame(0.0);
        assert!(!rt.app().last_ok);
        assert_eq!(rt.app().last_summary, "boom inside nested clip");

        let prims = &rt.scene().primitives;
        assert!(
            !prims
                .iter()
                .any(|p| p.prim_type() == PrimType::RoundedRect && (p.size[0] - 50.0).abs() < 1e-2),
            "rolled-back child primitive must not leak into scene"
        );
        let fallback_prim = prims
            .iter()
            .find(|p| p.prim_type() == PrimType::RoundedRect && (p.size[0] - 180.0).abs() < 1e-2)
            .expect("fallback primitive must be rendered");
        assert_eq!(fallback_prim.clip_idx, CLIP_NONE);

        let sibling_prim = prims
            .iter()
            .find(|p| p.prim_type() == PrimType::RoundedRect && (p.size[0] - 260.0).abs() < 1e-2)
            .expect("sibling primitive must be rendered intact");
        assert_eq!(sibling_prim.clip_idx, CLIP_NONE);
    }

    #[test]
    fn view_error_boundary_passes_through_without_panic() {
        struct HealthyBoundaryApp {
            last_ok: bool,
            fallback_called: bool,
        }
        impl Application for HealthyBoundaryApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                let mut fallback_ran = false;
                let ok = ui.with_error_boundary(
                    0xEB02_0001,
                    |inner| {
                        inner.container(
                            0xEB02_0002,
                            RawNodeDesc::container()
                                .size(210.0, 75.0)
                                .fill(u32::from(unbound_theme::Token::PRIMARY.raw())),
                            |_| {},
                        );
                    },
                    |_, _| {
                        fallback_ran = true;
                    },
                );
                self.last_ok = ok;
                self.fallback_called = fallback_ran;
            }
        }

        let mut rt = AppRuntime::new(
            HealthyBoundaryApp {
                last_ok: false,
                fallback_called: true,
            },
            Vec2::new(640.0, 480.0),
        );
        let _ = rt.frame(0.0);
        assert!(rt.app().last_ok);
        assert!(!rt.app().fallback_called);
        assert!(rt.scene().primitives.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect && (p.size[0] - 210.0).abs() < 1e-2
        }));
    }

    #[test]
    fn clear_deferred_gpu_queues_drops_staged_atlas_external_bc7_and_tile_ops() {
        struct TextAndIconApp;
        impl Application for TextAndIconApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.text_primary(0x7001, "Deferred Queue Test", 16.0, 400);
                ui.shell_icon(
                    0x7002,
                    unbound_widgets::ShellIconDesc::new(unbound_icons::FluentIcon::Folder)
                        .size(20.0),
                );
            }
        }

        let mut rt = AppRuntime::new(TextAndIconApp, Vec2::new(400.0, 200.0));
        let _ext = rt
            .asset_hub_mut()
            .upload_external_rgba8(2, 2, true, vec![0xAAu8; 16]);
        rt.asset_hub_mut().set_tile_atlas_gpu_backed(true);
        let cell_bytes = rt.asset_hub().tile_atlas().layout().cell_byte_len();
        let _tile = rt
            .asset_hub_mut()
            .tile_atlas_mut()
            .upload_tile(vec![0x55u8; cell_bytes])
            .expect("upload tile into asset hub");

        // 通过无 GPU 消费方的逻辑帧推进，将 atlas / external / tile ops 暂存至 deferred 队列。
        let _ = rt.step_logic_frame(0.0);
        rt.deferred_bc7_ops.push(Bc7GpuOp::DestroyAtlasPage {
            page_id: unbound_asset::AtlasPageId(0),
        });

        assert!(
            !rt.deferred_atlas_uploads.is_empty(),
            "expected staged atlas uploads before clear"
        );
        assert!(
            !rt.deferred_external_texture_ops.is_empty(),
            "expected staged external texture ops before clear"
        );
        assert!(
            !rt.deferred_bc7_ops.is_empty(),
            "expected staged bc7 ops before clear"
        );
        assert!(
            !rt.deferred_tile_atlas_ops.is_empty(),
            "expected staged tile atlas ops before clear"
        );

        rt.clear_deferred_gpu_queues();
        assert!(rt.deferred_atlas_uploads.is_empty());
        assert!(rt.deferred_external_texture_ops.is_empty());
        assert!(rt.deferred_bc7_ops.is_empty());
        assert!(rt.deferred_tile_atlas_ops.is_empty());

        // 重复调用保持幂等，且后续渲染帧不得再吐出旧设备残留队列项。
        rt.clear_deferred_gpu_queues();
        let report = rt.frame(0.0);
        assert!(report.atlas_uploads.is_empty());
        assert!(report.external_texture_ops.is_empty());
        assert!(report.bc7_ops.is_empty());
        assert!(report.tile_atlas_ops.is_empty());
    }

    #[test]
    fn requeue_atlas_uploads_restores_batch_for_next_collect() {
        struct EmptyApp;
        impl Application for EmptyApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::default()
            }
            fn view(&mut self, _state: &Self::State, _view: &mut ViewBuilder<'_>) {}
        }

        let mut rt = AppRuntime::new(EmptyApp, Vec2::new(320.0, 200.0));
        let upload = AtlasUpload {
            kind: unbound_gpu::atlas::AtlasKind::R8,
            layer: 0,
            x: 4,
            y: 8,
            width: 2,
            height: 2,
            data: vec![0xFF; 4],
        };
        rt.requeue_atlas_uploads(vec![upload]);
        let drained = rt.frame(0.0);
        assert_eq!(drained.atlas_uploads.len(), 1);
        assert_eq!(drained.atlas_uploads[0].x, 4);
        assert_eq!(drained.atlas_uploads[0].y, 8);
        let next = rt.frame(0.0);
        assert!(next.atlas_uploads.is_empty());
    }

    #[test]
    fn full_rebuild_and_clear_icon_atlas_regenerates_glyph_and_icon_uploads() {
        struct RecoverySceneApp;
        impl Application for RecoverySceneApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.text_primary(0x7101, "GPU DeviceLost Recovery", 16.0, 400);
                ui.shell_icon(
                    0x7102,
                    unbound_widgets::ShellIconDesc::new(unbound_icons::FluentIcon::Folder)
                        .size(20.0),
                );
            }
        }

        let mut rt = AppRuntime::new(RecoverySceneApp, Vec2::new(480.0, 240.0));

        // 首帧应同时光栅化字形与图标并产出非空图集上传。
        let first = rt.frame(0.0);
        assert!(
            !first.atlas_uploads.is_empty(),
            "initial frame must produce glyph/icon atlas uploads"
        );
        let first_glyphs = rt.glyph_cache.resident_glyphs();
        let first_icon_stats = rt.icon_atlas_stats();
        let first_icon_entries = first_icon_stats.r8_entries + first_icon_stats.rgba8_entries;
        assert!(
            first_glyphs > 0,
            "expected resident glyphs after first frame"
        );
        assert!(
            first_icon_entries > 0,
            "expected resident icons after first frame"
        );
        assert!(first_icon_stats.rasterizations > 0);

        // 稳态重绘命中 CPU 缓存，不再产出新的图集上传。
        rt.invalidate();
        let steady = rt.frame(0.0);
        assert!(
            steady.atlas_uploads.is_empty(),
            "steady frame should hit CPU glyph/icon caches without re-uploading"
        );
        assert_eq!(
            rt.icon_atlas_stats().rasterizations,
            first_icon_stats.rasterizations
        );

        // 模拟设备丢失恢复：清空图标图集并请求全量重建（同步清空字形缓存）。
        rt.clear_icon_atlas();
        rt.request_full_rebuild();
        assert_eq!(rt.glyph_cache.resident_glyphs(), 0);
        assert_eq!(rt.icon_atlas_stats().r8_entries, 0);
        assert_eq!(rt.icon_atlas_stats().rgba8_entries, 0);
        assert!(rt.needs_full_rebuild());

        // 恢复后首帧必须重新光栅化并完整产出全部字形与图标上传。
        let recovered = rt.frame(0.0);
        assert!(
            !recovered.atlas_uploads.is_empty(),
            "frame after full rebuild + clear_icon_atlas must regenerate atlas uploads"
        );
        assert_eq!(recovered.atlas_uploads.len(), first.atlas_uploads.len());
        assert_eq!(rt.glyph_cache.resident_glyphs(), first_glyphs);
        let recovered_icon_stats = rt.icon_atlas_stats();
        assert_eq!(
            recovered_icon_stats.r8_entries + recovered_icon_stats.rgba8_entries,
            first_icon_entries
        );
        assert!(
            recovered_icon_stats.rasterizations > first_icon_stats.rasterizations,
            "icon atlas must re-rasterize icons after clear_icon_atlas"
        );

        // 恢复完成后再次稳态重绘不再重复上传。
        rt.invalidate();
        let after_recovery = rt.frame(0.0);
        assert!(after_recovery.atlas_uploads.is_empty());
    }

    #[test]
    fn view_builder_exposes_shared_icon_atlas_without_layer_overlap() {
        use unbound_gpu::AtlasKind;
        use unbound_icons::{
            FluentIcon, ICON_R8_BASE_LAYER, ICON_RGBA8_BASE_LAYER, IconRenderOptions, IconSource,
        };

        struct MixedIconApp;
        impl Application for MixedIconApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                // 路径 A：宿主通过 `ViewBuilder::icon_atlas_mut()` 直接向共享图集光栅化图标。
                let mut prims = Vec::new();
                let mut payloads = Vec::new();
                let mut icon_ctx =
                    unbound_widgets::IconEmitContext::new(view.icon_atlas_mut(), 1.0);
                icon_ctx.emit_icon(
                    &IconSource::fluent(FluentIcon::Home),
                    Rect::new(0.0, 0.0, 20.0, 20.0),
                    IconRenderOptions::new(unbound_theme::Token::TEXT_PRIMARY),
                    &mut prims,
                    &mut payloads,
                );
                icon_ctx.emit_icon(
                    &IconSource::fluent_filled(FluentIcon::Settings),
                    Rect::new(24.0, 0.0, 20.0, 20.0),
                    IconRenderOptions::new(unbound_theme::Token::TEXT_PRIMARY),
                    &mut prims,
                    &mut payloads,
                );

                // 路径 B：标准声明式控件在同一帧经 `AppRuntime::icon_atlas` 光栅化图标。
                view.shell_icon(
                    101,
                    unbound_widgets::ShellIconDesc::new(FluentIcon::Search).size(20.0),
                );
                view.shell_icon(
                    102,
                    unbound_widgets::ShellIconDesc::new(FluentIcon::Folder).size(20.0),
                );
            }
        }

        let mut rt = AppRuntime::new(MixedIconApp, Vec2::new(320.0, 200.0));
        let report = rt.frame(0.0);
        let icon_uploads: Vec<&AtlasUpload> = report
            .atlas_uploads
            .iter()
            .filter(|u| match u.kind {
                AtlasKind::R8 => u.layer >= ICON_R8_BASE_LAYER,
                AtlasKind::Rgba8 => u.layer >= ICON_RGBA8_BASE_LAYER,
            })
            .collect();
        assert!(
            icon_uploads.len() >= 4,
            "expected at least 4 icon uploads from shared atlas, got {}",
            icon_uploads.len()
        );
        for i in 0..icon_uploads.len() {
            for j in (i + 1)..icon_uploads.len() {
                let a = icon_uploads[i];
                let b = icon_uploads[j];
                if a.kind == b.kind && a.layer == b.layer {
                    let overlap_x = a.x < b.x + b.width && b.x < a.x + a.width;
                    let overlap_y = a.y < b.y + b.height && b.y < a.y + a.height;
                    assert!(
                        !(overlap_x && overlap_y),
                        "shared icon atlas uploads must never overlap: {a:?} vs {b:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn deferred_request_focus_in_reduce_applies_after_next_layout_frame() {
        const TRIGGER_KEY: u64 = 0x7201_0001;
        const DEFERRED_TARGET_KEY: u64 = 0x7201_0002;

        struct DeferredFocusApp;
        impl Application for DeferredFocusApp {
            type State = bool;
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                false
            }
            fn reduce(
                &mut self,
                mounted: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if matches!(
                    event,
                    AppEvent::Key {
                        key: AppKey::Enter,
                        pressed: true,
                        ..
                    }
                ) {
                    *mounted = true;
                    ctx.request_focus = Some((DEFERRED_TARGET_KEY, FocusCause::Programmatic));
                    return EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, mounted: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.button(
                    TRIGGER_KEY,
                    ButtonDesc::new(Rect::new(20.0, 20.0, 120.0, 36.0), "Open"),
                );
                if *mounted {
                    ui.button(
                        DEFERRED_TARGET_KEY,
                        ButtonDesc::new(Rect::new(20.0, 72.0, 140.0, 36.0), "Target"),
                    );
                }
            }
        }

        let mut rt = AppRuntime::new(DeferredFocusApp, Vec2::new(400.0, 240.0));
        let _ = rt.frame(0.0);
        assert_eq!(rt.context().focused_raw(), None);

        // 事件归约期间目标节点尚未挂载，焦点请求暂存而不被丢弃。
        let _ = rt.key(AppKey::Enter, true, Modifiers::default());
        assert!(rt.pending_focus_request.is_some());
        assert_eq!(rt.context().focused_raw(), None);

        // 下一帧布局渲染挂载目标节点后，延迟聚焦请求自动生效并同步到 `ctx.focused_raw()`。
        let _ = rt.frame(1.0 / 60.0);
        assert!(rt.pending_focus_request.is_none());
        assert_eq!(
            rt.focus().focused(),
            Some(FocusId::new(DEFERRED_TARGET_KEY))
        );
        assert_eq!(rt.context().focused_raw(), Some(DEFERRED_TARGET_KEY));
    }

    #[test]
    fn canvas_layer_with_z_and_sub_portal_container_z_index_preserve_stacking() {
        const FLOATING_KEY: u64 = 0xAA01_0001;
        const DRAW_LIST_KEY: u64 = 0xAA01_0002;
        const CHILD_LIST_KEY: u64 = 0xAA01_0003;

        struct StackingApp;
        impl Application for StackingApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let tile = CanvasTileDraw::bindless_slot(
                    1,
                    Rect::new(0.0, 0.0, 200.0, 200.0),
                    [0.0, 0.0, 1.0, 1.0],
                );
                ui.canvas_tile_layer_desc(CanvasTileLayerDesc::new(vec![tile]).with_z(12));

                let list_desc = Draw2dListDesc::new(vec![Draw2dCommand::rect(
                    Rect::new(0.0, 0.0, 40.0, 40.0),
                    unbound_theme::Token::ACCENT,
                )])
                .with_z(25);
                ui.canvas_draw_list_desc(
                    DRAW_LIST_KEY,
                    RawNodeDesc::container().size(40.0, 40.0),
                    list_desc,
                );

                let floating_desc = RawNodeDesc::container()
                    .column()
                    .absolute()
                    .bounds(10.0, 10.0, 120.0, 80.0)
                    .z_index(unbound_abi::LayerDepth::tier(LayerTier::Flow, 200))
                    .fill_token(u32::from(unbound_theme::Token::SURFACE_RAISED.raw()));
                ui.container(FLOATING_KEY, floating_desc, |panel| {
                    let child_list = Draw2dListDesc::new(vec![Draw2dCommand::rect(
                        Rect::new(0.0, 0.0, 20.0, 20.0),
                        unbound_theme::Token::TEXT_PRIMARY,
                    )])
                    .with_z(15);
                    panel.canvas_draw_list_desc(
                        CHILD_LIST_KEY,
                        RawNodeDesc::container().size(20.0, 20.0),
                        child_list,
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(StackingApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        let tile_z = rt
            .scene()
            .primitives
            .iter()
            .find(|p| p.prim_type() == unbound_gpu::PrimType::Image)
            .map(|p| p.depth_u16())
            .expect("canvas tile primitive");
        assert_eq!(tile_z, 12);

        let low_list_z = rt
            .scene()
            .primitives
            .iter()
            .find(|p| p.fill_token_or_uv == u32::from(unbound_theme::Token::ACCENT.raw()))
            .map(|p| p.depth_u16())
            .expect("explicit-z draw list primitive");
        assert_eq!(low_list_z, 25);

        let floating_box_z = rt
            .scene()
            .primitives
            .iter()
            .find(|p| p.fill_token_or_uv == u32::from(unbound_theme::Token::SURFACE_RAISED.raw()))
            .map(|p| p.depth_u16())
            .expect("elevated floating container BoxSurface");
        assert!(
            floating_box_z >= 200 && i32::from(floating_box_z) < PORTAL_Z_BASE,
            "sub-portal z_index=200 should elevate BoxSurface above low-z layers without crossing PORTAL_Z_BASE, got {floating_box_z}"
        );
        assert!(floating_box_z > tile_z);
        assert!(floating_box_z > low_list_z);

        let child_list_z = rt
            .scene()
            .primitives
            .iter()
            .find(|p| p.fill_token_or_uv == u32::from(unbound_theme::Token::TEXT_PRIMARY.raw()))
            .map(|p| p.depth_u16())
            .expect("child draw list inside elevated container");
        assert_eq!(child_list_z, 15);
    }

    #[test]
    fn sub_portal_z_index_preserves_monotonic_hit_order_at_same_depth() {
        // 故意给低 z_index 节点分配更大的 64 位 key，验证命中完全由显式 z_index 决定而非哈希大小。
        const ROOT_KEY: u64 = 0xAA01_1000;
        const CARD_KEY: u64 = 0xAA01_1001;
        const BASE_KEY: u64 = u64::MAX - 10;
        const MOVE_KEY: u64 = u64::MAX - 20;
        const CANVAS_KEY: u64 = u64::MAX - 30;
        const EDGE_KEY: u64 = 100;
        const CORNER_KEY: u64 = 10;
        const MAX_SUB_KEY: u64 = 20;

        struct SubPortalHitApp;
        impl Application for SubPortalHitApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    ROOT_KEY,
                    RawNodeDesc::container().size(400.0, 300.0),
                    |root| {
                        root.container(
                            CARD_KEY,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(20.0, 20.0, 160.0, 120.0),
                            |card| {
                                card.container(
                                    BASE_KEY,
                                    RawNodeDesc::container()
                                        .absolute()
                                        .bounds(0.0, 0.0, 160.0, 120.0)
                                        .flags(NodeFlags::INTERACTIVE)
                                        .cursor_icon(unbound_abi::NodeCursorIcon::Default),
                                    |_| {},
                                );
                                card.container(
                                    MOVE_KEY,
                                    RawNodeDesc::container()
                                        .absolute()
                                        .bounds(0.0, 0.0, 160.0, 120.0)
                                        .z_index(unbound_abi::LayerDepth::local(1))
                                        .flags(NodeFlags::INTERACTIVE)
                                        .cursor_icon(unbound_abi::NodeCursorIcon::Move),
                                    |_| {},
                                );
                                card.container(
                                    CANVAS_KEY,
                                    RawNodeDesc::container()
                                        .absolute()
                                        .bounds(0.0, 0.0, 160.0, 120.0)
                                        .z_index(unbound_abi::LayerDepth::local(2))
                                        .flags(NodeFlags::INTERACTIVE)
                                        .cursor_icon(unbound_abi::NodeCursorIcon::Grab),
                                    |_| {},
                                );
                                card.container(
                                    EDGE_KEY,
                                    RawNodeDesc::container()
                                        .absolute()
                                        .bounds(0.0, 0.0, 160.0, 120.0)
                                        .z_index(unbound_abi::LayerDepth::local(40))
                                        .flags(NodeFlags::INTERACTIVE)
                                        .cursor_icon(unbound_abi::NodeCursorIcon::EwResize),
                                    |_| {},
                                );
                                card.container(
                                    CORNER_KEY,
                                    RawNodeDesc::container()
                                        .absolute()
                                        .bounds(0.0, 0.0, 160.0, 120.0)
                                        .z_index(unbound_abi::LayerDepth::local(45))
                                        .flags(NodeFlags::INTERACTIVE)
                                        .cursor_icon(unbound_abi::NodeCursorIcon::NwseResize),
                                    |_| {},
                                );
                                // 非重叠区域测试 sub-portal 上限钳制（不超过 LayerTier::FLOW_MAX）。
                                card.container(
                                    MAX_SUB_KEY,
                                    RawNodeDesc::container()
                                        .absolute()
                                        .bounds(200.0, 0.0, 40.0, 40.0)
                                        .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(LayerTier::FLOW_MAX)))
                                        .flags(NodeFlags::INTERACTIVE),
                                    |_| {},
                                );
                            },
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(SubPortalHitApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        let z_of = |key: u64| -> u32 {
            rt.router()
                .regions()
                .iter()
                .find(|r| r.node == key)
                .map(|r| r.z)
                .expect("expected HitRegion for key")
        };

        let z_base = z_of(BASE_KEY);
        let z_move = z_of(MOVE_KEY);
        let z_canvas = z_of(CANVAS_KEY);
        let z_edge = z_of(EDGE_KEY);
        let z_corner = z_of(CORNER_KEY);
        let z_max_sub = z_of(MAX_SUB_KEY);

        assert!(
            z_base < z_move && z_move < z_canvas && z_canvas < z_edge && z_edge < z_corner,
            "expected strictly monotonic hit z: base={z_base}, move={z_move}, canvas={z_canvas}, edge={z_edge}, corner={z_corner}"
        );
        assert!(
            z_corner < PORTAL_Z_BASE as u32 && z_max_sub <= u32::from(LayerTier::FLOW_MAX),
            "sub-portal hit z must stay within LayerTier::Flow: corner={z_corner}, max_sub={z_max_sub}"
        );

        let pt = Vec2::new(60.0, 60.0);
        let picked = rt.router().pick(pt).expect("top hit region");
        assert_eq!(picked.node, CORNER_KEY);
        assert_eq!(picked.cursor, Some(CursorKind::ResizeNorthWestSouthEast));
    }

    #[test]
    fn sub_portal_z_index_non_interactive_container_caps_surface_and_barrier_below_child_controls()
    {
        const ROOT_KEY: u64 = 0xAA01_2000;
        const WRAP_KEY: u64 = 0xAA01_2001;
        const PANEL_KEY: u64 = 0xAA01_2002;
        const CHILD_BTN_KEY: u64 = 0xAA01_2003;

        struct SubPortalBarrierApp;
        impl Application for SubPortalBarrierApp {
            type State = Vec<u64>;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                Vec::new()
            }
            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Click { node, .. } = event {
                    state.push(node);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    ROOT_KEY,
                    RawNodeDesc::container().size(400.0, 300.0),
                    |root| {
                        root.container(
                            WRAP_KEY,
                            RawNodeDesc::container().size(400.0, 300.0),
                            |wrap| {
                                // 非交互容器设置高 sub-portal z_index(600)（未封顶时会达到 80+12+600=692，
                                // 深层嵌套甚至会达到 716 > 703），其 BoxSurface 与阻断屏障均应封顶于 680，
                                // 严格高于基础媒体/内容层 500 且严格低于前景交互控件带 700..=720。
                                wrap.container(
                                    PANEL_KEY,
                                    RawNodeDesc::container()
                                        .column()
                                        .absolute()
                                        .bounds(20.0, 20.0, 220.0, 120.0)
                                        .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(600)))
                                        .fill_token(u32::from(
                                            unbound_theme::Token::SURFACE_RAISED.raw(),
                                        )),
                                    |panel| {
                                        panel.button(
                                            CHILD_BTN_KEY,
                                            ButtonDesc::new(
                                                Rect::new(0.0, 0.0, 140.0, 36.0),
                                                "Action",
                                            ),
                                        );
                                    },
                                );
                            },
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(SubPortalBarrierApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        let panel_surface_z = rt
            .scene()
            .primitives
            .iter()
            .find(|p| p.fill_token_or_uv == u32::from(unbound_theme::Token::SURFACE_RAISED.raw()))
            .map(|p| p.depth_u16())
            .expect("panel BoxSurface primitive");
        let panel_barrier_z = rt
            .router()
            .regions()
            .iter()
            .find(|r| r.node == PANEL_KEY)
            .map(|r| r.z)
            .expect("panel barrier HitRegion");
        let (button_z, button_bounds) = rt
            .router()
            .regions()
            .iter()
            .find(|r| r.node == CHILD_BTN_KEY)
            .map(|r| (r.z, r.bounds))
            .expect("child button HitRegion");

        assert!(
            panel_surface_z > 500
                && panel_surface_z <= 680
                && u32::from(panel_surface_z) < button_z,
            "non-interactive container BoxSurface depth must satisfy 500 < surface_z <= 680 < child_z ({button_z}), got {panel_surface_z}"
        );
        assert!(
            panel_barrier_z > 500 && panel_barrier_z <= 680 && panel_barrier_z < button_z,
            "non-interactive container barrier hit z must satisfy 500 < barrier_z <= 680 < child_z ({button_z}), got {panel_barrier_z}"
        );

        let center = button_bounds.center();
        let picked = rt.router().pick(center).expect("hit at child button");
        assert_eq!(picked.node, CHILD_BTN_KEY);

        let _ = rt.pointer_move(center);
        let _ = rt.pointer_down(center, unbound_input::PointerButton::Left);
        let _ = rt.pointer_up(center, unbound_input::PointerButton::Left);
        assert_eq!(rt.state().first().copied(), Some(CHILD_BTN_KEY));
    }

    #[test]
    fn batched_non_overlapping_flyout_rebases_box_surface_hit_barrier_and_outline_z() {
        const FIRST_FLYOUT_KEY: u64 = 0x1588_0001;
        const SECOND_FLYOUT_KEY: u64 = 0x1588_0002;
        const SECOND_PANEL_KEY: u64 = 0x1588_0003;
        const SECOND_BTN_KEY: u64 = 0x1588_0004;

        struct BatchedFlyoutBarrierApp;
        impl Application for BatchedFlyoutBarrierApp {
            type State = Vec<u64>;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                Vec::new()
            }

            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Click { node, .. } = event {
                    state.push(node);
                }
                EventOutcome::default()
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                // 两个非重叠自由定位 Flyout：第二个 Flyout 构建期分配 initial_z=11000，
                // 合批后与第一个共享 batched_z=10000。
                let first_desc = FlyoutDesc::floating(Vec2::new(40.0, 40.0), 200.0)
                    .with_sizing(FlyoutSizing::fixed_width_auto_height(200.0, 80.0))
                    .with_padding(FlyoutPadding::Compact);
                ui.flyout(FIRST_FLYOUT_KEY, first_desc, |slots| {
                    slots.body(|body| {
                        body.container(
                            0x1588_1001,
                            RawNodeDesc::container().size(160.0, 40.0),
                            |_| {},
                        );
                    });
                });

                let second_desc = FlyoutDesc::floating(Vec2::new(420.0, 40.0), 260.0)
                    .with_sizing(FlyoutSizing::fixed_width_auto_height(260.0, 120.0))
                    .with_padding(FlyoutPadding::Compact);
                ui.flyout(SECOND_FLYOUT_KEY, second_desc, |slots| {
                    slots.body(|body| {
                        // 带填充背景与外框的非交互容器：构建期预烘焙 BoxSurface、InteractiveHit 屏障与 BoxOutline。
                        body.container(
                            SECOND_PANEL_KEY,
                            RawNodeDesc::container()
                                .column()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(80.0))
                                .fill_token(u32::from(unbound_theme::Token::SURFACE_RAISED.raw()))
                                .outline(u32::from(unbound_theme::Token::ACCENT.raw()), 2.0)
                                .outline_offset(1.0),
                            |panel| {
                                panel.button(
                                    SECOND_BTN_KEY,
                                    ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 36.0), "Click Me"),
                                );
                            },
                        );
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(BatchedFlyoutBarrierApp, Vec2::new(1000.0, 600.0));
        let _ = rt.frame(0.016);

        let panel_barrier_z = rt
            .router()
            .regions()
            .iter()
            .find(|r| r.node == SECOND_PANEL_KEY)
            .map(|r| r.z)
            .expect("second flyout container barrier HitRegion");
        let (button_z, button_bounds) = rt
            .router()
            .regions()
            .iter()
            .find(|r| r.node == SECOND_BTN_KEY)
            .map(|r| (r.z, r.bounds))
            .expect("second flyout child button HitRegion");

        assert!(
            (u32::from(unbound_abi::LayerTier::TRANSIENT_POPUP_BASE)
                ..=u32::from(unbound_abi::LayerTier::TRANSIENT_POPUP_MAX))
                .contains(&panel_barrier_z),
            "batched flyout container barrier z must stay within TransientPopup tier, got {panel_barrier_z}"
        );
        assert!(
            panel_barrier_z < button_z,
            "batched flyout container barrier z ({panel_barrier_z}) must stay strictly below child button z ({button_z})"
        );

        let panel_surface_z = rt
            .scene()
            .primitives
            .iter()
            .find(|p| p.fill_token_or_uv == u32::from(unbound_theme::Token::SURFACE_RAISED.raw()))
            .map(|p| p.depth_u16())
            .expect("second flyout container BoxSurface primitive");
        assert!(
            (unbound_abi::LayerTier::TRANSIENT_POPUP_BASE
                ..=unbound_abi::LayerTier::TRANSIENT_POPUP_MAX)
                .contains(&panel_surface_z)
                && u32::from(panel_surface_z) < button_z,
            "batched flyout BoxSurface z ({panel_surface_z}) must stay within TransientPopup tier and below child button z ({button_z})"
        );

        let panel_outline_z = rt
            .scene()
            .primitives
            .iter()
            .find(|p| {
                p.prim_type() == unbound_gpu::PrimType::Stroke
                    && p.border_token_or_tex == u32::from(unbound_theme::Token::ACCENT.raw())
            })
            .map(|p| p.depth_u16())
            .expect("second flyout container BoxOutline primitive");
        assert!(
            (unbound_abi::LayerTier::TRANSIENT_POPUP_BASE
                ..=unbound_abi::LayerTier::TRANSIENT_POPUP_MAX)
                .contains(&panel_outline_z),
            "batched flyout BoxOutline z must stay within TransientPopup tier, got {panel_outline_z}"
        );

        let center = button_bounds.center();
        let picked = rt
            .router()
            .pick(center)
            .expect("hit at batched flyout button");
        assert_eq!(picked.node, SECOND_BTN_KEY);

        let _ = rt.pointer_move(center);
        let _ = rt.pointer_down(center, unbound_input::PointerButton::Left);
        let _ = rt.pointer_up(center, unbound_input::PointerButton::Left);
        assert_eq!(rt.state().first().copied(), Some(SECOND_BTN_KEY));
    }

    #[test]
    fn floating_acrylic_z_base_preserves_child_button_z_order_non_portal_hit_and_zero_overflows() {
        const ISLAND_KEY: u64 = 0x1222_0001;
        const ISLAND_BTN_KEY: u64 = 0x1222_0002;
        const ISLAND_TEXT_KEY: u64 = 0x1222_0003;
        const OVERFLOW_BD_KEY: u64 = 0x1222_0004;

        struct FloatingAcrylicBaseApp {
            inject_overflow_backdrop: bool,
        }

        impl Application for FloatingAcrylicBaseApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let desc = FloatingSurfaceDesc::column(Vec2::new(24.0, 24.0))
                    .with_width(crate::flyout::FlyoutExtent::Fixed(280.0))
                    .with_height(crate::flyout::FlyoutExtent::Fixed(120.0))
                    .with_gap(8.0);
                let _ = ui.floating_surface(ISLAND_KEY, desc, |island| {
                    island.button(
                        ISLAND_BTN_KEY,
                        unbound_widgets::ButtonDesc::label("Floating Action")
                            .variant(unbound_widgets::ButtonVariant::Primary),
                    );
                    island.text_primary(ISLAND_TEXT_KEY, "Island Caption", 14.0, 500);
                    if self.inject_overflow_backdrop {
                        let req = unbound_widgets::SurfaceChrome::overlay(
                            Rect::new(24.0, 24.0, 120.0, 48.0),
                            unbound_abi::LayerTier::GLOBAL_ISLAND_MAX + 500,
                        )
                        .with_node(OVERFLOW_BD_KEY)
                        .resolve(
                            unbound_widgets::SurfaceContext::default().with_supports_backdrop(true),
                        )
                        .backdrop
                        .expect("valid backdrop");
                        island.request_backdrop(req);
                    }
                });
            }
        }

        let mut rt = AppRuntime::new(
            FloatingAcrylicBaseApp {
                inject_overflow_backdrop: false,
            },
            Vec2::new(640.0, 420.0),
        );
        rt.set_theme(ThemeKind::Dark);
        rt.frame(1.0 / 60.0);

        // 1. FloatingSurface 背板落入 LayerTier::GLOBAL_ISLAND_BASE (1_000)，子控件层级保持在 WindowOverlay 带内。
        let island_bd = rt
            .scene()
            .backdrops
            .iter()
            .find(|b| b.node == ISLAND_KEY)
            .expect("floating surface must emit backdrop");
        assert_eq!(island_bd.z, unbound_abi::LayerTier::GLOBAL_ISLAND_BASE);

        let btn_span = rt
            .scene()
            .node_spans
            .get(&ISLAND_BTN_KEY)
            .copied()
            .expect("floating surface button must emit primitive span");
        let btn_prims = &rt.scene().primitives[btn_span.0 as usize..btn_span.1 as usize];
        let bg_max_z = btn_prims
            .iter()
            .filter(|p| p.prim_type() != unbound_gpu::data::PrimType::Glyph)
            .map(|p| p.depth_u16())
            .max()
            .expect("button must emit background primitives");
        let btn_text_min_z = btn_prims
            .iter()
            .filter(|p| p.prim_type() == unbound_gpu::data::PrimType::Glyph)
            .map(|p| p.depth_u16())
            .min()
            .expect("button must emit glyph primitives");
        let caption_span = rt
            .scene()
            .node_spans
            .get(&ISLAND_TEXT_KEY)
            .copied()
            .expect("floating surface text must emit primitive span");
        let caption_min_z = rt.scene().primitives[caption_span.0 as usize..caption_span.1 as usize]
            .iter()
            .map(|p| p.depth_u16())
            .min()
            .expect("text must emit glyph primitives");
        assert!(
            island_bd.z < bg_max_z
                && bg_max_z > unbound_abi::LayerTier::FLOW_MAX
                && bg_max_z <= btn_text_min_z
                && btn_text_min_z <= caption_min_z
                && caption_min_z <= island_bd.z.saturating_add(63)
                && caption_min_z < unbound_abi::LayerTier::TRANSIENT_POPUP_BASE,
            "floating surface child z hierarchy must stay unflattened: backdrop={}, btn_bg={}, btn_text={}, caption={}",
            island_bd.z,
            bg_max_z,
            btn_text_min_z,
            caption_min_z
        );

        // 2. 合法 FloatingSurface 严禁触发任何 LayerTier 越界诊断，且在 OverlayManager 中登记为非阻断 FloatingChrome。
        assert!(rt.overlays().is_non_blocking_overlay(ISLAND_KEY));
        assert!(!rt.overlays().has_blocking_overlay());
        assert!(
            rt.last_frame_layer_tier_overflows().is_empty(),
            "valid floating surface must emit zero overflows, got {:?}",
            rt.last_frame_layer_tier_overflows()
        );

        // 3. 同一浮岛内经 ViewBuilder::request_backdrop 提交越过 WINDOW_OVERLAY_MAX 的背板时，
        //    必须按 WindowOverlay 上界 (9_999) 钳制并记录越界诊断。
        let mut rt_ov = AppRuntime::new(
            FloatingAcrylicBaseApp {
                inject_overflow_backdrop: true,
            },
            Vec2::new(640.0, 420.0),
        );
        rt_ov.set_theme(ThemeKind::Dark);
        rt_ov.frame(1.0 / 60.0);
        let clamped_bd = rt_ov
            .scene()
            .backdrops
            .iter()
            .find(|b| b.node == OVERFLOW_BD_KEY)
            .expect("request_backdrop must emit backdrop");
        assert_eq!(clamped_bd.z, unbound_abi::LayerTier::GLOBAL_ISLAND_MAX);
        assert!(
            rt_ov.last_frame_layer_tier_overflows().iter().any(|r| {
                r.key == OVERFLOW_BD_KEY
                    && r.band == unbound_abi::LayerTier::GlobalIsland
                    && r.z_base == unbound_abi::LayerTier::GLOBAL_ISLAND_BASE
                    && r.clamped_z == unbound_abi::LayerTier::GLOBAL_ISLAND_MAX
            }),
            "expected WindowOverlay overflow record for request_backdrop, got {:?}",
            rt_ov.last_frame_layer_tier_overflows()
        );
    }

    #[test]
    fn same_depth_equal_z_siblings_hit_later_declared_node_regardless_of_key_hash() {
        const ROOT_KEY: u64 = 0xAA01_2000;
        const FIRST_LARGE_KEY: u64 = u64::MAX - 1;
        const SECOND_SMALL_KEY: u64 = 10;

        struct TieBreakApp;
        impl Application for TieBreakApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    ROOT_KEY,
                    RawNodeDesc::container().size(300.0, 200.0),
                    |root| {
                        root.container(
                            FIRST_LARGE_KEY,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(10.0, 10.0, 100.0, 100.0)
                                .z_index(unbound_abi::LayerDepth::local(40))
                                .flags(NodeFlags::INTERACTIVE)
                                .cursor_icon(unbound_abi::NodeCursorIcon::Move),
                            |_| {},
                        );
                        root.container(
                            SECOND_SMALL_KEY,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(10.0, 10.0, 100.0, 100.0)
                                .z_index(unbound_abi::LayerDepth::local(40))
                                .flags(NodeFlags::INTERACTIVE)
                                .cursor_icon(unbound_abi::NodeCursorIcon::NwseResize),
                            |_| {},
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(TieBreakApp, Vec2::new(300.0, 200.0));
        let _ = rt.frame(0.0);

        let pt = Vec2::new(50.0, 50.0);
        let _ = rt.pointer_move(pt);
        assert_eq!(rt.router().hover(), Some(SECOND_SMALL_KEY));
        assert_eq!(rt.router().cursor(), CursorKind::ResizeNorthWestSouthEast);
        assert_eq!(rt.router().pick(pt).map(|r| r.node), Some(SECOND_SMALL_KEY));
    }

    #[test]
    fn pointer_down_on_non_focusable_card_or_blank_area_blurs_previous_focus() {
        const INPUT_KEY: u64 = 0xAA02_0001;
        const CARD_KEY: u64 = 0xAA02_0002;

        struct FocusBlurApp;
        impl Application for FocusBlurApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let root = RawNodeDesc::container()
                    .column()
                    .size(400.0, 300.0)
                    .gap(12.0);
                ui.container(0xAA02_0000, root, |col| {
                    col.add(
                        INPUT_KEY,
                        unbound_widgets::TextInputDesc::new(Rect::new(0.0, 0.0, 180.0, 32.0)),
                    );
                    let card_desc = RawNodeDesc::container()
                        .size(180.0, 60.0)
                        .fill_token(u32::from(unbound_theme::Token::CARD_BG.raw()));
                    col.container(CARD_KEY, card_desc, |_| {});
                });
            }
        }

        let mut rt = AppRuntime::new(FocusBlurApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        let input_center = rt.widget_rect(INPUT_KEY).expect("input rect").center();
        let _ = rt.pointer_down(input_center, PointerButton::Left);
        let _ = rt.pointer_up(input_center, PointerButton::Left);
        assert_eq!(rt.context().focused_raw(), Some(INPUT_KEY));

        let card_center = rt.widget_rect(CARD_KEY).expect("card rect").center();
        let _ = rt.pointer_down(card_center, PointerButton::Left);
        let _ = rt.pointer_up(card_center, PointerButton::Left);
        assert_eq!(
            rt.context().focused_raw(),
            None,
            "clicking a non-focusable card must blur the previously focused widget"
        );

        let _ = rt.pointer_down(input_center, PointerButton::Left);
        let _ = rt.pointer_up(input_center, PointerButton::Left);
        assert_eq!(rt.context().focused_raw(), Some(INPUT_KEY));

        let _ = rt.pointer_down(Vec2::new(350.0, 260.0), PointerButton::Left);
        let _ = rt.pointer_up(Vec2::new(350.0, 260.0), PointerButton::Left);
        assert_eq!(
            rt.context().focused_raw(),
            None,
            "clicking blank area must blur the previously focused widget"
        );
    }

    #[test]
    fn drawer_left_click_inside_does_not_bubble_to_scrim() {
        const SCRIM_KEY: u64 = 0xAA03_0001;
        const DRAWER_KEY: u64 = 0xAA03_0002;

        struct DrawerApp;
        impl Application for DrawerApp {
            type State = Vec<u64>;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                Vec::new()
            }
            fn reduce(
                &mut self,
                clicked: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Click { node, .. } = event {
                    clicked.push(node);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.drawer_left(SCRIM_KEY, DRAWER_KEY, 260.0, |_| {});
            }
        }

        let mut rt = AppRuntime::new(DrawerApp, Vec2::new(600.0, 400.0));
        let _ = rt.frame(0.0);

        let drawer_node = rt.world.find_key(DRAWER_KEY).expect("drawer node");
        assert!(
            rt.world
                .get(drawer_node)
                .expect("drawer data")
                .desc
                .has(NodeFlags::INTERACTIVE)
        );

        let inside_drawer = Vec2::new(100.0, 200.0);
        let _ = rt.pointer_down(inside_drawer, PointerButton::Left);
        let _ = rt.pointer_up(inside_drawer, PointerButton::Left);

        assert!(
            !rt.state().contains(&SCRIM_KEY),
            "clicking inside drawer_left must not bubble to scrim_key, got {:?}",
            rt.state()
        );
    }

    #[test]
    fn select_popup_outside_click_closes_without_clicking_underlying_button() {
        const SELECT_KEY: u64 = 0xAA04_0001;
        const UNDERLYING_BTN: u64 = 0xAA04_0002;

        struct SelectOutsideApp;
        impl Application for SelectOutsideApp {
            type State = usize;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                0
            }
            fn reduce(
                &mut self,
                clicks: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Click { node, .. } = event
                    && node == UNDERLYING_BTN
                {
                    *clicks += 1;
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let root = RawNodeDesc::container().row().size(500.0, 300.0).gap(40.0);
                ui.container(0xAA04_0000, root, |row| {
                    let mut sel = unbound_widgets::SelectDesc::new(
                        Rect::ZERO,
                        vec!["One".into(), "Two".into()],
                    );
                    sel.initial_selection = Some(0);
                    row.select(SELECT_KEY, sel);
                    row.button(UNDERLYING_BTN, ButtonDesc::label("Underlying"));
                });
            }
        }

        let mut rt = AppRuntime::new(SelectOutsideApp, Vec2::new(500.0, 300.0));
        let _ = rt.frame(0.0);

        let sel_center = rt.widget_rect(SELECT_KEY).expect("select rect").center();
        let _ = rt.pointer_down(sel_center, PointerButton::Left);
        let _ = rt.pointer_up(sel_center, PointerButton::Left);
        let _ = rt.frame(0.0);
        assert!(rt.context().select_is_open(SELECT_KEY));

        let btn_center = rt
            .widget_rect(UNDERLYING_BTN)
            .expect("underlying button rect")
            .center();
        let _ = rt.pointer_down(btn_center, PointerButton::Left);
        let _ = rt.pointer_up(btn_center, PointerButton::Left);

        assert!(
            !rt.context().select_is_open(SELECT_KEY),
            "outside pointer_down should close the open Select popup"
        );
        assert_eq!(
            *rt.state(),
            0,
            "outside click that closes Select popup must be consumed and not click underlying button"
        );
    }

    #[test]
    fn readonly_text_area_and_code_editor_register_in_readonly_set() {
        const RO_AREA: u64 = 0xAA05_0001;
        const RW_AREA: u64 = 0xAA05_0002;
        const RO_CODE: u64 = 0xAA05_0003;
        const RW_CODE: u64 = 0xAA05_0004;

        struct TextRegApp;
        impl Application for TextRegApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let ro_area = unbound_widgets::TextInputDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0))
                    .read_only(true);
                ui.add(RO_AREA, ro_area);

                let rw_area = unbound_widgets::TextInputDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0));
                ui.add(RW_AREA, rw_area);

                let mut ro_code =
                    unbound_widgets::CodeEditorDesc::new(Rect::new(0.0, 0.0, 120.0, 60.0), 1, 0);
                ro_code.read_only = true;
                ui.add(RO_CODE, ro_code);

                let rw_code =
                    unbound_widgets::CodeEditorDesc::new(Rect::new(0.0, 0.0, 120.0, 60.0), 1, 0);
                ui.add(RW_CODE, rw_code);
            }
        }

        let mut rt = AppRuntime::new(TextRegApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        let ro_area_node = rt
            .collector
            .focus_tree()
            .node(FocusId::new(RO_AREA))
            .expect("ro area");
        let rw_area_node = rt
            .collector
            .focus_tree()
            .node(FocusId::new(RW_AREA))
            .expect("rw area");
        let ro_code_node = rt
            .collector
            .focus_tree()
            .node(FocusId::new(RO_CODE))
            .expect("ro code");
        let rw_code_node = rt
            .collector
            .focus_tree()
            .node(FocusId::new(RW_CODE))
            .expect("rw code");
        assert!(!ro_area_node.text_input.is_active());
        assert!(rw_area_node.text_input.is_active());
        assert!(!ro_code_node.text_input.is_active());
        assert!(rw_code_node.text_input.is_active());
    }

    #[test]
    fn event_sender_cloned_in_init_wakes_late_bound_and_rebound_waker() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        fn assert_sender_traits<T: Clone + Send + Sync + 'static>() {}
        assert_sender_traits::<AppEventSender>();

        #[derive(Debug)]
        struct CountingWaker(Arc<AtomicUsize>);

        impl AppWaker for CountingWaker {
            fn wake(&self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        struct EarlySenderState {
            early_sender: AppEventSender,
            received: Vec<(u64, String)>,
        }

        struct EarlySenderApp;

        impl Application for EarlySenderApp {
            type State = EarlySenderState;

            fn init(&mut self, ctx: &mut AppContext) -> Self::State {
                let early_sender = ctx
                    .event_sender()
                    .expect("event_sender must be available during init");
                EarlySenderState {
                    early_sender,
                    received: Vec::new(),
                }
            }

            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Custom { id, payload } = event {
                    state.received.push((id, payload));
                    return EventOutcome::new(DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
        }

        let mut rt = AppRuntime::new(EarlySenderApp, Vec2::new(320.0, 200.0));
        let early_sender = rt.state().early_sender.clone();

        // 在绑定 waker 前发送事件应正常入队且不 panic。
        assert!(early_sender.send_custom(100, "before-waker"));
        let _ = rt.frame(0.016);
        assert_eq!(rt.state().received, vec![(100, "before-waker".to_owned())]);

        // 延迟绑定首个 waker 后，init 阶段缓存的 sender 应能可靠唤醒。
        let first_wakes = Arc::new(AtomicUsize::new(0));
        rt.set_waker(Arc::new(CountingWaker(Arc::clone(&first_wakes))));

        let sender_for_thread = early_sender.clone();
        let sent_from_thread =
            std::thread::spawn(move || sender_for_thread.send_custom(101, "after-first-waker"))
                .join()
                .expect("worker thread must not panic");
        assert!(sent_from_thread);
        assert_eq!(first_wakes.load(Ordering::SeqCst), 1);

        let _ = rt.frame(0.016);
        assert_eq!(
            rt.state().received,
            vec![
                (100, "before-waker".to_owned()),
                (101, "after-first-waker".to_owned()),
            ]
        );

        // 再次调用 set_waker 替换为新 waker 后，后续发送应仅唤醒新 waker。
        let second_wakes = Arc::new(AtomicUsize::new(0));
        rt.set_waker(Arc::new(CountingWaker(Arc::clone(&second_wakes))));

        assert!(early_sender.send_custom(102, "after-rebind"));
        assert_eq!(first_wakes.load(Ordering::SeqCst), 1);
        assert_eq!(second_wakes.load(Ordering::SeqCst), 1);

        let _ = rt.frame(0.016);
        assert_eq!(
            rt.state().received,
            vec![
                (100, "before-waker".to_owned()),
                (101, "after-first-waker".to_owned()),
                (102, "after-rebind".to_owned()),
            ]
        );
    }

    #[test]
    fn unmasked_modal_trap_blocks_outside_mounted_widget_pointer_down() {
        const OUTSIDE_INPUT: u64 = 99_801;
        const MODAL_SCOPE: u64 = 99_810;
        const MODAL_BTN: u64 = 99_811;

        struct UnmaskedTrapApp;

        impl Application for UnmaskedTrapApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
                view.column(99_800, |col| {
                    col.text_input(
                        OUTSIDE_INPUT,
                        unbound_widgets::TextInputDesc::text("abcdef"),
                    );
                    col.focus_scope(FocusScope::new(ScopeId::from_raw(MODAL_SCOPE)), |scope| {
                        scope.button(MODAL_BTN, ButtonDesc::label("Modal Action"));
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(UnmaskedTrapApp, Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);

        // 先将外部输入框光标置为 0，再直接向 FocusManager 压入无遮罩模态陷阱（不经 OverlayStack 全屏遮罩拦截）。
        rt.widget_state
            .borrow_mut()
            .entry::<unbound_widgets::TextEditState>(OUTSIDE_INPUT)
            .set_cursor(0, false);
        rt.focus.push_trap(
            ScopeId::from_raw(MODAL_SCOPE),
            unbound_input::FocusTrapLevel::Modal,
        );
        rt.focus_node(Some(MODAL_BTN));
        assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));

        let outside_rect = rt
            .scene()
            .semantics
            .get(OUTSIDE_INPUT)
            .expect("outside text input must have a semantic rect")
            .bounds;
        // 点击外部输入框右侧，若 PointerDown 被投递给 mounted_widgets，光标会被移动到文本末尾。
        let outside_pos = Vec2::new(
            outside_rect.origin.x + outside_rect.size.x - 4.0,
            outside_rect.origin.y + outside_rect.size.y * 0.5,
        );

        let _ = rt.pointer_down(outside_pos, PointerButton::Left);
        let _ = rt.pointer_up(outside_pos, PointerButton::Left);

        assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));
        let cursor = rt
            .widget_state
            .borrow()
            .get::<unbound_widgets::TextEditState>(OUTSIDE_INPUT)
            .map(unbound_widgets::TextEditState::cursor);
        assert_eq!(
            cursor,
            Some(0),
            "unmasked modal trap must block PointerDown delivery to outside mounted_widgets"
        );
    }

    #[test]
    fn view_builder_scroll_max_offset_returns_scroll_bounds() {
        use std::cell::Cell;
        use std::rc::Rc;

        const SCROLL_KEY: u64 = 99_101;
        const UNKNOWN_KEY: u64 = 99_102;

        struct ScrollMaxApp {
            observed_max: Rc<Cell<Vec2>>,
            observed_unknown: Rc<Cell<Vec2>>,
        }

        impl Application for ScrollMaxApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                self.observed_max.set(ui.scroll_max_offset(SCROLL_KEY));
                self.observed_unknown.set(ui.scroll_max_offset(UNKNOWN_KEY));
                let root = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(240.0))
                    .height(Dim::px(120.0));
                ui.container(99_100, root, |ui| {
                    ui.scroll_view(SCROLL_KEY, ScrollViewConfig::vertical(), |ui| {
                        let tall = RawNodeDesc::container()
                            .width(Dim::px(220.0))
                            .height(Dim::px(420.0));
                        ui.container(99_103, tall, |_| {});
                    });
                });
            }
        }

        let observed_max = Rc::new(Cell::new(Vec2::ZERO));
        let observed_unknown = Rc::new(Cell::new(Vec2::ZERO));
        let mut rt = AppRuntime::new(
            ScrollMaxApp {
                observed_max: Rc::clone(&observed_max),
                observed_unknown: Rc::clone(&observed_unknown),
            },
            Vec2::new(240.0, 120.0),
        );
        // 首帧完成布局与滚动容器注册，第二帧视图构建可读回上一帧写入的最大可滚距离。
        let _ = rt.frame(0.016);
        let ctx_max = rt.context().scroll_max_offset(SCROLL_KEY);
        assert!(
            ctx_max.y >= 290.0,
            "expected vertical scroll_max_offset >= 290.0, got {ctx_max:?}"
        );
        assert_eq!(rt.context().scroll_max_offset(UNKNOWN_KEY), Vec2::ZERO);

        rt.force_rebuild = true;
        let _ = rt.frame(0.016);
        assert!(
            (observed_max.get().y - ctx_max.y).abs() < 1e-2,
            "ViewBuilder::scroll_max_offset must match ScrollState::max_offset: vb={:?}, ctx={ctx_max:?}",
            observed_max.get()
        );
        assert_eq!(observed_unknown.get(), Vec2::ZERO);
    }

    #[test]
    fn view_builder_rich_text_spans_wrapped_measures_height_by_container_width() {
        const SINGLE_KEY: u64 = 99_201;
        const WRAPPED_KEY: u64 = 99_202;

        struct WrapRichApp {
            container_width: f32,
        }

        impl Application for WrapRichApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let text = "Markdown rich text paragraph with styled inline spans that must wrap cleanly inside narrow sidebars.";
                let base = TextStyle::sized(14.0);
                let spans = vec![
                    unbound_text::TextSpan::new(0..8, base.clone(), unbound_theme::Token::PRIMARY),
                    unbound_text::TextSpan::new(
                        34..47,
                        base.clone(),
                        unbound_theme::Token::SUCCESS,
                    ),
                ];
                let box_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(self.container_width))
                    .gap(4.0);
                ui.container(99_200, box_desc, |ui| {
                    ui.rich_text_spans(SINGLE_KEY, text, spans.clone(), base.clone());
                    ui.rich_text_spans_wrapped(WRAPPED_KEY, text, spans, base);
                });
            }
        }

        let mut rt = AppRuntime::new(
            WrapRichApp {
                container_width: 180.0,
            },
            Vec2::new(640.0, 480.0),
        );
        let _ = rt.frame(0.016);

        let single_node = rt
            .world
            .find_key(SINGLE_KEY)
            .expect("single node must exist");
        let wrapped_node = rt
            .world
            .find_key(WRAPPED_KEY)
            .expect("wrapped node must exist");
        let single_rect = rt.world.get(single_node).expect("single data").world_rect;
        let wrapped_rect = rt.world.get(wrapped_node).expect("wrapped data").world_rect;

        assert!(
            wrapped_rect.width() <= 181.0,
            "wrapped rich text width must respect container width, got {wrapped_rect:?}"
        );
        assert!(
            wrapped_rect.height() > single_rect.height() * 1.5,
            "wrapped rich text height must exceed single-line height: wrapped={wrapped_rect:?}, single={single_rect:?}"
        );
    }

    #[test]
    fn capture_element_snapshot_strips_scroll_clip_and_normalizes_subtree() {
        struct ScrolledCardApp;
        impl Application for ScrolledCardApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                let scroll_desc = RawNodeDesc::container()
                    .width(Dim::px(220.0))
                    .height(Dim::px(100.0))
                    .column()
                    .flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y);
                view.scroll_view(
                    9100,
                    ScrollViewConfig::vertical().layout(scroll_desc),
                    |v| {
                        let card_desc = RawNodeDesc::container()
                            .width(Dim::px(180.0))
                            .height(Dim::px(140.0))
                            .column()
                            .fill_token(u32::from(unbound_theme::Token::SURFACE_RAISED.raw()))
                            .radius(12.0)
                            .padding(unbound_abi::Edges::all(12.0));
                        v.container(9101, card_desc, |cv| {
                            cv.text(
                                9102,
                                "Snapshot Card Title",
                                unbound_text::TextStyle::default(),
                            );
                        });
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(ScrolledCardApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        let snap = rt
            .capture_element_snapshot(9101)
            .expect("subtree snapshot for card 9101 should be captured");
        assert!(!snap.is_empty());
        assert_eq!(snap.root_key, 9101);
        assert!(
            (snap.size.x - 180.0).abs() < 1.0 && (snap.size.y - 140.0).abs() < 1.0,
            "expected unclipped 180x140 card size even inside 100px-tall scroll view, got {:?}",
            snap.size
        );
        // Verify normalized origin starts at (0, 0) and ancestor 100px scroll clip was relaxed.
        let mut max_bottom = 0.0f32;
        for prim in &snap.primitives {
            assert!(
                prim.local_pos[0] >= -1.0 && prim.local_pos[1] >= -1.0,
                "primitive should be normalized near (0,0), got {:?}",
                prim.local_pos
            );
            max_bottom = max_bottom.max(prim.local_pos[1] + prim.size[1]);
        }
        assert!(
            max_bottom > 110.0,
            "captured primitives should retain full 140dp height beyond 100dp scroll viewport: {max_bottom}"
        );
        for clip in &snap.clips {
            assert!(
                clip.aabb_clip[3] >= 139.0,
                "ancestor scroll clip bottom should be relaxed to >= 139dp, got {:?}",
                clip.aabb_clip
            );
        }
    }

    #[test]
    fn capture_drag_snapshot_composite_stacks_visible_and_synthesizes_off_viewport() {
        struct MultiItemApp;
        impl Application for MultiItemApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                view.column(9200, |col| {
                    for idx in 0..2u64 {
                        let card_desc = RawNodeDesc::container()
                            .width(Dim::px(160.0))
                            .height(Dim::px(60.0))
                            .fill_token(u32::from(unbound_theme::Token::SURFACE_RAISED.raw()))
                            .radius(8.0);
                        col.container(9201 + idx, card_desc, |cv| {
                            cv.text(9210 + idx, "Row", unbound_text::TextStyle::default());
                        });
                    }
                });
            }
        }

        let mut rt = AppRuntime::new(MultiItemApp, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);

        let config = unbound_widgets::DragSnapshotCompositeConfig::default();
        // 9201 (visible primary), 9202 (visible secondary), 9999 (off-viewport missing key).
        let composite = rt
            .capture_drag_snapshot_composite(9201, &[9201, 9202, 9999], 5, &config)
            .expect("multi-select composite should succeed");
        assert_eq!(composite.sampled_count, 2);
        assert_eq!(composite.synthesized_backplate_count, 1);
        assert!(composite.feather.is_empty());
        assert!(composite.envelope_size.x <= 420.0 && composite.envelope_size.y <= 320.0);
    }

    #[test]
    fn resolve_widget_output_icons_and_nav_sidebar_icon_honor_high_contrast() {
        use unbound_gpu::data::PrimType;
        use unbound_icons::{DuotonePreset, FluentColorIcon, IconAtlas};
        use unbound_theme::Token;
        use unbound_widgets::{TextCtx, UiWidget, WidgetIcon};

        let mut text_engine = unbound_text::TextEngine::new();
        let mut glyph_cache = unbound_text::GlyphCache::new();
        let mut icon_atlas = IconAtlas::new();
        icon_atlas.begin_frame(1);

        let rect = Rect::new(8.0, 8.0, 16.0, 16.0);
        let color_slot = NavSidebarIconWidget {
            icon: WidgetIcon::from(FluentColorIcon::Appearance),
            size: 16.0,
            color: Token::TEXT_PRIMARY,
            z: 690,
        };
        let mut text_ctx = TextCtx {
            engine: &mut text_engine,
            cache: &mut glyph_cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let mut light_out =
            color_slot.emit_laid_out(1, rect, ControlState::default(), &(), &mut text_ctx);
        assert_eq!(light_out.icons.len(), 1);
        let mut transforms = vec![unbound_gpu::GpuTransform::IDENTITY];
        resolve_widget_output_icons(
            &mut light_out,
            &mut icon_atlas,
            &mut text_ctx,
            &mut transforms,
            None,
            1.0,
            false,
        );
        assert!(
            light_out
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Image),
            "Light/Dark mode must emit RGBA8 PrimType::Image for FluentColorIcon"
        );

        let mut hc_out =
            color_slot.emit_laid_out(1, rect, ControlState::default(), &(), &mut text_ctx);
        resolve_widget_output_icons(
            &mut hc_out,
            &mut icon_atlas,
            &mut text_ctx,
            &mut transforms,
            None,
            1.0,
            true,
        );
        assert!(
            hc_out
                .primitives
                .iter()
                .all(|p| p.prim_type() == PrimType::Glyph),
            "HighContrast mode must downgrade FluentColorIcon to R8 PrimType::Glyph"
        );
        assert!(
            hc_out
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == Token::TEXT_PRIMARY.index() as u32)
        );

        // 验证 DuotonePreset 同样可通过 NavSidebarIconWidget 正常发射双层 R8 图元。
        let duotone_slot = NavSidebarIconWidget {
            icon: WidgetIcon::from(DuotonePreset::FolderAccent),
            size: 16.0,
            color: Token::TEXT_PRIMARY,
            z: 690,
        };
        let mut duo_out =
            duotone_slot.emit_laid_out(2, rect, ControlState::default(), &(), &mut text_ctx);
        resolve_widget_output_icons(
            &mut duo_out,
            &mut icon_atlas,
            &mut text_ctx,
            &mut transforms,
            None,
            1.0,
            false,
        );
        assert!(
            duo_out.primitives.len() >= 2,
            "DuotonePreset sidebar icon must emit multi-layer R8 glyphs"
        );
    }

    #[test]
    fn modifiers_changed_dispatches_and_marks_paint_only_during_drag_or_hover() {
        #[derive(Default)]
        struct ModProbeApp {
            seen_modifiers: Vec<Modifiers>,
        }
        impl Application for ModProbeApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::ModifiersChanged { modifiers } = event {
                    self.seen_modifiers.push(modifiers);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, view: &mut crate::ViewBuilder<'_>) {
                view.button(
                    7001,
                    unbound_widgets::ButtonDesc::new(
                        Rect::new(0.0, 0.0, 200.0, 120.0),
                        "DragTarget",
                    ),
                );
            }
        }

        let mut rt = AppRuntime::new(ModProbeApp::default(), Vec2::new(320.0, 240.0));
        let _ = rt.frame(0.0);
        assert_eq!(rt.dirty(), DirtyFlags::NONE);

        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };

        // 1. 非拖拽且非悬停场景下，修饰键变化仅更新快照，不派发事件且不标脏（杜绝全屏重绘风暴）。
        assert_eq!(rt.notify_modifiers_changed(alt), DirtyFlags::NONE);
        assert_eq!(rt.context().modifiers(), alt);
        assert_eq!(rt.dirty(), DirtyFlags::NONE);
        assert!(rt.app().seen_modifiers.is_empty());
        assert_eq!(
            rt.notify_modifiers_changed(Modifiers::default()),
            DirtyFlags::NONE
        );
        assert_eq!(rt.dirty(), DirtyFlags::NONE);

        // 2. 指针按下拖拽静止悬停期间，按放 Alt / Ctrl / Shift 必须派发 ModifiersChanged 并标 PAINT 脏。
        let _ = rt.pointer_down(Vec2::new(40.0, 40.0), PointerButton::Left);
        let _ = rt.frame(0.0);
        assert_eq!(rt.dirty(), DirtyFlags::NONE);

        let dirty_alt = rt.notify_modifiers_changed(alt);
        assert!(dirty_alt.contains(DirtyFlags::PAINT));
        assert!(rt.dirty().contains(DirtyFlags::PAINT));
        let _ = rt.frame(0.0);

        // 相同修饰键重复上报不得再次派发或标脏。
        assert_eq!(rt.notify_modifiers_changed(alt), DirtyFlags::NONE);
        assert_eq!(rt.dirty(), DirtyFlags::NONE);

        let dirty_ctrl = rt.notify_modifiers_changed(ctrl);
        assert!(dirty_ctrl.contains(DirtyFlags::PAINT));
        let _ = rt.frame(0.0);

        let dirty_shift = rt.notify_modifiers_changed(shift);
        assert!(dirty_shift.contains(DirtyFlags::PAINT));
        let _ = rt.frame(0.0);

        let dirty_release = rt.notify_modifiers_changed(Modifiers::default());
        assert!(dirty_release.contains(DirtyFlags::PAINT));
        assert_eq!(
            rt.app().seen_modifiers,
            vec![alt, ctrl, shift, Modifiers::default()]
        );

        // 释放指针后退出拖拽态，再次切换修饰键不再触发重绘。
        let _ = rt.pointer_up(Vec2::new(40.0, 40.0), PointerButton::Left);
        let _ = rt.frame(0.0);
        assert_eq!(rt.notify_modifiers_changed(ctrl), DirtyFlags::NONE);
        assert_eq!(rt.dirty(), DirtyFlags::NONE);

        // 3. 外部系统文件悬停态下，指针静止按放修饰键同样立即派发并标脏，取消悬停后恢复静默。
        let _ = rt.file_hover_at(
            vec![std::path::PathBuf::from("demo.txt")],
            Vec2::new(60.0, 60.0),
            Modifiers::default(),
        );
        let _ = rt.frame(0.0);
        let dirty_hover_alt = rt.notify_modifiers_changed(alt);
        assert!(dirty_hover_alt.contains(DirtyFlags::PAINT));
        assert_eq!(rt.app().seen_modifiers.last(), Some(&alt));

        let _ = rt.file_hover_cancelled();
        let _ = rt.frame(0.0);
        assert_eq!(
            rt.notify_modifiers_changed(Modifiers::default()),
            DirtyFlags::NONE
        );
        assert_eq!(rt.dirty(), DirtyFlags::NONE);
    }

    #[test]
    fn drag_proxy_view_prefers_local_texture_slot_over_inline_snapshot() {
        let hud_spec = unbound_widgets::DragFeedbackHudSpec::InAppFileDrag {
            effect: unbound_workspace::DropEffect::Copy,
            item_count: 3,
            target_label: Some("Archive".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        };
        let mut content =
            DragProxyContent::with_texture_slot(hud_spec, 77, Vec2::new(140.0, 96.0), 3);
        let mut rt = AppRuntime::new(DummyApp, Vec2::new(320.0, 180.0));
        rt.set_drag_proxy_content(Some(content.clone()));
        let _ = rt.frame(0.0);

        let has_preview_image = rt
            .host_primitives()
            .iter()
            .any(|p| p.prim_type() == unbound_gpu::PrimType::Image && p.border_token_or_tex == 77);
        let has_hud_glyphs = rt
            .host_primitives()
            .iter()
            .any(|p| p.prim_type() == unbound_gpu::PrimType::Glyph);
        assert!(
            has_preview_image,
            "DragProxy must render local external texture slot 77 for offscreen snapshot preview"
        );
        assert!(
            has_hud_glyphs,
            "DragProxy must render real-time DragFeedbackHud glyphs alongside the snapshot texture"
        );

        // 同时保留 preview_snapshot 时，本地 preview_texture_slot 必须优先胜出。
        content.preview_snapshot = Some(Arc::new(unbound_widgets::DragSnapshotComposite {
            primitives: Vec::new(),
            transforms: vec![unbound_gpu::GpuTransform::IDENTITY],
            clips: Vec::new(),
            payloads: Vec::new(),
            content_size: Vec2::new(140.0, 96.0),
            envelope_size: Vec2::new(140.0, 96.0),
            feather: unbound_gpu::SnapshotFeather::NONE,
            sampled_count: 1,
            synthesized_backplate_count: 0,
        }));
        rt.set_drag_proxy_content(Some(content));
        let _ = rt.frame(0.0);
        assert!(
            rt.host_primitives().iter().any(|p| {
                p.prim_type() == unbound_gpu::PrimType::Image && p.border_token_or_tex == 77
            }),
            "local preview_texture_slot must take precedence over raw preview_snapshot"
        );
    }
    #[test]
    fn drag_proxy_content_defaults_corner_radius_to_zero_and_respects_explicit_override() {
        let hud_spec = unbound_widgets::DragFeedbackHudSpec::InAppFileDrag {
            effect: unbound_workspace::DropEffect::Copy,
            item_count: 2,
            target_label: Some("Archive".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        };
        let dummy_snapshot = Arc::new(unbound_widgets::DragSnapshotComposite {
            primitives: Vec::new(),
            transforms: vec![unbound_gpu::GpuTransform::IDENTITY],
            clips: Vec::new(),
            payloads: Vec::new(),
            content_size: Vec2::new(140.0, 96.0),
            envelope_size: Vec2::new(140.0, 96.0),
            feather: unbound_gpu::SnapshotFeather::NONE,
            sampled_count: 1,
            synthesized_backplate_count: 0,
        });

        // 1. hud_only / with_snapshot / with_texture_slot 默认 corner_radius 必须全为 0.0。
        let hud_only = DragProxyContent::hud_only(hud_spec.clone());
        let with_snap = DragProxyContent::with_snapshot(hud_spec.clone(), dummy_snapshot, 2);
        let with_slot =
            DragProxyContent::with_texture_slot(hud_spec.clone(), 88, Vec2::new(140.0, 96.0), 2);
        assert_eq!(hud_only.corner_radius, 0.0);
        assert_eq!(with_snap.corner_radius, 0.0);
        assert_eq!(with_slot.corner_radius, 0.0);

        // 2. emit_drag_proxy_view 默认路径发射的 PrimType::Image 的 corner_radii 必须全为 0.0（不再以 8.0 二次切角）。
        let mut rt = AppRuntime::new(DummyApp, Vec2::new(320.0, 180.0));
        rt.set_drag_proxy_content(Some(with_slot.clone()));
        let _ = rt.frame(0.0);
        let default_img = rt
            .host_primitives()
            .iter()
            .find(|p| p.prim_type() == unbound_gpu::PrimType::Image && p.border_token_or_tex == 88)
            .expect("DragProxy default preview must emit PrimType::Image for slot 88");
        assert_eq!(
            default_img.radii(),
            [0.0; 4],
            "default DragProxyContent must not apply secondary corner_radius clipping"
        );

        // 3. 显式调用 .with_corner_radius(6.0) 后必须按调用方需求生效。
        let rounded_slot = with_slot.clone().with_corner_radius(6.0);
        assert_eq!(rounded_slot.corner_radius, 6.0);
        rt.set_drag_proxy_content(Some(rounded_slot));
        let _ = rt.frame(0.0);
        let rounded_img = rt
            .host_primitives()
            .iter()
            .find(|p| p.prim_type() == unbound_gpu::PrimType::Image && p.border_token_or_tex == 88)
            .expect("DragProxy rounded preview must emit PrimType::Image for slot 88");
        assert_eq!(
            rounded_img.radii(),
            [6.0; 4],
            "explicit with_corner_radius(6.0) must propagate to PrimType::Image corner_radii"
        );

        // 4. 负圆角边界值在发射阶段应钳制为 0.0。
        rt.set_drag_proxy_content(Some(with_slot.with_corner_radius(-4.0)));
        let _ = rt.frame(0.0);
        let clamped_img = rt
            .host_primitives()
            .iter()
            .find(|p| p.prim_type() == unbound_gpu::PrimType::Image && p.border_token_or_tex == 88)
            .expect("DragProxy negative corner_radius preview must emit PrimType::Image");
        assert_eq!(clamped_img.radii(), [0.0; 4]);

        // 5. 直接验证 emit_drag_composite_with_surface_override 在 0.0 与 6.0 下的图元圆角输出。
        let layout = unbound_widgets::DragCompositeLayout::solve(
            Vec2::ZERO,
            Rect::new(0.0, 0.0, 320.0, 180.0),
            Vec2::new(140.0, 96.0),
            2,
            &hud_spec,
            &unbound_widgets::DragCompositeLayoutConfig::default(),
            900,
        );
        let tokens = unbound_widgets::DragHudTokens::default();
        let out_zero = unbound_widgets::emit_drag_composite_with_surface_override(
            unbound_widgets::DragPreviewSource::Texture {
                tex_slot: 91,
                uv_rect: [0.0, 0.0, 1.0, 1.0],
                corner_radius: 0.0,
                opacity: 0.94,
            },
            &hud_spec,
            &layout,
            tokens,
            None,
            None,
        );
        let zero_prim = out_zero
            .primitives
            .iter()
            .find(|p| p.prim_type() == unbound_gpu::PrimType::Image && p.border_token_or_tex == 91)
            .expect("emit_drag_composite_with_surface_override must emit Image prim");
        assert_eq!(zero_prim.radii(), [0.0; 4]);

        let out_six = unbound_widgets::emit_drag_composite_with_surface_override(
            unbound_widgets::DragPreviewSource::Texture {
                tex_slot: 92,
                uv_rect: [0.0, 0.0, 1.0, 1.0],
                corner_radius: 6.0,
                opacity: 0.94,
            },
            &hud_spec,
            &layout,
            tokens,
            None,
            None,
        );
        let six_prim = out_six
            .primitives
            .iter()
            .find(|p| p.prim_type() == unbound_gpu::PrimType::Image && p.border_token_or_tex == 92)
            .expect("emit_drag_composite_with_surface_override must emit Image prim for 6.0");
        assert_eq!(six_prim.radii(), [6.0; 4]);
    }

    #[test]
    fn vram_readback_request_linear_source_matches_gpu_format_rules() {
        use unbound_devtools::VramChannelFilter;
        use unbound_gpu::vram_inventory::{VramCategory, VramResourceKind, VramResourceSummary};

        let make_res = |format: &str, kind: VramResourceKind| VramResourceSummary {
            id: 1,
            kind,
            category: VramCategory::ImageAtlas,
            debug_label: Some("test".to_string()),
            format: format.to_string(),
            width: 256,
            height: 256,
            allocation_bytes: 256 * 256 * 4,
            estimated_bytes: 256 * 256 * 4,
            is_estimated_only: false,
            bindless_slot: Some(3),
            layer_index: Some(0),
            occupancy_ratio: None,
            sub_item_count: 0,
            previewable: true,
            unsampleable_reason: None,
            generation: 7,
        };

        // UNORM 8-bit / BC7 彩色纹理：保持 sRGB 软件解码（linear_source = false），避免导出发灰。
        let (unorm_req, gen_unorm) = build_vram_readback_request_for_resource(
            &make_res("R8G8B8A8_UNORM", VramResourceKind::ImageAtlasPage),
            VramChannelFilter::Rgba,
        )
        .expect("R8G8B8A8_UNORM readback request");
        assert!(!unorm_req.linear_source);
        assert_eq!(gen_unorm, 7);

        let (bc7_req, _) = build_vram_readback_request_for_resource(
            &make_res("BC7_UNORM_BLOCK", VramResourceKind::ExternalTexture),
            VramChannelFilter::Rgba,
        )
        .expect("BC7_UNORM_BLOCK readback request");
        assert!(!bc7_req.linear_source);

        // SRGB / HDR 浮点 / 单通道 R8：硬件已线性采样或本身为线性数据，置位 linear_source = true。
        let (srgb_req, _) = build_vram_readback_request_for_resource(
            &make_res("R8G8B8A8_SRGB", VramResourceKind::ExternalTexture),
            VramChannelFilter::Rgba,
        )
        .expect("R8G8B8A8_SRGB readback request");
        assert!(srgb_req.linear_source);

        let (hdr_req, _) = build_vram_readback_request_for_resource(
            &make_res("R16G16B16A16_SFLOAT", VramResourceKind::ExternalTexture),
            VramChannelFilter::Rgba,
        )
        .expect("R16G16B16A16_SFLOAT readback request");
        assert!(hdr_req.linear_source);

        let (r8_req, _) = build_vram_readback_request_for_resource(
            &make_res("R8_UNORM", VramResourceKind::GlyphAtlasPage),
            VramChannelFilter::Red,
        )
        .expect("R8_UNORM readback request");
        assert!(r8_req.linear_source);
    }

    #[test]
    fn scroll_view_sinks_outer_padding_to_content_node_and_preserves_bottom_inset() {
        const SCROLL_KEY: u64 = 0x1833_5c01;
        const ITEM_KEY: u64 = 0x1833_5c02;
        const H_SCROLL_KEY: u64 = 0x1833_5c03;
        const H_ITEM_KEY: u64 = 0x1833_5c04;

        struct PaddedScrollApp {
            vertical: bool,
        }

        impl Application for PaddedScrollApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) -> Self::State {}

            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                if self.vertical {
                    let desc = RawNodeDesc::container()
                        .width(Dim::px(400.0))
                        .height(Dim::px(200.0))
                        .padding(unbound_abi::Edges::ltrb(24.0, 12.0, 24.0, 32.0));
                    ui.scroll_view(
                        SCROLL_KEY,
                        ScrollViewConfig::vertical()
                            .layout(desc)
                            .persistence(unbound_widgets::ScrollPersistence::Ephemeral),
                        |scroll| {
                            let mut item = RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(300.0));
                            item.flex_shrink = 0.0;
                            scroll.container(ITEM_KEY, item, |_| {});
                        },
                    );
                } else {
                    let desc = RawNodeDesc::container()
                        .width(Dim::px(200.0))
                        .height(Dim::px(120.0))
                        .padding(unbound_abi::Edges::ltrb(16.0, 8.0, 28.0, 8.0));
                    ui.scroll_view(
                        H_SCROLL_KEY,
                        ScrollViewConfig::horizontal()
                            .layout(desc)
                            .persistence(unbound_widgets::ScrollPersistence::Ephemeral),
                        |scroll| {
                            let mut item = RawNodeDesc::container()
                                .width(Dim::px(300.0))
                                .height(Dim::percent(100.0));
                            item.flex_shrink = 0.0;
                            scroll.container(H_ITEM_KEY, item, |_| {});
                        },
                    );
                }
            }
        }

        // 1. 纵向滚动：外层 padding 归零，内层 content_node 承接完整四周留白与 12px 间距。
        let mut rt = AppRuntime::new(PaddedScrollApp { vertical: true }, Vec2::new(400.0, 200.0));
        let _ = rt.frame(0.0);

        let scroll_id = rt
            .world()
            .find_key(SCROLL_KEY)
            .expect("scroll_node must exist");
        let scroll_node = rt.world().get(scroll_id).expect("scroll_node data");
        assert_eq!(scroll_node.desc.padding, unbound_abi::Edges::ZERO);

        let content_key = SCROLL_KEY
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(17);
        let content_id = rt
            .world()
            .find_key(content_key)
            .expect("content_node must exist");
        let content_node = rt.world().get(content_id).expect("content_node data");
        assert_eq!(
            content_node.desc.padding,
            unbound_abi::Edges::ltrb(24.0, 12.0, 24.0, 32.0)
        );
        assert!((content_node.desc.gap_row - 12.0).abs() < 1e-4);
        assert!((content_node.desc.gap_column - 12.0).abs() < 1e-4);

        let scroll_rect = scroll_node.world_rect;
        let content_rect = content_node.world_rect;
        let item_rect = rt.widget_rect(ITEM_KEY).expect("item rect must exist");
        // content_size.y 必须包含 top(12) + item(300) + bottom(32) = 344。
        assert!(
            (content_rect.size.y - 344.0).abs() < 0.5,
            "content_node height must include sunk top/bottom padding, got {}",
            content_rect.size.y
        );
        // 滚至最大偏移 max_offset = 344 - 200 = 144 时，末项底边距视口底边必须保留 32px 留白。
        let max_offset_y = (content_rect.size.y - scroll_rect.size.y).max(0.0);
        assert!((max_offset_y - 144.0).abs() < 0.5);
        let visual_item_bottom = item_rect.origin.y + item_rect.size.y - max_offset_y;
        let viewport_bottom = scroll_rect.origin.y + scroll_rect.size.y;
        let bottom_inset = viewport_bottom - visual_item_bottom;
        assert!(
            (bottom_inset - 32.0).abs() < 0.5,
            "scrolling to max_offset must preserve 32px bottom inset, got {bottom_inset}"
        );

        // 2. 横向滚动：同样将左右留白下沉至 content_node 并保留 gap(12.0)。
        let mut h_rt =
            AppRuntime::new(PaddedScrollApp { vertical: false }, Vec2::new(200.0, 120.0));
        let _ = h_rt.frame(0.0);

        let h_scroll_id = h_rt
            .world()
            .find_key(H_SCROLL_KEY)
            .expect("h_scroll_node must exist");
        assert_eq!(
            h_rt.world().get(h_scroll_id).unwrap().desc.padding,
            unbound_abi::Edges::ZERO
        );
        let h_content_key = H_SCROLL_KEY
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(17);
        let h_content_node = h_rt
            .world()
            .get(h_rt.world().find_key(h_content_key).unwrap())
            .unwrap();
        assert_eq!(
            h_content_node.desc.padding,
            unbound_abi::Edges::ltrb(16.0, 8.0, 28.0, 8.0)
        );
        assert!((h_content_node.desc.gap_column - 12.0).abs() < 1e-4);
        assert!(
            (h_content_node.world_rect.size.x - 344.0).abs() < 0.5,
            "horizontal content_node width must include left/right padding, got {}",
            h_content_node.world_rect.size.x
        );
    }

    #[test]
    fn live_sub_widget_rect_rejects_stale_layout_revision() {
        let mut rects: FxHashMap<u64, (Rect, u64)> = FxHashMap::default();
        let fresh = Rect::new(10.0, 20.0, 120.0, 32.0);
        let stale = Rect::new(262.4, 156.0, 180.0, 26.0);
        rects.insert(101, (fresh, 7));
        rects.insert(102, (stale, 6));

        assert_eq!(live_sub_widget_rect(&rects, 7, 101), Some(fresh));
        assert_eq!(live_sub_widget_rect(&rects, 7, 102), None);
        assert_eq!(live_sub_widget_rect(&rects, 8, 101), None);
        assert_eq!(live_sub_widget_rect(&rects, 7, 999), None);
    }

    #[test]
    fn task_hud_registers_non_blocking_floating_chrome_overlay_and_coexists_with_tooltip() {
        struct TaskHudOverlayApp;

        impl Application for TaskHudOverlayApp {
            type State = bool;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                true
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let tasks = if *state {
                    vec![unbound_widgets::TaskActivityItem::new(
                        1u64,
                        "Indexing workspace",
                        0.45,
                    )]
                } else {
                    Vec::new()
                };
                let _ = ui.task_hud(
                    0x7A5C_0001,
                    unbound_widgets::TaskHudDesc::new(Rect::ZERO, tasks),
                );
            }
        }

        let mut rt = AppRuntime::new(TaskHudOverlayApp, Vec2::new(1024.0, 720.0));
        let _ = rt.frame(1.0 / 60.0);

        let expected_overlay_key = 0x7A5C_0001u64
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(0x7A5C);
        assert!(
            rt.overlays().stack().entries().iter().any(|entry| {
                entry.node == expected_overlay_key
                    && entry.kind == unbound_widgets::overlay::OverlayKind::FloatingChrome
            }),
            "ViewBuilder::task_hud must register a FloatingChrome entry in OverlayManager"
        );
        assert!(
            !rt.overlays().has_blocking_overlay(),
            "TaskHud must remain non-blocking"
        );
        assert!(
            !rt.overlays().has_wheel_blocking_overlay(),
            "TaskHud must not block sibling wheel scrolling"
        );
        assert!(
            !rt.overlays()
                .has_tooltip_blocking_overlay(Some(0xBEEF), |_, _| false),
            "TaskHud must coexist with managed tooltips without suppressing them"
        );
        assert!(
            rt.last_frame_layer_tier_overflows().is_empty(),
            "TaskHud must not trigger LayerTier overflow diagnostics"
        );

        // 任务清空后，下一帧必须自动从 OverlayManager 注销该声明式浮层条目。
        *rt.state_mut() = false;
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            !rt.overlays()
                .stack()
                .entries()
                .iter()
                .any(|entry| entry.node == expected_overlay_key),
            "TaskHud overlay entry must unregister once tasks become empty"
        );
    }

    #[test]
    fn drag_proxy_view_derives_z_order_from_top_most_z_band() {
        let hud_spec = unbound_widgets::DragFeedbackHudSpec::InAppFileDrag {
            effect: unbound_workspace::DropEffect::Copy,
            item_count: 1,
            target_label: Some("Inbox".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        };
        let mut rt = AppRuntime::new(DummyApp, Vec2::new(320.0, 180.0));
        rt.set_drag_proxy_content(Some(DragProxyContent::hud_only(hud_spec)));
        let _ = rt.frame(0.0);

        assert!(
            !rt.host_primitives().is_empty(),
            "DragProxy HUD-only view must emit primitives"
        );
        for prim in rt.host_primitives() {
            let z = prim.depth_u16();
            assert_eq!(
                LayerTier::classify(z),
                LayerTier::TopMost,
                "DragProxy primitive z={z} must stay inside LayerTier::TopMost"
            );
        }
        assert!(
            rt.last_frame_layer_tier_overflows().is_empty(),
            "DragProxy must not trigger LayerTier overflow diagnostics"
        );
    }

    #[test]
    fn box_surface_shadow_uses_analytic_rounded_rect_without_handwritten_prim_shadow() {
        struct ShadowBoxApp;

        impl Application for ShadowBoxApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let mut filled = RawNodeDesc::container()
                    .absolute()
                    .bounds(24.0, 24.0, 180.0, 96.0)
                    .fill_token(u32::from(unbound_theme::Token::SURFACE.raw()))
                    .radius(8.0);
                filled.shadow_blur = 16.0;
                ui.container(0x5A01, filled, |_| {});

                let mut shadow_only = RawNodeDesc::container()
                    .absolute()
                    .bounds(240.0, 24.0, 120.0, 64.0)
                    .radius(8.0);
                shadow_only.shadow_blur = 12.0;
                ui.container(0x5A02, shadow_only, |_| {});
            }
        }

        let mut rt = AppRuntime::new(ShadowBoxApp, Vec2::new(640.0, 360.0));
        let _ = rt.frame(1.0 / 60.0);

        assert!(
            rt.host_primitives()
                .iter()
                .all(|p| p.prim_type() != unbound_gpu::PrimType::Shadow),
            "BoxSurface must not emit handwritten PrimType::Shadow primitives"
        );
        let analytic_shadow_count = rt
            .host_primitives()
            .iter()
            .filter(|p| p.prim_type() == unbound_gpu::PrimType::RoundedRect && p.shadow_blur != 0)
            .count();
        assert_eq!(
            analytic_shadow_count, 2,
            "both filled and shadow-only BoxSurface containers must emit analytic RoundedRect shadows"
        );
    }

    #[test]
    fn compare_secondary_source_cross_media_binding_degradation_and_dirty_sync() {
        #[derive(Default)]
        struct CompareAppState {
            ext_a: Option<ExternalTextureHandle>,
            ext_b: Option<ExternalTextureHandle>,
            video_a: Option<VideoSurfaceHandle>,
            video_b: Option<VideoSurfaceHandle>,
            ext_binding: Option<CompareDiffBinding>,
            video_binding: Option<CompareDiffBinding>,
        }

        struct CompareApp;
        impl Application for CompareApp {
            type State = CompareAppState;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                CompareAppState::default()
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x2188_0001,
                    RawNodeDesc::container().size(640.0, 480.0),
                    |ui| {
                        if let Some(ext_a) = state.ext_a {
                            let desc = ExternalTextureDesc::sharp(
                                ext_a,
                                Vec2::new(240.0, 160.0),
                                unbound_widgets::ObjectFit::Contain,
                            )
                            .compare_diff(state.ext_binding);
                            ui.image_external_with(0x2188_0002, desc);
                        }
                        if let Some(video_a) = state.video_a {
                            let desc = VideoSurfaceDesc::new(video_a, Vec2::new(240.0, 160.0))
                                .compare_diff(state.video_binding);
                            ui.video_surface(0x2188_0003, desc);
                        }
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(CompareApp, Vec2::new(640.0, 480.0));
        let ext_a =
            rt.asset_hub_mut()
                .upload_external_rgba8(16, 16, true, vec![200u8; 16 * 16 * 4]);
        let ext_b = rt
            .asset_hub_mut()
            .upload_external_rgba8(16, 16, true, vec![64u8; 16 * 16 * 4]);
        let video_a = rt.asset_hub_mut().create_video_surface();
        let video_b = rt.asset_hub_mut().create_video_surface();
        rt.asset_hub_mut()
            .commit_external_texture_slot(ext_a, Ok(31));
        rt.asset_hub_mut()
            .commit_external_texture_slot(ext_b, Ok(32));
        let _ = rt.asset_hub_mut().commit_video_surface_slot(
            video_a,
            41,
            320,
            180,
            unbound_asset::VideoPixelFormat::Nv12,
            320 * 180 * 4,
        );
        let _ = rt.asset_hub_mut().commit_video_surface_slot(
            video_b,
            42,
            320,
            180,
            unbound_asset::VideoPixelFormat::Nv12,
            320 * 180 * 4,
        );

        let params_diff = CompareDiffParams {
            mode: CompareMode::Diff,
            diff_op: CompareDiffOp::Abs,
            color_map: CompareColorMap::Turbo,
            gain_ev: 2.0,
            ..CompareDiffParams::default()
        };
        let params_wipe = CompareDiffParams {
            mode: CompareMode::Wipe,
            split_or_alpha: 0.35,
            ..CompareDiffParams::default()
        };

        rt.state_mut().ext_a = Some(ext_a);
        rt.state_mut().ext_b = Some(ext_b);
        rt.state_mut().video_a = Some(video_a);
        rt.state_mut().video_b = Some(video_b);
        // 静图 vs 视频 + 视频 vs 静图 跨态绑定。
        rt.state_mut().ext_binding = Some(CompareDiffBinding::new(
            CompareSecondarySource::VideoSurface(video_b),
            params_diff,
        ));
        rt.state_mut().video_binding = Some(CompareDiffBinding::new(
            CompareSecondarySource::ExternalTexture(ext_b),
            params_wipe,
        ));

        let _ = rt.frame(1.0 / 60.0);
        assert_eq!(rt.compare_diff_params().len(), 2);
        assert_eq!(rt.compare_diff_params()[0], params_diff.to_gpu_params(42));
        assert_eq!(rt.compare_diff_params()[1], params_wipe.to_gpu_params(32));
        let cmp_indices: Vec<u32> = rt
            .scene()
            .payloads
            .iter()
            .filter_map(GpuPayload::image_compare_diff_idx)
            .collect();
        assert_eq!(cmp_indices, vec![0, 1]);

        // 参数不变时无额外脏区；仅修改对比参数（gain_ev）必须触发 aux_changed 与整帧重绘（damage_rect == None）。
        rt.dirty |= DirtyFlags::PAINT;
        let stable_report = rt.frame(1.0 / 60.0);
        assert!(!stable_report.aux_changed);

        let mut updated_diff = params_diff;
        updated_diff.gain_ev = 4.0;
        rt.state_mut().ext_binding = Some(CompareDiffBinding::new(
            CompareSecondarySource::VideoSurface(video_b),
            updated_diff,
        ));
        rt.dirty |= DirtyFlags::PAINT;
        let dirty_report = rt.frame(1.0 / 60.0);
        assert!(dirty_report.aux_changed);
        assert!(dirty_report.damage_rect.is_none());
        assert_eq!(rt.compare_diff_params()[0], updated_diff.to_gpu_params(42));

        // 副源句柄无效或已释放时安全降级：跳过 IMAGE_FLAG_COMPARE_DIFF，零 panic、零野槽位引用。
        rt.asset_hub_mut().release_external_texture(ext_b);
        rt.state_mut().ext_binding = Some(CompareDiffBinding::new(
            CompareSecondarySource::ExternalTexture(ExternalTextureHandle(999_999)),
            params_diff,
        ));
        rt.state_mut().video_binding = Some(CompareDiffBinding::new(
            CompareSecondarySource::ExternalTexture(ext_b),
            params_wipe,
        ));
        rt.dirty |= DirtyFlags::PAINT;
        let degraded_report = rt.frame(1.0 / 60.0);
        assert!(degraded_report.aux_changed);
        assert!(rt.compare_diff_params().is_empty());
        assert!(
            rt.scene()
                .payloads
                .iter()
                .all(|payload| !payload.image_has_compare_diff())
        );
    }

    #[test]
    fn view_builder_push_with_compare_diff_rebases_indices() {
        struct RebaseApp;
        impl Application for RebaseApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let p0 = CompareDiffParams::default().to_gpu_params(10);
                let p1 = CompareDiffParams {
                    mode: CompareMode::Blend,
                    split_or_alpha: 0.25,
                    ..CompareDiffParams::default()
                }
                .to_gpu_params(20);

                let mut out_a = unbound_widgets::WidgetOutput::default();
                out_a.payloads.push(
                    GpuPayload::image_with_channel(
                        [0.0, 0.0],
                        [1.0, 1.0],
                        ImageChannelMask::Rgba,
                        true,
                    )
                    .with_compare_diff_idx(0),
                );
                ui.push_with_compare_diff(0x2188_1001, out_a, vec![p0]);

                let mut out_b = unbound_widgets::WidgetOutput::default();
                out_b.payloads.push(
                    GpuPayload::image_with_channel(
                        [0.0, 0.0],
                        [1.0, 1.0],
                        ImageChannelMask::Rgba,
                        true,
                    )
                    .with_compare_diff_idx(0),
                );
                ui.push_with_compare_diff(0x2188_1002, out_b, vec![p1]);
            }
        }

        let mut rt = AppRuntime::new(RebaseApp, Vec2::new(320.0, 240.0));
        let _ = rt.frame(1.0 / 60.0);
        assert_eq!(rt.compare_diff_params().len(), 2);
        assert_eq!(rt.compare_diff_params()[0].second_texture_slot, 10);
        assert_eq!(rt.compare_diff_params()[1].second_texture_slot, 20);
        let indices: Vec<u32> = rt
            .scene()
            .payloads
            .iter()
            .filter_map(GpuPayload::image_compare_diff_idx)
            .collect();
        assert_eq!(indices, vec![0, 1]);
    }

    #[test]
    fn nested_tooltip_range_inside_outer_overlay_is_not_swallowed_and_keeps_top_z() {
        use unbound_widgets::overlay::{OverlayEntry, OverlayKind};

        struct EmptyApp;
        impl Application for EmptyApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
        }

        let mut rt = AppRuntime::new(EmptyApp, Vec2::new(800.0, 600.0));
        let outer_key = 0x7100_0001u64;
        let tooltip_key = 0x7100_0002u64;
        let anchor_key = 0x7100_0003u64;
        let outer_node = rt.world.root();
        let tooltip_node = rt.world.root();
        let outer_z = ViewBuilder::resolve_layer_tier_z(OverlayKind::FloatingChrome, 0);
        let tooltip_z = ViewBuilder::resolve_layer_tier_z(OverlayKind::Tooltip, 0);

        rt.seen_keys.insert(anchor_key);
        rt.seen_keys.insert(outer_key);
        rt.seen_keys.insert(tooltip_key);
        rt.overlays.open_declared(
            OverlayEntry::floating_chrome(outer_key, Rect::new(0.0, 0.0, 240.0, 120.0)),
            &mut rt.focus,
        );
        rt.overlays.open_declared(
            OverlayEntry::tooltip(tooltip_key, anchor_key, Rect::new(40.0, 12.0, 120.0, 28.0)),
            &mut rt.focus,
        );

        let make_item = |key: u64, node: NodeId, z_base: u16| PendingWidget {
            key,
            node,
            spec: WidgetSpec::TitleBarSlotShield,
            z_base,
            depth_z: 0,
        };
        rt.pending = vec![
            make_item(0x9001, outer_node, outer_z),
            make_item(0x9002, tooltip_node, tooltip_z),
            make_item(0x9003, outer_node, outer_z),
        ];

        let mut declared = FxHashSet::default();
        declared.insert(outer_key);
        declared.insert(tooltip_key);
        // 内层 Tooltip 短区间先推入（[1, 2)），外层区间后推入并包裹内层（[0, 3)）。
        let overlay_pending_ranges = [
            (tooltip_key, tooltip_node, 1usize, 2usize),
            (outer_key, outer_node, 0usize, 3usize),
        ];

        rt.finalize_declared_overlays(&declared, &overlay_pending_ranges, &[]);

        let ordered_keys: Vec<u64> = rt.pending.iter().map(|p| p.key).collect();
        assert_eq!(
            ordered_keys,
            vec![0x9001, 0x9003, 0x9002],
            "inner tooltip slot must not be swallowed by outer overlay range and must move to tail"
        );
        assert!(
            rt.tooltip_pending_indices.len() == 1 && rt.tooltip_pending_indices.contains(&2),
            "only the reordered tooltip slot at tail must be tagged in tooltip_pending_indices"
        );
        assert!(
            rt.pending[2].z_base > rt.pending[0].z_base
                && rt.pending[2].z_base > rt.pending[1].z_base,
            "tooltip slot must keep higher Tooltip layer Z than outer overlay slots"
        );
    }

    #[test]
    fn active_preview_content_revision_isolates_overlay_roi_resize_canvas_and_video() {
        use unbound_theme::Token;

        struct SplitFingerprintApp;

        #[derive(Default)]
        struct SplitFingerprintState {
            overlay_color_alt: bool,
        }

        impl Application for SplitFingerprintApp {
            type State = SplitFingerprintState;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                Self::State::default()
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let overlay_fill = if state.overlay_color_alt {
                    u32::from(Token::ERROR.raw())
                } else {
                    u32::from(Token::ACCENT.raw())
                };
                ui.container(
                    0x2301_0001,
                    RawNodeDesc::container().size(800.0, 600.0),
                    |root| {
                        // 左面板静态内容区。
                        root.container(
                            0x2301_0002,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(0.0, 0.0, 400.0, 600.0)
                                .fill(u32::from(Token::SURFACE.raw())),
                            |_| {},
                        );
                        // 右面板静态内容区。
                        root.container(
                            0x2301_0003,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(400.0, 0.0, 400.0, 600.0)
                                .fill(u32::from(Token::SURFACE_RAISED.raw())),
                            |_| {},
                        );
                        // z >= DEFAULT_PRE_OVERLAY_Z_CUTOFF 的浮层卡片覆盖右面板。
                        root.container(
                            0x2301_0004,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(420.0, 40.0, 200.0, 160.0)
                                .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(unbound_gpu::DEFAULT_PRE_OVERLAY_Z_CUTOFF.saturating_add(50))))
                                .fill(overlay_fill),
                            |_| {},
                        );
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(SplitFingerprintApp, Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);

        let left_roi = [0.0, 0.0, 400.0, 600.0];
        let right_roi = [400.0, 0.0, 400.0, 600.0];
        let left_target = ActivePreviewCaptureTarget::new(SnapshotCacheKey::new(1), left_roi);
        let right_target = ActivePreviewCaptureTarget::new(SnapshotCacheKey::new(2), right_roi);

        // 1. z >= 1000 浮层变化不改变内容层指纹。
        let right_rev_before_overlay = rt.compute_active_preview_content_revision(&right_target);
        rt.state_mut().overlay_color_alt = true;
        rt.invalidate();
        let _ = rt.frame(0.016);
        let right_rev_after_overlay = rt.compute_active_preview_content_revision(&right_target);
        assert_eq!(
            right_rev_before_overlay, right_rev_after_overlay,
            "overlay primitive at z >= DEFAULT_PRE_OVERLAY_Z_CUTOFF must not alter content revision"
        );

        // 2. 分屏拖拽改变 roi_logical 量化尺寸（即使整窗 full_viewport 不变）必改指纹。
        let resized_left_target =
            ActivePreviewCaptureTarget::new(SnapshotCacheKey::new(1), [0.0, 0.0, 320.0, 600.0]);
        let left_rev_wide = rt.compute_active_preview_content_revision(&left_target);
        let left_rev_narrow = rt.compute_active_preview_content_revision(&resized_left_target);
        assert_ne!(
            left_rev_wide, left_rev_narrow,
            "changing roi_logical quantized size on split drag must change content revision"
        );

        // 3. CanvasPass 图元按 ROI 相交隔离：左面板画布图元变化不影响右面板静态设置页指纹。
        let make_canvas_prim = |x: f32| GpuPrimitiveInstance {
            local_pos: [x, 40.0],
            size: [80.0, 80.0],
            z_and_opacity: 0xFFFF,
            ..Default::default()
        };
        rt.collector.primitives.insert(0, make_canvas_prim(20.0));
        rt.collector.canvas_primitive_count = 1;
        let left_canvas_rev_0 = rt.compute_active_preview_content_revision(&left_target);
        let right_canvas_rev_0 = rt.compute_active_preview_content_revision(&right_target);

        rt.collector.primitives[0] = make_canvas_prim(140.0);
        let left_canvas_rev_1 = rt.compute_active_preview_content_revision(&left_target);
        let right_canvas_rev_1 = rt.compute_active_preview_content_revision(&right_target);
        assert_ne!(
            left_canvas_rev_0, left_canvas_rev_1,
            "CanvasPass primitive moving inside left ROI must change left content revision"
        );
        assert_eq!(
            right_canvas_rev_0, right_canvas_rev_1,
            "CanvasPass primitive outside right ROI must not alter right content revision"
        );

        // 4. 全局视频帧上传计数仅在 active_playback == true 时合入，不跨面板误触发静态面板。
        let video = rt.asset_hub_mut().create_video_surface();
        let _ = rt.asset_hub_mut().commit_video_surface_slot(
            video,
            55,
            4,
            4,
            unbound_asset::VideoPixelFormat::Nv12,
            4 * 4 * 4,
        );
        let playing_left = left_target.with_active_playback(true);
        let static_right = right_target.with_active_playback(false);
        let left_video_rev_0 = rt.compute_active_preview_content_revision(&playing_left);
        let right_video_rev_0 = rt.compute_active_preview_content_revision(&static_right);

        // 提交一帧真实 NV12 视频并排空上传操作，递增全局 frame_upload_count。
        let nv12_frame = unbound_asset::VideoFramePayload::from_nv12(
            4,
            4,
            unbound_asset::VideoColorSpace::default(),
            16_666,
            vec![128u8; 4 * 4 * 3 / 2],
        )
        .expect("valid 4x4 NV12 video frame");
        rt.asset_hub_mut()
            .submit_video_frame(video, nv12_frame)
            .expect("submit video frame");
        let ops = rt.asset_hub_mut().drain_video_surface_ops(1);
        assert!(
            !ops.is_empty(),
            "draining video surface must emit upload op"
        );
        assert!(
            rt.asset_hub().video_surface_metrics().frame_upload_count > 0,
            "frame_upload_count must increment after draining upload op"
        );
        let left_video_rev_1 = rt.compute_active_preview_content_revision(&playing_left);
        let right_video_rev_1 = rt.compute_active_preview_content_revision(&static_right);
        assert_ne!(
            left_video_rev_0, left_video_rev_1,
            "active_playback target must incorporate video frame_upload_count"
        );
        assert_eq!(
            right_video_rev_0, right_video_rev_1,
            "non-playback peer pane must not be dirtied by global video frame_upload_count"
        );
    }

    #[test]
    fn active_preview_single_target_delegates_compatibly_to_multi_target() {
        struct EmptyApp;
        impl Application for EmptyApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.container(
                    0x2301_0099,
                    RawNodeDesc::container().size(800.0, 600.0),
                    |_| {},
                );
            }
        }

        let mut rt = AppRuntime::new(EmptyApp, Vec2::new(800.0, 600.0));
        let pool = SnapshotCachePool::with_defaults();
        rt.attach_snapshot_cache_pool(pool);

        let key_a = SnapshotCacheKey::new(301);
        let key_b = SnapshotCacheKey::new(302);
        let target_a = ActivePreviewCaptureTarget::new(key_a, [0.0, 0.0, 400.0, 600.0])
            .with_hovering_active_tab(true);
        let target_b = ActivePreviewCaptureTarget::new(key_b, [400.0, 0.0, 400.0, 600.0])
            .with_hovering_active_tab(false);

        // 单目标兼容入口：与多目标存储完全同步。
        rt.set_active_preview_capture_target(Some(target_a));
        assert_eq!(rt.active_preview_capture_target(), Some(target_a));
        assert_eq!(rt.active_preview_capture_targets(), &[target_a]);
        assert!(rt.should_request_redraw_after_snapshot_commit(key_a));
        assert!(rt.has_pending_post_frame_roi_capture_work());

        // 多目标入口：同时覆盖多个可见分屏键并支持按 key 去重。
        rt.set_active_preview_capture_targets([
            target_a,
            target_b,
            target_b.with_hovering_active_tab(true),
        ]);
        assert_eq!(rt.active_preview_capture_targets().len(), 2);
        assert!(rt.should_request_redraw_after_snapshot_commit(key_a));
        assert!(rt.should_request_redraw_after_snapshot_commit(key_b));

        // 传入 None 清空全部目标并停表。
        rt.set_active_preview_capture_target(None);
        assert_eq!(rt.active_preview_capture_target(), None);
        assert!(rt.active_preview_capture_targets().is_empty());
        assert!(!rt.has_pending_post_frame_roi_capture_work());
    }

    #[test]
    fn view_builder_with_opaque_surface_stamps_widgets_and_supports_nesting() {
        const OUTER_PANEL: u64 = 98_100;
        const OUTSIDE_BTN: u64 = 98_101;
        const OPAQUE_BTN: u64 = 98_102;
        const OPAQUE_TEXT: u64 = 98_103;
        const INNER_BTN: u64 = 98_104;
        const AFTER_INNER_BTN: u64 = 98_105;
        const AFTER_OUTER_BTN: u64 = 98_106;

        struct OpaqueSurfaceApp;

        impl Application for OpaqueSurfaceApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let root = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(400.0))
                    .height(Dim::px(320.0));
                ui.container(OUTER_PANEL, root, |ui| {
                    assert!(!ui.in_opaque_surface_scope());
                    ui.button(
                        OUTSIDE_BTN,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Outside"),
                    );

                    ui.with_opaque_surface(|ui| {
                        assert!(ui.in_opaque_surface_scope());
                        ui.button(
                            OPAQUE_BTN,
                            ButtonDesc::new(Rect::new(0.0, 40.0, 120.0, 32.0), "Opaque"),
                        );
                        ui.text(OPAQUE_TEXT, "Opaque label", TextStyle::sized(14.0));
                        ui.with_opaque_surface(|inner| {
                            assert!(inner.in_opaque_surface_scope());
                            inner.button(
                                INNER_BTN,
                                ButtonDesc::new(Rect::new(0.0, 110.0, 120.0, 32.0), "Inner"),
                            );
                        });
                        // 内层退出后外层仍处于作用域内。
                        assert!(ui.in_opaque_surface_scope());
                        ui.button(
                            AFTER_INNER_BTN,
                            ButtonDesc::new(Rect::new(0.0, 150.0, 120.0, 32.0), "After Inner"),
                        );
                    });

                    // 外层退出后准确恢复。
                    assert!(!ui.in_opaque_surface_scope());
                    ui.button(
                        AFTER_OUTER_BTN,
                        ButtonDesc::new(Rect::new(0.0, 190.0, 120.0, 32.0), "After Outer"),
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(OpaqueSurfaceApp, Vec2::new(400.0, 320.0));
        let _ = rt.frame(0.0);

        let flag_bit = unbound_gpu::data::PrimFlags::OPAQUE_SURFACE.bits();
        let span_flag_states = |key: u64| -> Vec<bool> {
            let &(start, end) = rt
                .scene()
                .node_spans
                .get(&key)
                .expect("expected widget node span");
            assert!(
                end > start,
                "expected non-empty primitive span for key {key}"
            );
            rt.scene().primitives[start as usize..end as usize]
                .iter()
                .map(|prim| (((prim.prim_type_and_flags >> 16) as u16) & flag_bit) != 0)
                .collect()
        };

        assert!(span_flag_states(OUTSIDE_BTN).into_iter().all(|f| !f));
        assert!(span_flag_states(OPAQUE_BTN).into_iter().all(|f| f));
        assert!(span_flag_states(OPAQUE_TEXT).into_iter().all(|f| f));
        assert!(span_flag_states(INNER_BTN).into_iter().all(|f| f));
        assert!(span_flag_states(AFTER_INNER_BTN).into_iter().all(|f| f));
        assert!(span_flag_states(AFTER_OUTER_BTN).into_iter().all(|f| !f));
    }

    #[test]
    fn view_builder_with_opaque_surface_restores_scope_on_panic() {
        const INSIDE_BTN: u64 = 98_201;
        const AFTER_BTN: u64 = 98_202;

        struct PanicOpaqueApp;

        impl Application for PanicOpaqueApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let panic_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    ui.with_opaque_surface(|inner| {
                        assert!(inner.in_opaque_surface_scope());
                        inner.button(
                            INSIDE_BTN,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Inside"),
                        );
                        panic!("simulated panic inside ViewBuilder::with_opaque_surface");
                    });
                }));
                assert!(panic_res.is_err());
                assert!(!ui.in_opaque_surface_scope());
                ui.button(
                    AFTER_BTN,
                    ButtonDesc::new(Rect::new(0.0, 40.0, 120.0, 32.0), "After"),
                );
            }
        }

        let mut rt = AppRuntime::new(PanicOpaqueApp, Vec2::new(400.0, 200.0));
        let _ = rt.frame(0.0);

        let flag_bit = unbound_gpu::data::PrimFlags::OPAQUE_SURFACE.bits();
        let inside_span = rt.scene().node_spans[&INSIDE_BTN];
        let after_span = rt.scene().node_spans[&AFTER_BTN];
        assert!(inside_span.1 > inside_span.0);
        assert!(after_span.1 > after_span.0);
        assert!(
            rt.scene().primitives[inside_span.0 as usize..inside_span.1 as usize]
                .iter()
                .all(|prim| (((prim.prim_type_and_flags >> 16) as u16) & flag_bit) != 0)
        );
        assert!(
            rt.scene().primitives[after_span.0 as usize..after_span.1 as usize]
                .iter()
                .all(|prim| (((prim.prim_type_and_flags >> 16) as u16) & flag_bit) == 0)
        );
    }

    #[test]
    fn add_with_layout_auto_wraps_multiline_alert_without_clipping() {
        const ALERT_KEY: u64 = 0xA1E2_7001;
        struct AlertWrapApp;
        impl Application for AlertWrapApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, view: &mut ViewBuilder<'_>) {
                let mut layout = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::AUTO);
                layout.flex_shrink = 0.0;
                let alert = AlertDesc::new(
                    Rect::ZERO,
                    unbound_widgets::Severity::Error,
                    "Network connection failed. Check your proxy settings or try another mirror source.",
                )
                .with_message(
                    "Line 1: connection refused by upstream proxy at 127.0.0.1:7890.\n\
                     Line 2: fallback direct connection timed out after 30 seconds.\n\
                     Line 3: verify TLS certificates, DNS resolution, and mirror availability.",
                );
                view.add_with_layout(ALERT_KEY, layout, alert);
            }
        }

        let mut rt = AppRuntime::new(AlertWrapApp, Vec2::new(360.0, 400.0));
        let _ = rt.frame(0.0);
        let rect = rt
            .context()
            .widget_rect(ALERT_KEY)
            .expect("AlertDesc mounted via add_with_layout must have a layout rect");
        assert!(
            rect.height() > 68.0,
            "multiline AlertDesc mounted via add_with_layout must expand beyond 68px, got {}",
            rect.height()
        );
    }

    #[test]
    fn app_context_exposes_gpu_timing_fields_via_frame_pacing_telemetry() {
        let mut ctx = AppContext::new(Vec2::new(800.0, 600.0));
        let initial = ctx.frame_pacing_telemetry();
        assert_eq!(initial.gpu_frame_ms, None);
        assert_eq!(initial.gpu_blur_pass_ms, None);
        assert!(!initial.gpu_timestamp_supported);
        assert_eq!(initial.gpu_sample_seq, 0);
        assert_eq!(initial.cpu_frame_ms, 0.0);

        let mut pacer = unbound_platform::FramePacer::with_config(
            unbound_platform::FramePacingConfig::default(),
            60.0,
        );
        pacer.record_active_frame_timing(
            1.75,
            Some(unbound_gpu::LightweightGpuTiming {
                frame_ms: 3.25,
                blur_pass_ms: Some(0.9),
                timestamp_query_supported: true,
                sample_seq: 42,
            }),
            true,
        );
        let synced = pacer.telemetry(std::time::Instant::now());
        ctx.sync_frame_pacing_telemetry(synced);
        let readback = ctx.frame_pacing_telemetry();
        assert_eq!(readback.gpu_frame_ms, Some(3.25));
        assert_eq!(readback.gpu_blur_pass_ms, Some(0.9));
        assert!(readback.gpu_timestamp_supported);
        assert_eq!(readback.gpu_sample_seq, 42);
        assert!((readback.cpu_frame_ms - 1.75).abs() < 1e-4);
    }

    #[test]
    fn app_context_exposes_and_syncs_frame_headroom() {
        let mut ctx = AppContext::new(Vec2::new(800.0, 600.0));
        let initial = ctx.frame_headroom();
        assert_eq!(initial.active_frame_seq, 0);
        assert_eq!(initial.gpu_sample_seq, 0);
        assert_eq!(
            initial.cpu_pressure,
            unbound_platform::FramePressureLevel::Healthy
        );
        assert_eq!(
            initial.gpu_pressure,
            unbound_platform::FramePressureLevel::Unavailable
        );
        assert_eq!(initial.bottleneck, unbound_platform::FrameBottleneck::None);
        assert_eq!(
            initial.recommended_gpu_quality_tier,
            unbound_gpu::BlurQualityTier::High
        );

        let mut pacer = unbound_platform::FramePacer::with_config(
            unbound_platform::FramePacingConfig::default(),
            60.0,
        );
        let t0 = std::time::Instant::now();
        for i in 1..=3 {
            pacer.record_active_frame_timing_at(
                t0 + std::time::Duration::from_millis(i * 100),
                2.0,
                Some(unbound_gpu::LightweightGpuTiming {
                    frame_ms: 16.0,
                    blur_pass_ms: Some(5.0),
                    timestamp_query_supported: true,
                    sample_seq: i,
                }),
                true,
            );
        }
        let synced = pacer.frame_headroom(t0 + std::time::Duration::from_millis(300));
        ctx.sync_frame_headroom(synced);
        let readback = ctx.frame_headroom();
        assert_eq!(readback.active_frame_seq, 3);
        assert_eq!(readback.gpu_sample_seq, 3);
        assert_eq!(
            readback.bottleneck,
            unbound_platform::FrameBottleneck::GpuBound
        );
        assert_eq!(
            readback.recommended_gpu_quality_tier,
            unbound_gpu::BlurQualityTier::Medium
        );
        assert_eq!(readback.recent_gpu_stutter_count, 3);
    }

    #[test]
    fn runtime_syncs_drag_guard_config_from_context() {
        struct EmptyApp;
        impl Application for EmptyApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
        }

        let mut rt = AppRuntime::new(EmptyApp, Vec2::new(800.0, 600.0));
        let custom = unbound_workspace::DragGuardConfig::from_preset(
            unbound_workspace::DragGuardPreset::Strict,
        )
        .with_drag_start_dp(12.5)
        .with_enabled(false);
        rt.context_mut().set_drag_guard_config(custom);
        assert_eq!(rt.drag_guard_config(), custom);
        rt.sync_router_context();
        assert_eq!(rt.drag_guard().config(), &custom);
        assert!(!rt.drag_guard().config().enabled());
        assert_eq!(rt.context_mut().take_pending_drag_guard_config(), None);
    }
