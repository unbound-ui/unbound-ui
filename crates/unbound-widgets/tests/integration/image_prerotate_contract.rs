//! `ImageDesc` 顺时针 90° 预旋转零拷贝 UV 旋正契约回归测试（#645）。
//!
//! 覆盖以下公开契约与防缺陷守卫：
//! 1. `pre_rotated_cw90 = false / true` 的 `IMAGE_FLAG_ROTATE_CCW90` 标志位设置且不污染通道/滤波位；
//! 2. 与 `uber.frag` 等价的四角非对称 UV 映射校验：堵住竖图躺平、水平/垂直镜像、转置、180° 倒置与错向旋转；
//! 3. `Contain`、`Cover`、`Fill` 三种填充模式下的逻辑宽高比目标矩形与精确 UV 裁剪映射；
//! 4. 非对称 `sample_uv` 与共享图集子区域（`ImageAssetResolver` + `ResolvedImage::uv` / `rotate_ccw90`）组合映射。

use unbound_asset::AssetId;
use unbound_gpu::data::{
    ExternalTextureFilter, GpuPayload, IMAGE_FLAG_DISABLE_ALPHA, IMAGE_FLAG_ROTATE_CCW90,
    ImageChannelMask, PrimType,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::ControlState;
use unbound_widgets::image::{
    ImageAssetResolver, ImageDesc, ObjectFit, ResolvedImage, emit_image, emit_image_with_assets,
};

const EPS: f32 = 1e-5;

/// 与 `uber.frag` 完全一致的片元着色器 UV 还原公式。
///
/// 给定屏幕四边形局部归一化坐标 `tile = (tx, ty)`（左上 `(0,0)`、右上 `(1,0)`、右下 `(1,1)`、左下 `(0,1)`），
/// 计算最终采样纹理物理坐标 `(u, v)`。
fn eval_shader_uv(payload: &GpuPayload, tile: [f32; 2]) -> [f32; 2] {
    let sample_tile = if payload.image_rotate_ccw90() {
        [1.0 - tile[1], tile[0]]
    } else {
        tile
    };
    [
        payload.p0[0] + (payload.p1[0] - payload.p0[0]) * sample_tile[0],
        payload.p0[1] + (payload.p1[1] - payload.p0[1]) * sample_tile[1],
    ]
}

fn assert_uv_near(actual: [f32; 2], expected: [f32; 2], label: &str) {
    assert!(
        (actual[0] - expected[0]).abs() <= EPS && (actual[1] - expected[1]).abs() <= EPS,
        "{label}: expected UV {expected:?}, got {actual:?}"
    );
}

fn assert_rect_near(actual_pos: [f32; 2], actual_size: [f32; 2], expected: Rect, label: &str) {
    assert!(
        (actual_pos[0] - expected.origin.x).abs() <= 1e-3
            && (actual_pos[1] - expected.origin.y).abs() <= 1e-3
            && (actual_size[0] - expected.width()).abs() <= 1e-3
            && (actual_size[1] - expected.height()).abs() <= 1e-3,
        "{label}: expected rect {expected:?}, got pos={actual_pos:?} size={actual_size:?}"
    );
}

/// 顺时针 90° 预旋转存储的物理 UV 坐标：逻辑点 `(lx, ly)` 存储在物理 `(1 - ly, lx)`。
fn cw90_stored_uv(lx: f32, ly: f32) -> [f32; 2] {
    [1.0 - ly, lx]
}

struct StaticResolver {
    target: AssetId,
    resolved: ResolvedImage,
}

impl ImageAssetResolver for StaticResolver {
    fn resolve(&self, id: AssetId) -> Option<ResolvedImage> {
        (id == self.target).then_some(self.resolved)
    }
}

#[test]
fn pre_rotated_cw90_four_corners_in_fill_and_contain_preserve_portrait_aspect() {
    // 竖图逻辑尺寸 600×1200（宽高比 1:2）放入横向容器 800×400。
    let box_rect = Rect::new(10.0, 20.0, 800.0, 400.0);
    let portrait_logical = Vec2::new(600.0, 1200.0);

    // 1. Contain + pre_rotated_cw90 = false（基线）
    let desc_normal = ImageDesc::new(box_rect, portrait_logical, 7).with_fit(ObjectFit::Contain);
    assert!(!desc_normal.pre_rotated_cw90);
    let out_normal = emit_image(1, &desc_normal, ControlState::default());
    assert_eq!(out_normal.primitives[0].prim_type(), PrimType::Image);
    let pl_normal = out_normal.payloads[0];
    assert!(!pl_normal.image_rotate_ccw90());
    assert_eq!(pl_normal.flags & IMAGE_FLAG_ROTATE_CCW90, 0);

    // 预期目标矩形为竖直居中 200×400（绝不可躺平成 800×400）。
    let expected_contain_rect = Rect::new(310.0, 20.0, 200.0, 400.0);
    assert_rect_near(
        out_normal.primitives[0].local_pos,
        out_normal.primitives[0].size,
        expected_contain_rect,
        "contain normal rect",
    );
    assert_uv_near(
        eval_shader_uv(&pl_normal, [0.0, 0.0]),
        [0.0, 0.0],
        "normal TL",
    );
    assert_uv_near(
        eval_shader_uv(&pl_normal, [1.0, 0.0]),
        [1.0, 0.0],
        "normal TR",
    );
    assert_uv_near(
        eval_shader_uv(&pl_normal, [1.0, 1.0]),
        [1.0, 1.0],
        "normal BR",
    );
    assert_uv_near(
        eval_shader_uv(&pl_normal, [0.0, 1.0]),
        [0.0, 1.0],
        "normal BL",
    );

    // 2. Contain + pre_rotated_cw90 = true：目标矩形严格保持竖图 200×400，四角精确映射至 CW90 物理角。
    let desc_rot = ImageDesc::new(box_rect, portrait_logical, 7)
        .with_fit(ObjectFit::Contain)
        .with_pre_rotated_cw90(true);
    let out_rot = emit_image(2, &desc_rot, ControlState::default());
    let pl_rot = out_rot.payloads[0];
    assert!(pl_rot.image_rotate_ccw90());
    assert_ne!(pl_rot.flags & IMAGE_FLAG_ROTATE_CCW90, 0);
    assert_rect_near(
        out_rot.primitives[0].local_pos,
        out_rot.primitives[0].size,
        expected_contain_rect,
        "contain pre_rotated_cw90 rect must stay portrait",
    );

    // 逻辑左上(0,0)->物理右上(1,0)；右上(1,0)->物理右下(1,1)；右下(1,1)->物理左下(0,1)；左下(0,1)->物理左上(0,0)。
    let tl = eval_shader_uv(&pl_rot, [0.0, 0.0]);
    let tr = eval_shader_uv(&pl_rot, [1.0, 0.0]);
    let br = eval_shader_uv(&pl_rot, [1.0, 1.0]);
    let bl = eval_shader_uv(&pl_rot, [0.0, 1.0]);
    assert_uv_near(tl, [1.0, 0.0], "cw90 contain TL");
    assert_uv_near(tr, [1.0, 1.0], "cw90 contain TR");
    assert_uv_near(br, [0.0, 1.0], "cw90 contain BR");
    assert_uv_near(bl, [0.0, 0.0], "cw90 contain BL");
    // 明确排除未旋转、水平镜像、180° 倒置与反方向 CCW90 误映射。
    assert_ne!(tl, [0.0, 0.0]);
    assert_ne!(tl, [0.0, 1.0]);
    assert_ne!(tr, [0.0, 0.0]);

    // 3. Fill + pre_rotated_cw90 = true：填满包围盒且四角严格旋正。
    let desc_fill = ImageDesc::new(box_rect, portrait_logical, 7)
        .with_fit(ObjectFit::Fill)
        .with_pre_rotated_cw90(true);
    let out_fill = emit_image(3, &desc_fill, ControlState::default());
    assert_rect_near(
        out_fill.primitives[0].local_pos,
        out_fill.primitives[0].size,
        box_rect,
        "fill pre_rotated_cw90 rect",
    );
    let pl_fill = out_fill.payloads[0];
    assert!(pl_fill.image_rotate_ccw90());
    assert_uv_near(
        eval_shader_uv(&pl_fill, [0.0, 0.0]),
        [1.0, 0.0],
        "cw90 fill TL",
    );
    assert_uv_near(
        eval_shader_uv(&pl_fill, [1.0, 0.0]),
        [1.0, 1.0],
        "cw90 fill TR",
    );
    assert_uv_near(
        eval_shader_uv(&pl_fill, [1.0, 1.0]),
        [0.0, 1.0],
        "cw90 fill BR",
    );
    assert_uv_near(
        eval_shader_uv(&pl_fill, [0.0, 1.0]),
        [0.0, 0.0],
        "cw90 fill BL",
    );
}

#[test]
fn pre_rotated_cw90_cover_maps_cropped_logical_strip_to_exact_physical_uv() {
    // 场景 A：竖图 600×1200 在横向容器 800×400 下 Cover -> 逻辑采样区为 x=[0,1], y=[0.375, 0.625]。
    let landscape_box = Rect::new(0.0, 0.0, 800.0, 400.0);
    let portrait_natural = Vec2::new(600.0, 1200.0);
    let desc_a = ImageDesc::new(landscape_box, portrait_natural, 11)
        .with_fit(ObjectFit::Cover)
        .with_pre_rotated_cw90(true);
    let out_a = emit_image(10, &desc_a, ControlState::default());
    assert_rect_near(
        out_a.primitives[0].local_pos,
        out_a.primitives[0].size,
        landscape_box,
        "cover portrait-in-landscape rect",
    );
    let pl_a = out_a.payloads[0];
    assert!(pl_a.image_rotate_ccw90());
    assert_uv_near(
        eval_shader_uv(&pl_a, [0.0, 0.0]),
        cw90_stored_uv(0.0, 0.375),
        "cover A TL",
    );
    assert_uv_near(
        eval_shader_uv(&pl_a, [1.0, 0.0]),
        cw90_stored_uv(1.0, 0.375),
        "cover A TR",
    );
    assert_uv_near(
        eval_shader_uv(&pl_a, [1.0, 1.0]),
        cw90_stored_uv(1.0, 0.625),
        "cover A BR",
    );
    assert_uv_near(
        eval_shader_uv(&pl_a, [0.0, 1.0]),
        cw90_stored_uv(0.0, 0.625),
        "cover A BL",
    );

    // 场景 B：横图 1200×600 在竖向容器 400×800 下 Cover -> 逻辑采样区为 x=[0.375, 0.625], y=[0, 1]。
    let portrait_box = Rect::new(50.0, 60.0, 400.0, 800.0);
    let landscape_natural = Vec2::new(1200.0, 600.0);
    let desc_b = ImageDesc::new(portrait_box, landscape_natural, 12)
        .with_fit(ObjectFit::Cover)
        .with_pre_rotated_cw90(true);
    let out_b = emit_image(11, &desc_b, ControlState::default());
    let pl_b = out_b.payloads[0];
    assert_uv_near(
        eval_shader_uv(&pl_b, [0.0, 0.0]),
        cw90_stored_uv(0.375, 0.0),
        "cover B TL",
    );
    assert_uv_near(
        eval_shader_uv(&pl_b, [1.0, 0.0]),
        cw90_stored_uv(0.625, 0.0),
        "cover B TR",
    );
    assert_uv_near(
        eval_shader_uv(&pl_b, [1.0, 1.0]),
        cw90_stored_uv(0.625, 1.0),
        "cover B BR",
    );
    assert_uv_near(
        eval_shader_uv(&pl_b, [0.0, 1.0]),
        cw90_stored_uv(0.375, 1.0),
        "cover B BL",
    );
}

#[test]
fn pre_rotated_cw90_asymmetric_sample_uv_and_sub_atlas_resolver_preserve_flags() {
    let asset_id = AssetId(42);
    // 非对称共享图集槽位：origin=(0.25, 0.125), size=(0.5, 0.75)。
    let atlas_uv = Rect::new(0.25, 0.125, 0.5, 0.75);
    let resolver = StaticResolver {
        target: asset_id,
        resolved: ResolvedImage {
            layer: 52,
            uv: atlas_uv,
            size: Vec2::new(300.0, 600.0),
            rotate_ccw90: true,
        },
    };

    // 非对称逻辑采样区：x in [0.1, 0.4], y in [0.2, 0.7]（四角坐标两两互异，彻底堵住镜像与倒置）。
    let sample_uv = Rect::new(0.1, 0.2, 0.3, 0.5);
    let desc = ImageDesc::new(Rect::new(0.0, 0.0, 400.0, 400.0), Vec2::new(1.0, 1.0), 0)
        .with_asset(asset_id)
        .with_fit(ObjectFit::Contain)
        .with_sample_uv(sample_uv)
        .with_channel_mask(ImageChannelMask::Green)
        .with_enable_alpha(false)
        .with_filter(ExternalTextureFilter::Lanczos3);

    // 即使 desc.pre_rotated_cw90 == false，ResolvedImage.rotate_ccw90 == true 也必须生效。
    assert!(!desc.pre_rotated_cw90);
    let out = emit_image_with_assets(20, &desc, ControlState::default(), &resolver);
    let pl = out.payloads[0];
    assert!(pl.image_rotate_ccw90());
    assert_eq!(out.primitives[0].border_token_or_tex, 52);

    // 校验其他载荷标志位（通道掩码、禁用 Alpha、滤波档位）未被旋转标志破坏。
    assert_eq!(pl.flags & 0x7, ImageChannelMask::Green as u32);
    assert_ne!(pl.flags & IMAGE_FLAG_DISABLE_ALPHA, 0);
    assert_eq!(pl.image_filter(), ExternalTextureFilter::Lanczos3);

    // 验证逻辑矩形四角经 CW90 存储映射并嵌入 atlas_uv 后的精确物理坐标。
    let expect_in_atlas = |lx: f32, ly: f32| {
        let [su, sv] = cw90_stored_uv(lx, ly);
        [
            atlas_uv.origin.x + su * atlas_uv.width(),
            atlas_uv.origin.y + sv * atlas_uv.height(),
        ]
    };

    assert_uv_near(
        eval_shader_uv(&pl, [0.0, 0.0]),
        expect_in_atlas(0.1, 0.2),
        "asymmetric sub-atlas TL",
    );
    assert_uv_near(
        eval_shader_uv(&pl, [1.0, 0.0]),
        expect_in_atlas(0.4, 0.2),
        "asymmetric sub-atlas TR",
    );
    assert_uv_near(
        eval_shader_uv(&pl, [1.0, 1.0]),
        expect_in_atlas(0.4, 0.7),
        "asymmetric sub-atlas BR",
    );
    assert_uv_near(
        eval_shader_uv(&pl, [0.0, 1.0]),
        expect_in_atlas(0.1, 0.7),
        "asymmetric sub-atlas BL",
    );

    // 目标矩形必须按逻辑竖图尺寸 300×600 在 400×400 内 Contain -> 200×400 居中。
    assert_rect_near(
        out.primitives[0].local_pos,
        out.primitives[0].size,
        Rect::new(100.0, 0.0, 200.0, 400.0),
        "resolved portrait contain rect",
    );
}
