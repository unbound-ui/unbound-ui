//! lang-allow: 中文标签测试夹具用于验证 DragHudLabels 本地化注入与向后兼容契约
//!
//! `DragHudLabels` 全字段中文/自定义本地化注入、`Default` 英文向后兼容，
//! 以及 `TreeView` 独立 `drop_target` 单行高亮与分隔线/空白命中边界回归测试（工单 #1303，父 Spec #1299）。

use unbound_gpu::PrimType;
use unbound_math::{Rect, Vec2, f16};
use unbound_theme::Token;
use unbound_widgets::{
    ControlState, DRAG_HUD_MAX_WIDTH, DRAG_HUD_MIN_WIDTH, DRAG_HUD_SINGLE_LINE_HEIGHT,
    DRAG_HUD_THREE_LINE_HEIGHT, DRAG_HUD_TWO_LINE_HEIGHT, DRAG_PROXY_DEFAULT_HEIGHT, DockDragProxy,
    DockOverlayTokens, DragFeedbackHudSpec, DragHudLabels, DragHudTokens, DragHudTone,
    ExternalDropHint, PointerPhase, TAB_TEAR_OFF_THRESHOLD, TREE_DIVIDER_HEIGHT, TREE_ROW_COMPACT,
    TabViewEvent, TabsDesc, TabsState, TextCtx, TreeRowIcon, TreeViewDensity, TreeViewDesc,
    TreeViewState, TreeViewTokens, build_drag_hud_layout, build_drag_hud_layout_with_labels,
    emit_drag_feedback_hud_with_text, emit_drag_proxy_with_text, emit_tree_row_with_options,
};
use unbound_workspace::DropEffect;
use unbound_world::virtualize::TreeRow;

/// 构造全 28 个字段均为自定义中文文案的 `DragHudLabels` 夹具。
fn zh_cn_labels() -> DragHudLabels {
    DragHudLabels {
        drop_blocked: "无法投放".to_owned(),
        external_drop_blocked: "禁止拖放到外部应用".to_owned(),
        blocked_by_process: "已被 {process} 拒绝".to_owned(),
        import_blocked: "无法导入".to_owned(),
        effect_drag: "拖拽".to_owned(),
        effect_copy: "复制".to_owned(),
        effect_move: "移动".to_owned(),
        effect_link: "链接".to_owned(),
        single_item: "1 项".to_owned(),
        multiple_items: "{count} 项".to_owned(),
        to_target: "到 {target}".to_owned(),
        to_process: "至 {process}".to_owned(),
        hold_to_confirm: "长按以确认".to_owned(),
        ready_to_drop: "松手立即投放".to_owned(),
        import_named: "导入 {name}".to_owned(),
        import_single_file: "导入 1 个文件".to_owned(),
        import_multiple_files: "导入 {count} 个文件".to_owned(),
        elevated_generic_primary: "松手导入外部文件".to_owned(),
        elevated_generic_secondary: "管理员兼容模式 (WM_DROPFILES)".to_owned(),
        default_tab_intent: "移动标签页".to_owned(),
        blocked_tab_intent: "已阻止：{intent}".to_owned(),
        copy_badge: "+ 复制".to_owned(),
        hint_unpinned: "已取消固定".to_owned(),
        hint_singleton_copy_blocked: "单例页不可复制，已切换为移动".to_owned(),
        hint_alt_nest: "Alt 嵌套".to_owned(),
        hint_ctrl_copy: "Ctrl 复制".to_owned(),
        hint_level_step: "滚轮/方向键切层".to_owned(),
        hint_esc_cancel: "Esc 取消".to_owned(),
        import_folder_named: "文件夹：{name}".to_owned(),
        import_single_folder: "导入 1 个文件夹".to_owned(),
        import_multiple_folders: "{count} 个文件夹".to_owned(),
        import_file_named: "文件：{name}".to_owned(),
        import_mixed_entries: "{folders} 个文件夹、{files} 个文件".to_owned(),
        import_named_more: "{name}（+ 其余 {rest} 项）".to_owned(),
        import_text_preview: "文本：{preview}".to_owned(),
        import_text_generic: "松手导入文本".to_owned(),
        import_url_preview: "链接：{url}".to_owned(),
        import_url_generic: "松手导入链接".to_owned(),
        import_image_sized: "图片 ({width}x{height})".to_owned(),
        import_image_generic: "松手导入图片".to_owned(),
        import_unknown_items: "{count} 个未知项目".to_owned(),
        keep_dragging_to_activate: "继续拖动以激活".to_owned(),
        release_to_cancel: "松开取消".to_owned(),
        hold_to_confirm_destructive: "长按确认高危操作".to_owned(),
    }
}

