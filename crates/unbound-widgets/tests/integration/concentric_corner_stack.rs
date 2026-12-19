//! 向内同心圆角容器几何栈与单次结算集成测试（#2346）。

use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance};
use unbound_math::{Rect, f16};
use unbound_theme::{CornerContext, CornerPreset, CornerRadiusScale, CornerSettings, Token};
use unbound_widgets::draw_list::{Draw2dCommand, emit_draw_list};
use unbound_widgets::{SceneCollector, primitive};

#[test]
fn gpu_abi_sizes_remain_unchanged() {
    assert_eq!(core::mem::size_of::<GpuPrimitiveInstance>(), 64);
    assert_eq!(core::mem::size_of::<GpuClipNode>(), 80);
}

#[test]
fn container_stack_is_orthogonal_to_clip_stack_and_balances_with_closure_and_guard() {
    let mut collector = SceneCollector::default();
    collector.set_corner_context(CornerContext::new(CornerSettings {
        preset: CornerPreset::XiaomiAlive,
        radius_scale: CornerRadiusScale::Generous,
        custom_n: 3.0,
    }));

    let outer = Rect::new(10.0, 20.0, 200.0, 100.0);
    let clip_rect = Rect::new(0.0, 0.0, 120.0, 80.0);

    // 交错 push/pop 裁剪栈与容器圆角栈，二者互不干扰
    let _clip = collector.push_clip(
        GpuClipNode::from_aabb(clip_rect.to_min_max_array()),
        clip_rect,
    );
    let scope = collector.push_container_corner(outer, [8.0; 4]);
    assert_eq!(scope.scaled_radii, [12.0; 4]);
    assert_eq!(collector.current_container_corner(), Some(scope));

    collector.pop_clip();
    assert_eq!(collector.current_container_corner(), Some(scope));

    // Closure 嵌套作用域对称入栈/出栈
    collector.with_container_corner(Rect::new(14.0, 24.0, 192.0, 92.0), [4.0; 4], |c| {
        let inner = c
            .current_container_corner()
            .expect("inner container scope must be active");
        assert_eq!(inner.scaled_radii, [6.0; 4]);
    });
    assert_eq!(collector.current_container_corner(), Some(scope));

    // RAII Guard 析构自动出栈
    {
        let guard = collector.container_corner_guard(Rect::new(20.0, 30.0, 80.0, 40.0), [6.0; 4]);
        let guarded = guard
            .current_container_corner()
            .expect("guard scope must be active");
        assert_eq!(guarded.scaled_radii, [9.0; 4]);
    }
    assert_eq!(collector.current_container_corner(), Some(scope));

    // reset 清空容器栈
    collector.reset(1);
    assert_eq!(collector.current_container_corner(), None);
}

#[test]
fn single_settlement_avoids_double_scaling_preserves_curvature_and_never_sets_exempt() {
    let mut collector = SceneCollector::default();
    let corner_ctx = CornerContext::new(CornerSettings {
        preset: CornerPreset::IosSquircle,
        radius_scale: CornerRadiusScale::Generous,
        custom_n: 3.0,
    });
    collector.set_corner_context(corner_ctx);

    let outer = Rect::new(0.0, 0.0, 200.0, 100.0);
    let first_item = Rect::new(3.0, 3.0, 194.0, 28.0);
    let middle_item = Rect::new(3.0, 36.0, 194.0, 28.0);

    collector.with_container_corner(outer, [8.0; 4], |c| {
        // 贴角首项：R_outer_scaled = 8 * 1.5 = 12.0，gap = (3, 3) => TL/TR = 9.0，BL/BR 回退 4 * 1.5 = 6.0
        let mut first_prim = primitive::surface(first_item, 4.0, Token::ACCENT, 10);
        c.apply_concentric_inner_to_primitive(&mut first_prim, [4.0; 4]);
        assert!(!first_prim.is_corner_exempt());
        assert_eq!(
            f16::unpack_radii(first_prim.corner_radii),
            [9.0, 9.0, 6.0, 6.0]
        );
        assert!((first_prim.corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05);

        // 非贴角中间项：四角全部回退至缩放后的 fallback [6.0; 4]
        let mut mid_prim = primitive::surface(middle_item, 4.0, Token::ACCENT, 11);
        c.apply_concentric_inner_to_primitive(&mut mid_prim, [4.0; 4]);
        assert!(!mid_prim.is_corner_exempt());
        assert_eq!(f16::unpack_radii(mid_prim.corner_radii), [6.0; 4]);
        assert!((mid_prim.corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05);
    });

    // Sharp / None 档位强制归零
    collector.set_corner_context(CornerContext::new(CornerSettings {
        preset: CornerPreset::Sharp,
        radius_scale: CornerRadiusScale::Standard,
        custom_n: 3.0,
    }));
    collector.with_container_corner(outer, [8.0; 4], |c| {
        let mut sharp_prim = primitive::surface(first_item, 4.0, Token::ACCENT, 12);
        c.apply_concentric_inner_to_primitive(&mut sharp_prim, [4.0; 4]);
        assert_eq!(f16::unpack_radii(sharp_prim.corner_radii), [0.0; 4]);
    });
}

#[test]
fn draw_list_solid_rect_rgba_radii_emits_independent_corners_and_clamps_invalid_values() {
    let cmds = vec![Draw2dCommand::solid_rect_rgba_radii(
        Rect::new(4.0, 8.0, 60.0, 30.0),
        [10, 20, 30, 255],
        [5.0, -2.0, f32::NAN, 9.0],
    )];
    let out = emit_draw_list(Rect::new(0.0, 0.0, 100.0, 100.0), &cmds, 100, false);
    assert_eq!(out.primitives.len(), 1);
    assert_eq!(
        f16::unpack_radii(out.primitives[0].corner_radii),
        [5.0, 0.0, 0.0, 9.0]
    );
}