#[test]
fn drag_hud_default_english_labels_remain_backward_compatible() {
    // 1. 进程内文件拖拽：禁止态、正常动作、计数、目标与长按提示均维持英文基线。
    let blocked = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
        effect: DropEffect::Move,
        item_count: 2,
        target_label: Some("Assets".to_owned()),
        hold_progress: Some(0.5),
        reject_reason: Some("Already in folder".to_owned()),
        guard_state: unbound_workspace::DragGuardVisualState::Armed,
    });
    assert_eq!(blocked.primary_label, "Drop Blocked");
    assert_eq!(
        blocked.secondary_label.as_deref(),
        Some("Already in folder")
    );
    assert_eq!(blocked.tone, DragHudTone::Blocked);
    assert_eq!(blocked.hold_progress, None);

    let holding = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
        effect: DropEffect::Copy,
        item_count: 3,
        target_label: Some("Archive".to_owned()),
        hold_progress: Some(0.4),
        reject_reason: None,
        guard_state: unbound_workspace::DragGuardVisualState::Armed,
    });
    assert_eq!(holding.primary_label, "Copy 3 items to Archive");
    assert_eq!(holding.secondary_label.as_deref(), Some("Hold to confirm"));
    assert_eq!(holding.tone, DragHudTone::Copy);
    assert_eq!(holding.preferred_size.y, DRAG_HUD_TWO_LINE_HEIGHT);

    let ready = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
        effect: DropEffect::Move,
        item_count: 1,
        target_label: None,
        hold_progress: Some(1.0),
        reject_reason: None,
        guard_state: unbound_workspace::DragGuardVisualState::Armed,
    });
    assert_eq!(ready.primary_label, "Move 1 item");
    assert_eq!(ready.secondary_label.as_deref(), Some("Ready to drop"));
    assert_eq!(ready.tone, DragHudTone::Accent);

    // 2. 标签页拖拽默认按键引导与角标维持英文基线。
    let hints = DragFeedbackHudSpec::build_tab_drag_key_hints(true, true, true, false, true);
    assert_eq!(
        hints,
        vec![
            "Unpinned",
            "Alt Nest",
            "Ctrl Copy",
            "Wheel/Arrows Level",
            "Esc Cancel",
        ]
    );
    let tab_layout = build_drag_hud_layout(&DragFeedbackHudSpec::TabDrag {
        intent_label: "   ".to_owned(),
        hierarchy_breadcrumb: vec!["Root".to_owned(), "Editor".to_owned()],
        duplicate_copy: true,
        nest_mode: false,
        blocked: false,
        reject_reason: None,
        key_hints: hints,
    });
    assert_eq!(tab_layout.primary_label, "Move Tab");
    assert_eq!(tab_layout.secondary_label.as_deref(), Some("Root > Editor"));
    assert_eq!(tab_layout.badge_label.as_deref(), Some("+ Copy"));
    assert_eq!(tab_layout.preferred_size.y, DRAG_HUD_THREE_LINE_HEIGHT);
}

#[test]
fn drag_hud_localized_zh_cn_covers_in_app_outbound_inbound_and_tab_specs() {
    let labels = zh_cn_labels();

    // 1. InAppFileDrag：Drop Blocked 完全中文化，彻底消除中英文混杂。
    let blocked = build_drag_hud_layout(
        &DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 4,
            target_label: Some("素材库".to_owned()),
            hold_progress: Some(0.8),
            reject_reason: Some("条目已位于当前目录".to_owned()),
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        }
        .with_labels(labels.clone()),
    );
    assert_eq!(blocked.primary_label, "无法投放");
    assert!(!blocked.primary_label.contains("Drop Blocked"));
    assert_eq!(
        blocked.secondary_label.as_deref(),
        Some("条目已位于当前目录")
    );
    assert_eq!(blocked.tone, DragHudTone::Blocked);
    assert_eq!(blocked.hold_progress, None);

    // 全部 4 种动作词 + 单数边界（0 与 1）+ 复数计数 + 目标模板 + 空白裁剪忽略。
    let effect_cases = [
        (
            DropEffect::None,
            0usize,
            None,
            "拖拽 1 项",
            DragHudTone::Neutral,
        ),
        (
            DropEffect::Copy,
            1usize,
            Some("备份".to_owned()),
            "复制 1 项 到 备份",
            DragHudTone::Copy,
        ),
        (
            DropEffect::Move,
            5usize,
            Some("场景".to_owned()),
            "移动 5 项 到 场景",
            DragHudTone::Accent,
        ),
        (
            DropEffect::Link,
            2usize,
            Some("   ".to_owned()),
            "链接 2 项",
            DragHudTone::Accent,
        ),
    ];
    for (effect, count, target, expected_primary, expected_tone) in effect_cases {
        let layout = build_drag_hud_layout(
            &DragFeedbackHudSpec::InAppFileDrag {
                effect,
                item_count: count,
                target_label: target,
                hold_progress: None,
                reject_reason: Some("   ".to_owned()),
                guard_state: unbound_workspace::DragGuardVisualState::Armed,
            }
            .with_labels(labels.clone()),
        );
        assert_eq!(layout.primary_label, expected_primary);
        assert_eq!(layout.secondary_label, None);
        assert_eq!(layout.tone, expected_tone);
        assert_eq!(layout.preferred_size.y, DRAG_HUD_SINGLE_LINE_HEIGHT);
    }

    // HoldGate 边界值：NaN / 负值归零、超 1.0 钳制为 1.0。
    let hold_nan = build_drag_hud_layout(
        &DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 1,
            target_label: None,
            hold_progress: Some(f32::NAN),
            reject_reason: None,
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        }
        .with_labels(labels.clone()),
    );
    assert_eq!(hold_nan.hold_progress, Some(0.0));
    assert_eq!(hold_nan.secondary_label.as_deref(), Some("长按以确认"));

    let hold_over = build_drag_hud_layout(
        &DragFeedbackHudSpec::InAppFileDrag {
            effect: DropEffect::Move,
            item_count: 1,
            target_label: None,
            hold_progress: Some(1.75),
            reject_reason: None,
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        }
        .with_labels(labels.clone()),
    );
    assert_eq!(hold_over.hold_progress, Some(1.0));
    assert_eq!(hold_over.secondary_label.as_deref(), Some("松手立即投放"));

    // 2. OutboundExternalDrag：具名进程阻断、匿名阻断、正常外拖。
    let out_blocked_named = build_drag_hud_layout(
        &DragFeedbackHudSpec::OutboundExternalDrag {
            effect: DropEffect::Copy,
            item_count: 2,
            target_process: Some("explorer.exe".to_owned()),
            blocked: true,
            reject_reason: Some("目标进程权限更高".to_owned()),
        }
        .with_labels(labels.clone()),
    );
    assert_eq!(out_blocked_named.primary_label, "已被 explorer.exe 拒绝");
    assert_eq!(
        out_blocked_named.secondary_label.as_deref(),
        Some("目标进程权限更高")
    );
    assert_eq!(out_blocked_named.tone, DragHudTone::Blocked);

    let out_blocked_anon = build_drag_hud_layout(
        &DragFeedbackHudSpec::OutboundExternalDrag {
            effect: DropEffect::None,
            item_count: 1,
            target_process: None,
            blocked: false,
            reject_reason: None,
        }
        .with_labels(labels.clone()),
    );
    assert_eq!(out_blocked_anon.primary_label, "禁止拖放到外部应用");
    assert_eq!(out_blocked_anon.tone, DragHudTone::Blocked);

    let out_ok = build_drag_hud_layout(
        &DragFeedbackHudSpec::OutboundExternalDrag {
            effect: DropEffect::Move,
            item_count: 3,
            target_process: Some("blender.exe".to_owned()),
            blocked: false,
            reject_reason: None,
        }
        .with_labels(labels.clone()),
    );
    assert_eq!(out_ok.primary_label, "移动 3 项 至 blender.exe");
    assert_eq!(out_ok.tone, DragHudTone::Accent);

    // 3. InboundExternalDrag：禁止导入、单具名、单匿名、多文件、管理员通用导入。
    let in_blocked = build_drag_hud_layout(
        &DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ElevatedGenericImport,
            effect: DropEffect::Copy,
            target_label: None,
            reject_reason: Some("只读目录".to_owned()),
        }
        .with_labels(labels.clone()),
    );
    assert_eq!(in_blocked.primary_label, "无法导入");
    assert_eq!(in_blocked.secondary_label.as_deref(), Some("只读目录"));

    let in_named = build_drag_hud_layout(
        &DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ExactCount {
                item_count: 1,
                primary_name: Some("hero.png".to_owned()),
            },
            effect: DropEffect::Copy,
            target_label: Some("贴图".to_owned()),
            reject_reason: None,
        }
        .with_labels(labels.clone()),
    );
    assert_eq!(in_named.primary_label, "导入 hero.png");
    assert_eq!(in_named.secondary_label.as_deref(), Some("贴图"));
    assert_eq!(in_named.tone, DragHudTone::Copy);

    let in_single_anon = build_drag_hud_layout(
        &DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ExactCount {
                item_count: 0,
                primary_name: Some("   ".to_owned()),
            },
            effect: DropEffect::Move,
            target_label: None,
            reject_reason: None,
        }
        .with_labels(labels.clone()),
    );
    assert_eq!(in_single_anon.primary_label, "导入 1 个文件");

    let in_multi = build_drag_hud_layout(
        &DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ExactCount {
                item_count: 7,
                primary_name: Some("ignored.png".to_owned()),
            },
            effect: DropEffect::Copy,
            target_label: None,
            reject_reason: None,
        }
        .with_labels(labels.clone()),
    );
    assert_eq!(in_multi.primary_label, "导入 7 个文件");

    let in_elevated = build_drag_hud_layout(
        &DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ElevatedGenericImport,
            effect: DropEffect::Copy,
            target_label: None,
            reject_reason: None,
        }
        .with_labels(labels.clone()),
    );
    assert_eq!(in_elevated.primary_label, "松手导入外部文件");
    assert_eq!(
        in_elevated.secondary_label.as_deref(),
        Some("管理员兼容模式 (WM_DROPFILES)")
    );

    // 4. TabDrag：空意图、阻断态、复制角标、按键引导（含单例不可复制抑制 Ctrl 复制）。
    let zh_hints_singleton = DragFeedbackHudSpec::build_tab_drag_key_hints_with_labels(
        true, true, true, true, true, &labels,
    );
    assert_eq!(
        zh_hints_singleton,
        vec![
            "已取消固定",
            "单例页不可复制，已切换为移动",
            "Alt 嵌套",
            "滚轮/方向键切层",
            "Esc 取消",
        ]
    );

    let zh_tab = DragFeedbackHudSpec::tab_drag("")
        .with_labels(labels.clone())
        .with_key_hints(zh_hints_singleton);
    let zh_tab_layout = build_drag_hud_layout(&zh_tab);
    assert_eq!(zh_tab_layout.primary_label, "移动标签页");
    assert_eq!(
        zh_tab_layout.key_hints_label.as_deref(),
        Some("已取消固定 · 单例页不可复制，已切换为移动 · Alt 嵌套 · 滚轮/方向键切层 · Esc 取消")
    );
    assert!(
        zh_tab_layout.preferred_size.x >= DRAG_HUD_MIN_WIDTH
            && zh_tab_layout.preferred_size.x <= DRAG_HUD_MAX_WIDTH
    );

    let zh_tab_blocked = build_drag_hud_layout(
        &DragFeedbackHudSpec::TabDrag {
            intent_label: "右侧分屏".to_owned(),
            hierarchy_breadcrumb: vec![],
            duplicate_copy: true,
            nest_mode: true,
            blocked: true,
            reject_reason: None,
            key_hints: vec![],
        }
        .with_labels(labels),
    );
    assert_eq!(zh_tab_blocked.primary_label, "已阻止：右侧分屏");
    assert_eq!(zh_tab_blocked.badge_label.as_deref(), Some("+ 复制"));
    assert_eq!(zh_tab_blocked.tone, DragHudTone::Blocked);
}

#[test]
fn drag_hud_with_labels_overwrites_without_nesting_and_explicit_labels_take_precedence() {
    let labels_a = DragHudLabels {
        drop_blocked: "A Blocked".to_owned(),
        ..DragHudLabels::default()
    };
    let labels_b = zh_cn_labels();

    let base = DragFeedbackHudSpec::InAppFileDrag {
        effect: DropEffect::Move,
        item_count: 1,
        target_label: None,
        hold_progress: None,
        reject_reason: Some("reason".to_owned()),
        guard_state: unbound_workspace::DragGuardVisualState::Armed,
    };

    // 重复调用 with_labels 必须扁平覆写而不产生双层 Localized 嵌套。
    let localized = base
        .clone()
        .with_labels(labels_a.clone())
        .with_labels(labels_b.clone());
    assert_eq!(localized.inner_spec(), &base);
    assert_eq!(localized.labels(), Some(&labels_b));
    assert_eq!(build_drag_hud_layout(&localized).primary_label, "无法投放");

    // build_drag_hud_layout_with_labels 显式传入的 labels 必须优先于 spec 内嵌标签。
    let overridden = build_drag_hud_layout_with_labels(&localized, &labels_a);
    assert_eq!(overridden.primary_label, "A Blocked");

    // 图元发射通道在消费 Localized 规格时输出非空图元且色调为 Blocked。
    let rect = Rect::new(0.0, 0.0, 220.0, DRAG_HUD_TWO_LINE_HEIGHT);
    let out = emit_drag_feedback_hud_with_text(
        &localized,
        rect,
        DragHudTokens::standard(),
        &[],
        &[],
        None,
        10,
    );
    assert!(!out.primitives.is_empty());
    assert!(out.primitives.iter().any(|p| {
        p.fill_token_or_uv == u32::from(DragHudTokens::standard().blocked_accent.raw())
    }));
}

fn build_sample_tree() -> TreeViewState {
    let mut st = TreeViewState::new(TREE_ROW_COMPACT);
    let roots = [
        TreeRow::new(10, 0, true),
        TreeRow::new(20, 0, false),
        TreeRow::new(30, 0, false),
        TreeRow::new(40, 0, false),
    ];
    st.rebuild(&roots, |_| Vec::new());
    st
}

#[test]
fn tree_view_drop_target_isolation_switching_and_clearing_leave_zero_ghosting() {
    let mut st = build_sample_tree();
    let desc =
        TreeViewDesc::new(Rect::new(0.0, 0.0, 260.0, 240.0)).with_density(TreeViewDensity::Compact);
    let tokens = TreeViewTokens::navigation_pane();

    // 预置独立的 selected / hovered / context_target。
    st.select(10, false);
    st.hovered = Some(20);
    st.set_context_target(Some(30));

    let rows = st.rows(&desc);
    assert_eq!(rows.len(), 4);

    // 记录未设置 drop_target 时的空闲基线图元。
    let idle_primitives: Vec<_> = rows
        .iter()
        .map(|r| {
            emit_tree_row_with_options(
                &desc,
                r,
                TreeRowIcon::None,
                st.row_options(r.row.id),
                st.selected.contains(&r.row.id),
                ControlState {
                    selected: st.selected.contains(&r.row.id),
                    phase: if st.hovered == Some(r.row.id) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::default()
                    },
                    ..ControlState::default()
                },
                &[],
                tokens,
            )
            .primitives
        })
        .collect();

    // 1. 命中第 4 行（id=40）：不得污染 selected / hovered / context_target。
    assert_eq!(st.drop_target_at(&desc, rows[3].rect.center()), Some(40));
    assert_eq!(st.drop_target(), Some(40));
    assert!(st.is_drop_target(40));
    assert!(st.selected.contains(&10) && st.selected.len() == 1);
    assert_eq!(st.hovered, Some(20));
    assert_eq!(st.context_target(), Some(30));

    let row40_highlighted = emit_tree_row_with_options(
        &desc,
        &rows[3],
        TreeRowIcon::None,
        st.row_options(40),
        false,
        ControlState::default(),
        &[],
        tokens,
    );
    assert_eq!(row40_highlighted.primitives[0].border_width, 0);
    let drop_outline = row40_highlighted
        .primitives
        .iter()
        .find(|p| p.prim_type() == PrimType::Stroke)
        .expect("drop target outset outline");
    assert_eq!(
        drop_outline.border_token_or_tex,
        u32::from(tokens.drop_target_border.raw())
    );
    assert_eq!(drop_outline.border_width, f16::f32_to_f16(2.0));
    assert!((drop_outline.opacity() - 1.0).abs() < 0.01);
    assert!(row40_highlighted.primitives.iter().any(|p| {
        p.prim_type() == PrimType::RoundedRect
            && p.fill_token_or_uv == u32::from(tokens.drop_target_fill.raw())
            && (p.opacity() - 0.14).abs() < 0.02
    }));

    // 2. 切换目标至第 2 行（id=20）：原目标 row 40 必须逐字节恢复空闲态，无任何残影。
    assert_eq!(st.drop_target_at(&desc, rows[1].rect.center()), Some(20));
    assert_eq!(st.drop_target(), Some(20));
    assert!(!st.is_drop_target(40));
    assert!(!st.row_options(40).drop_target);

    let row40_after_switch = emit_tree_row_with_options(
        &desc,
        &rows[3],
        TreeRowIcon::None,
        st.row_options(40),
        false,
        ControlState::default(),
        &[],
        tokens,
    );
    assert_eq!(row40_after_switch.primitives, idle_primitives[3]);

    // 3. 清除目标后，row 20 也必须逐字节恢复初始（hovered）基线图元，无残影。
    st.clear_drop_target();
    assert_eq!(st.drop_target(), None);
    let row20_after_clear = emit_tree_row_with_options(
        &desc,
        &rows[1],
        TreeRowIcon::None,
        st.row_options(20),
        false,
        ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        },
        &[],
        tokens,
    );
    assert_eq!(row20_after_clear.primitives, idle_primitives[1]);
    assert!(st.selected.contains(&10));
    assert_eq!(st.hovered, Some(20));
    assert_eq!(st.context_target(), Some(30));

    // 4. 即使直接通过 TreeViewDesc::with_drop_target 传入，未命中行不受影响，清除后同样逐字节一致。
    let desc_with_target = desc.clone().with_drop_target(Some(10));
    let row10_selected_and_drop = emit_tree_row_with_options(
        &desc_with_target,
        &rows[0],
        TreeRowIcon::None,
        st.row_options(10),
        true,
        ControlState {
            selected: true,
            ..ControlState::default()
        },
        &[],
        tokens,
    );
    assert_eq!(
        row10_selected_and_drop.primitives[0].fill_token_or_uv,
        u32::from(tokens.row_selected.raw())
    );
    assert_eq!(row10_selected_and_drop.primitives[0].border_width, 0);
    assert!(row10_selected_and_drop.primitives.iter().any(|p| {
        p.prim_type() == PrimType::Stroke
            && p.border_token_or_tex == u32::from(tokens.drop_target_border.raw())
            && (p.opacity() - 1.0).abs() < 0.01
    }));
    assert!(row10_selected_and_drop.primitives.iter().any(|p| {
        (p.size[0] - 3.0).abs() < 0.01 && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
    }));
}

#[test]
fn tree_view_drop_target_at_returns_none_on_divider_blank_area_and_outside_viewport() {
    let mut st = build_sample_tree();
    // 在第 3 行（id=30）前插入独立 14px 分区分隔线。
    st.set_row_divider_before(30, true);
    let desc = TreeViewDesc::new(Rect::new(10.0, 20.0, 240.0, 260.0))
        .with_density(TreeViewDensity::Compact);

    let rows = st.rows(&desc);
    assert_eq!(rows.len(), 4);
    // 验证 row 20 与 row 30 之间存在精确的 TREE_DIVIDER_HEIGHT（14px）空隙。
    let gap = rows[2].rect.origin.y - rows[1].rect.max().y;
    assert!(
        (gap - TREE_DIVIDER_HEIGHT).abs() < 0.01,
        "expected {TREE_DIVIDER_HEIGHT}px divider band, got {gap}"
    );

    // 先命中 row 20 建立有效 drop_target。
    assert_eq!(st.drop_target_at(&desc, rows[1].rect.center()), Some(20));
    assert_eq!(st.drop_target(), Some(20));

    // 1. 指针落入分隔线带中点：必须返回 None 并立即清空旧 drop_target。
    let divider_mid = Vec2::new(
        desc.rect.center().x,
        rows[1].rect.max().y + TREE_DIVIDER_HEIGHT * 0.5,
    );
    assert_eq!(st.drop_target_at(&desc, divider_mid), None);
    assert_eq!(st.drop_target(), None);

    // 2. 指针落入分隔线之后被下移的 row 30 几何中心：精确命中 30。
    assert_eq!(st.drop_target_at(&desc, rows[2].rect.center()), Some(30));
    assert_eq!(st.drop_target(), Some(30));

    // 3. 指针落入最后一行下方的树内空白区：返回 None 并清空 drop_target。
    let blank_below = Vec2::new(desc.rect.center().x, rows[3].rect.max().y + 12.0);
    assert!(desc.rect.contains_point(blank_below));
    assert_eq!(st.drop_target_at(&desc, blank_below), None);
    assert_eq!(st.drop_target(), None);

    // 4. 指针落入视口外四侧边界：全部返回 None 并清空 drop_target。
    st.set_drop_target(Some(10));
    for outside in [
        Vec2::new(desc.rect.origin.x - 1.0, rows[0].rect.center().y),
        Vec2::new(desc.rect.max().x + 1.0, rows[0].rect.center().y),
        Vec2::new(desc.rect.center().x, desc.rect.origin.y - 1.0),
        Vec2::new(desc.rect.center().x, desc.rect.max().y + 1.0),
    ] {
        st.set_drop_target(Some(10));
        assert_eq!(st.drop_target_at(&desc, outside), None);
        assert_eq!(st.drop_target(), None);
    }
}

#[test]
fn cjk_drag_proxy_and_hud_zero_vertical_clipping_across_44dp_56dp_and_compact_viewports() {
    let mut engine = unbound_text::TextEngine::new();
    let mut cache = unbound_text::GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };

    // 1. CJK 多行反馈胶囊：首选高度、56dp（折叠按键提示）、44dp（仅主行）与 28dp 紧凑视口均零裁切。
    let labels = zh_cn_labels();
    let hud_spec = DragFeedbackHudSpec::TabDrag {
        intent_label: "拖放到目标素材库".to_owned(), // lang-ok: CJK layout test fixture
        hierarchy_breadcrumb: vec!["主工作区".to_owned(), "纹理目录".to_owned()], // lang-ok: CJK layout test fixture
        duplicate_copy: true,
        nest_mode: false,
        blocked: false,
        reject_reason: None,
        key_hints: DragFeedbackHudSpec::build_tab_drag_key_hints_with_labels(
            true, true, false, false, false, &labels,
        ),
    }
    .with_labels(labels);
    let hud_layout = build_drag_hud_layout(&hud_spec);
    assert_eq!(hud_layout.preferred_size.y, DRAG_HUD_THREE_LINE_HEIGHT);

    let mut counts = Vec::new();
    for height in [hud_layout.preferred_size.y, 56.0, 44.0, 28.0] {
        let rect = Rect::new(0.0, 0.0, hud_layout.preferred_size.x, height);
        let out = emit_drag_feedback_hud_with_text(
            &hud_spec,
            rect,
            DragHudTokens::standard(),
            &[],
            &[],
            Some(&mut text_ctx),
            900,
        );
        let glyphs: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .collect();
        assert!(
            !glyphs.is_empty(),
            "HUD at {height}dp must keep primary text"
        );
        for g in &glyphs {
            assert!(
                g.local_pos[1] >= rect.origin.y - 0.5
                    && g.local_pos[1] + g.size[1] <= rect.max().y + 0.5,
                "HUD CJK glyph at {height}dp [{}, {}] clipped outside [{}, {}]",
                g.local_pos[1],
                g.local_pos[1] + g.size[1],
                rect.origin.y,
                rect.max().y
            );
        }
        counts.push(glyphs.len());
    }
    // 逐级折叠验证：首选高度 > 56dp（折叠按键行）> 44dp（再折叠次级行）。
    assert!(
        counts[0] > counts[1],
        "56dp should fold key hints row: {counts:?}"
    );
    assert!(
        counts[1] > counts[2],
        "44dp should fold secondary row: {counts:?}"
    );

    // 2. CJK 拖拽代理：充裕视口自动撑高，56dp 完整两行，44dp 与 28dp 折叠次要提示行且零裁切。
    let proxy = DockDragProxy::new("属性检查器面板", Vec2::new(20.0, 20.0)) // lang-ok: CJK layout test fixture
        .with_badge("2 项") // lang-ok: CJK layout test fixture
        .with_hint("拖放到目标容器") // lang-ok: CJK layout test fixture
        .with_size(Vec2::new(220.0, 44.0));
    assert_eq!(
        DockDragProxy::new("A", Vec2::ZERO).size.y,
        DRAG_PROXY_DEFAULT_HEIGHT
    );

    let spacious_out = emit_drag_proxy_with_text(
        &proxy,
        Rect::new(0.0, 0.0, 800.0, 600.0),
        DockOverlayTokens::standard(),
        &[],
        Some(&mut text_ctx),
        800,
    );
    let spacious_card = spacious_out
        .surfaces
        .first()
        .expect("drag proxy must emit acrylic overlay surface")
        .rect;
    assert!(spacious_card.size.y > 44.0);
    let spacious_glyph_count = spacious_out
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Glyph)
        .count();
    assert!(spacious_glyph_count > 0);

    for vp_h in [56.0, 44.0, 28.0] {
        let out = emit_drag_proxy_with_text(
            &proxy,
            Rect::new(0.0, 0.0, 260.0, vp_h),
            DockOverlayTokens::standard(),
            &[],
            Some(&mut text_ctx),
            800,
        );
        let card = out
            .surfaces
            .first()
            .expect("drag proxy must emit acrylic overlay surface")
            .rect;
        let top = card.origin.y;
        let bot = card.max().y;
        let glyphs: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .collect();
        assert!(
            !glyphs.is_empty(),
            "proxy at {vp_h}dp must keep primary text"
        );
        for g in &glyphs {
            assert!(
                g.local_pos[1] >= top - 0.5 && g.local_pos[1] + g.size[1] <= bot + 0.5,
                "proxy CJK glyph at {vp_h}dp [{}, {}] clipped outside [{}, {}]",
                g.local_pos[1],
                g.local_pos[1] + g.size[1],
                top,
                bot
            );
        }
        if vp_h <= 44.0 {
            assert!(
                glyphs.len() < spacious_glyph_count,
                "proxy at {vp_h}dp must fold secondary hint row ({} vs {})",
                glyphs.len(),
                spacious_glyph_count
            );
        }
    }
}

#[test]
fn tab_view_realtime_tear_off_threshold_crossed_event_and_release_compatibility() {
    let desc = TabsDesc::new(
        Rect::new(0.0, 0.0, 420.0, 40.0),
        &["Alpha", "Beta", "Gamma"],
    );
    let mut state = TabsState::new(0);
    let bounds = Some(Rect::new(0.0, 0.0, 800.0, 600.0));

    let press_pos = desc.tab_rect(0, 0.0).center();
    assert!(matches!(
        desc.handle_pointer_press(&mut state, press_pos),
        Some(TabViewEvent::Selected { id: 1, index: 0 })
    ));

    // 36dp 阈值内移动不发射脱离事件。
    let within = Vec2::new(
        press_pos.x,
        desc.rect.max().y + TAB_TEAR_OFF_THRESHOLD - 1.0,
    );
    assert_eq!(desc.handle_pointer_move(&mut state, within, bounds), None);

    // 越过 36dp 阈值瞬间立即发射 TearOffThresholdCrossed。
    let beyond = Vec2::new(
        press_pos.x,
        desc.rect.max().y + TAB_TEAR_OFF_THRESHOLD + 1.0,
    );
    assert_eq!(
        desc.handle_pointer_move(&mut state, beyond, bounds),
        Some(TabViewEvent::TearOffThresholdCrossed {
            id: 1,
            index: 0,
            pos_logical: beyond,
        })
    );

    // 仍在阈值外继续拖动时不重复发射，松手时兼容发射 TearOffRequested。
    let beyond_more = Vec2::new(press_pos.x + 20.0, beyond.y + 30.0);
    assert_eq!(
        desc.handle_pointer_move(&mut state, beyond_more, bounds),
        None
    );
    assert_eq!(
        desc.handle_pointer_release(&mut state, beyond_more, (10, 20), Some((800, 600)), 1.0),
        Some(TabViewEvent::TearOffRequested {
            id: 1,
            index: 0,
            screen_pos: [
                10 + beyond_more.x.round() as i32,
                20 + beyond_more.y.round() as i32,
            ],
        })
    );
}

#[test]
fn external_drop_hint_semantic_variants_cover_zero_ms_probing_and_utf8_truncation() {
    // 1. 本地文件 0-ms 首帧（probing = true）：展示首项文件名 + 余项计数，不误标文件/文件夹。
    let probing_multi = build_drag_hud_layout(&DragFeedbackHudSpec::InboundExternalDrag {
        hint: ExternalDropHint::LocalFiles {
            item_count: 4,
            primary_name: Some("report.pdf".to_owned()),
            directory_count: 0,
            file_count: 0,
            unknown_count: 4,
            probing: true,
        },
        effect: DropEffect::Copy,
        target_label: Some("Workspace".to_owned()),
        reject_reason: None,
    });
    assert_eq!(probing_multi.primary_label, "report.pdf (+3 more)");
    assert_eq!(probing_multi.secondary_label.as_deref(), Some("Workspace"));
    assert_eq!(probing_multi.tone, DragHudTone::Copy);

    // 2. 异步探测完成后：单文件夹、单文件、混合列表精确升级。
    let probed_folder = build_drag_hud_layout(&DragFeedbackHudSpec::InboundExternalDrag {
        hint: ExternalDropHint::LocalFiles {
            item_count: 1,
            primary_name: Some("Assets".to_owned()),
            directory_count: 1,
            file_count: 0,
            unknown_count: 0,
            probing: false,
        },
        effect: DropEffect::Copy,
        target_label: None,
        reject_reason: None,
    });
    assert_eq!(probed_folder.primary_label, "Folder: Assets");

    let probed_mixed = build_drag_hud_layout(&DragFeedbackHudSpec::InboundExternalDrag {
        hint: ExternalDropHint::LocalFiles {
            item_count: 5,
            primary_name: Some("Docs".to_owned()),
            directory_count: 2,
            file_count: 3,
            unknown_count: 0,
            probing: false,
        },
        effect: DropEffect::Copy,
        target_label: None,
        reject_reason: None,
    });
    assert_eq!(probed_mixed.primary_label, "2 folders, 3 files");

    // 3. 虚拟文件零 I/O 目录位语义。
    let virtual_mixed = build_drag_hud_layout(&DragFeedbackHudSpec::InboundExternalDrag {
        hint: ExternalDropHint::VirtualFiles {
            item_count: 3,
            primary_name: Some("archive".to_owned()),
            directory_count: 1,
            file_count: 2,
        },
        effect: DropEffect::Copy,
        target_label: None,
        reject_reason: None,
    });
    assert_eq!(virtual_mixed.primary_label, "1 folders, 2 files");

    // 4. Text 多字节 UTF-8（中文 + Emoji）首行安全截断，永不 panic。
    let long_cjk = "\n  🚀这是一段包含多字节中文字符与表情符号的超长外部拖拽文本内容需要安全截断  \n第二行忽略";
    let text_layout = build_drag_hud_layout(&DragFeedbackHudSpec::InboundExternalDrag {
        hint: ExternalDropHint::Text {
            preview: long_cjk.to_owned(),
        },
        effect: DropEffect::Copy,
        target_label: None,
        reject_reason: None,
    });
    assert!(text_layout.primary_label.starts_with("Text: 🚀"));
    assert!(text_layout.primary_label.ends_with("..."));
    assert!(!text_layout.primary_label.contains("第二行"));

    // 5. URL 与 Image 语义预览。
    let url_layout = build_drag_hud_layout(&DragFeedbackHudSpec::InboundExternalDrag {
        hint: ExternalDropHint::Url {
            summary: "example.com/docs/guide".to_owned(),
        },
        effect: DropEffect::Link,
        target_label: None,
        reject_reason: None,
    });
    assert_eq!(url_layout.primary_label, "Link: example.com/docs/guide");

    let img_layout = build_drag_hud_layout(&DragFeedbackHudSpec::InboundExternalDrag {
        hint: ExternalDropHint::Image {
            width: Some(1920),
            height: Some(1080),
            label: Some("image/png".to_owned()),
        },
        effect: DropEffect::Copy,
        target_label: None,
        reject_reason: None,
    });
    assert_eq!(img_layout.primary_label, "Image (1920x1080)");
    assert_eq!(img_layout.secondary_label.as_deref(), Some("image/png"));
}

#[test]
fn drag_hud_and_dock_proxy_emit_acrylic_surface_chrome_and_non_empty_backdrops() {
    use unbound_widgets::SceneCollector;
    use unbound_widgets::overlay::{ACRYLIC_OVERLAY_RADIUS, ACRYLIC_OVERLAY_SHADOW};

    let hud_spec = DragFeedbackHudSpec::InboundExternalDrag {
        hint: ExternalDropHint::LocalFiles {
            item_count: 2,
            primary_name: Some("readme.md".to_owned()),
            directory_count: 0,
            file_count: 2,
            unknown_count: 0,
            probing: false,
        },
        effect: DropEffect::Copy,
        target_label: None,
        reject_reason: None,
    };
    let hud_out = emit_drag_feedback_hud_with_text(
        &hud_spec,
        Rect::new(20.0, 20.0, 220.0, DRAG_HUD_SINGLE_LINE_HEIGHT),
        DragHudTokens::standard(),
        &[],
        &[],
        None,
        60_100,
    );
    assert_eq!(hud_out.surfaces.len(), 1);
    assert_eq!(
        hud_out.surfaces[0].corner_radii,
        [ACRYLIC_OVERLAY_RADIUS; 4]
    );
    assert!((hud_out.surfaces[0].elevation_shadow - ACRYLIC_OVERLAY_SHADOW).abs() < 1e-4);

    let mut hud_collector = SceneCollector::new(1);
    hud_collector.push(7001, hud_out);
    assert!(!hud_collector.backdrops.is_empty());

    let proxy = DockDragProxy::new("Inspector", Vec2::new(60.0, 40.0));
    let proxy_out = emit_drag_proxy_with_text(
        &proxy,
        Rect::new(0.0, 0.0, 400.0, 300.0),
        DockOverlayTokens::standard(),
        &[],
        None,
        60_200,
    );
    assert_eq!(proxy_out.surfaces.len(), 1);
    assert_eq!(
        proxy_out.surfaces[0].corner_radii,
        [ACRYLIC_OVERLAY_RADIUS; 4]
    );
    assert!((proxy_out.surfaces[0].elevation_shadow - ACRYLIC_OVERLAY_SHADOW).abs() < 1e-4);

    let mut proxy_collector = SceneCollector::new(1);
    proxy_collector.push(7002, proxy_out);
    assert!(!proxy_collector.backdrops.is_empty());
}
