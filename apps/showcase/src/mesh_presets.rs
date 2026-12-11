//! 展厅 3D 视口内置的程序化几何体预设模块。
//!
//! 提供三套面向实时 3D 预览的归一化程序化网格：
//! - [`ShowcaseMeshPreset::TorusKnot`]：`(2, 3)` 环形结，展示三点布光、高光、法线、线框与点云；
//! - [`ShowcaseMeshPreset::UvSphere`]：经纬球体，直观对比平滑法线与刻面（Faceted）着色；
//! - [`ShowcaseMeshPreset::BeveledCube`]：解析倒角立方体，展示倒角高光、透视/正交投影与 AABB 对齐。
//!
//! 所有预设均采用右手 Y-up 坐标系、逆时针（CCW）外向绕序、单位长度解析法线与线性 RGBA 渐变顶点色，
//! 并统一缩放至外接球半径约 `1.0` 且抬升至 `Y = 0` 地面参考网格上方。

use core::f32::consts::{PI, TAU};

use unbound_gpu::MeshVertex3D;

/// 归一化后的统一目标外接球半径。
const TARGET_BOUNDING_RADIUS: f32 = 1.0;

/// 网格底部相对 `Y = 0` 地面参考网格的悬浮间隙，避免半截穿地。
const GROUND_CLEARANCE_Y: f32 = 0.08;

/// 3D 视口展示页内置的程序化几何体预设。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ShowcaseMeshPreset {
    /// `(2, 3)` 环形结：视觉层次丰富，能充分展示 3D 光照、高光、法线、线框与点云。
    #[default]
    TorusKnot,
    /// 经纬球体：直观展示平滑法线与刻面（Faceted）着色对比。
    UvSphere,
    /// 倒角立方体：清晰展示倒角高光、硬边过渡、透视/正交投影与 AABB 对齐。
    BeveledCube,
}

impl ShowcaseMeshPreset {
    /// 全部内置预设的有序集合（顺序与索引一一对应）。
    pub const ALL: [Self; 3] = [Self::TorusKnot, Self::UvSphere, Self::BeveledCube];

    /// 返回面向 UI 控件展示的英文预设名称。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::TorusKnot => "Torus Knot",
            Self::UvSphere => "UV Sphere",
            Self::BeveledCube => "Beveled Cube",
        }
    }

    /// 按索引还原几何体预设（越界时回退为默认预设 [`Self::TorusKnot`]）。
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::TorusKnot,
            1 => Self::UvSphere,
            2 => Self::BeveledCube,
            _ => Self::TorusKnot,
        }
    }

    /// 返回当前预设在 [`Self::ALL`] 中的索引。
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::TorusKnot => 0,
            Self::UvSphere => 1,
            Self::BeveledCube => 2,
        }
    }
}

/// 程序化生成的 3D 网格数据（顶点缓冲与三角形索引缓冲）。
#[derive(Debug, Clone, PartialEq)]
pub struct PresetMeshData {
    /// 网格顶点数组（包含位置、单位法线、线性 RGBA 颜色与 UV 坐标）。
    pub vertices: Vec<MeshVertex3D>,
    /// 逆时针（CCW）外向绕序的三角形索引数组（长度为 3 的倍数）。
    pub indices: Vec<u32>,
}

/// 生成指定预设的归一化程序化 3D 网格。
///
/// 返回的网格在 X/Z 轴严格对称居中于原点，外接半径约 `1.0`，底部位于 `Y >= 0.08` 地面之上，
/// 所有顶点属性均为有限值且法线严格归一化。
#[must_use]
pub fn build_preset_mesh(preset: ShowcaseMeshPreset) -> PresetMeshData {
    let mut mesh = match preset {
        ShowcaseMeshPreset::TorusKnot => build_torus_knot(),
        ShowcaseMeshPreset::UvSphere => build_uv_sphere(),
        ShowcaseMeshPreset::BeveledCube => build_beveled_cube(),
    };
    normalize_and_ground_mesh(
        &mut mesh.vertices,
        TARGET_BOUNDING_RADIUS,
        GROUND_CLEARANCE_Y,
    );
    mesh
}

/// 生成 `(2, 3)` 环形结网格（120 x 16 分段，共 3,840 个三角形）。
fn build_torus_knot() -> PresetMeshData {
    const TUBULAR_SEGMENTS: u16 = 120;
    const RADIAL_SEGMENTS: u16 = 16;
    const MAJOR_RADIUS: f32 = 0.72;
    const TUBE_RADIUS: f32 = 0.22;
    const TANGENT_EPS: f32 = 1e-4;

    let tubular = usize::from(TUBULAR_SEGMENTS);
    let radial = usize::from(RADIAL_SEGMENTS);
    let stride = radial + 1;

    let mut vertices = Vec::with_capacity((tubular + 1) * stride);
    let mut indices = Vec::with_capacity(tubular * radial * 6);

    for i in 0..=TUBULAR_SEGMENTS {
        let u = f32::from(i) / f32::from(TUBULAR_SEGMENTS);
        let t = u * TAU;
        let center = torus_knot_point(t, MAJOR_RADIUS);
        let p_prev = torus_knot_point(t - TANGENT_EPS, MAJOR_RADIUS);
        let p_next = torus_knot_point(t + TANGENT_EPS, MAJOR_RADIUS);

        // 构造沿曲线连续且无翻转的右手正交标架 (T, N, B)，满足 T x N = B。
        let tangent = normalize3(sub3(p_next, p_prev));
        let radial_hint = add3(p_prev, p_next);
        let binormal = normalize3(cross3(tangent, radial_hint));
        let normal_axis = normalize3(cross3(binormal, tangent));

        for j in 0..=RADIAL_SEGMENTS {
            let v = f32::from(j) / f32::from(RADIAL_SEGMENTS);
            let phi = v * TAU;
            let (sin_phi, cos_phi) = phi.sin_cos();

            let normal = normalize3(add3(
                scale3(normal_axis, cos_phi),
                scale3(binormal, sin_phi),
            ));
            let position = add3(center, scale3(normal, TUBE_RADIUS));
            let color = fluent_knot_color(u, sin_phi, cos_phi);

            vertices.push(
                MeshVertex3D::new(position, normal)
                    .with_color(color)
                    .with_uv([u, v]),
            );
        }
    }

    // 曲线切向 (+u) 与截面切向 (+v) 满足 (+u) x (+v) = -normal，
    // 因此使用 (+v) x (+u) 绕序确保全部三角形严格 CCW 外向。
    for i in 0..tubular {
        for j in 0..radial {
            let i00 = to_u32(i * stride + j);
            let i10 = to_u32((i + 1) * stride + j);
            let i01 = to_u32(i * stride + j + 1);
            let i11 = to_u32((i + 1) * stride + j + 1);

            indices.extend_from_slice(&[i00, i01, i11, i00, i11, i10]);
        }
    }

    PresetMeshData { vertices, indices }
}

/// 计算 `(p=2, q=3)` 环形结中心脊线上的空间点。
fn torus_knot_point(t: f32, major_radius: f32) -> [f32; 3] {
    let p_t = 2.0 * t;
    let q_t = 3.0 * t;
    let r = major_radius * 0.5 * (2.0 + q_t.cos());
    let x = r * p_t.cos();
    let y = r * p_t.sin();
    let z = major_radius * 0.65 * q_t.sin();
    [x, y, z]
}

/// 生成经纬球体网格（32 x 24 分段，跳过极点退化三角形，共 1,472 个三角形）。
fn build_uv_sphere() -> PresetMeshData {
    const LON_SEGMENTS: u16 = 32;
    const LAT_SEGMENTS: u16 = 24;

    let lon_count = usize::from(LON_SEGMENTS);
    let lat_count = usize::from(LAT_SEGMENTS);
    let stride = lon_count + 1;

    let mut vertices = Vec::with_capacity((lat_count + 1) * stride);
    let mut indices = Vec::with_capacity(lat_count * lon_count * 6);

    for lat in 0..=LAT_SEGMENTS {
        let v = f32::from(lat) / f32::from(LAT_SEGMENTS);
        let theta = v * PI;
        let (sin_theta, cos_theta) = theta.sin_cos();

        for lon in 0..=LON_SEGMENTS {
            let u = f32::from(lon) / f32::from(LON_SEGMENTS);
            let phi = u * TAU;
            let (sin_phi, cos_phi) = phi.sin_cos();

            let normal = normalize3([sin_theta * cos_phi, cos_theta, sin_theta * sin_phi]);
            let position = normal;
            let color = fluent_sphere_color(cos_theta, cos_phi, sin_phi);

            vertices.push(
                MeshVertex3D::new(position, normal)
                    .with_color(color)
                    .with_uv([u, v]),
            );
        }
    }

    // 经度 (+u) 与纬度 (+v) 满足 (+u) x (+v) = sin(theta) * normal，
    // 北极跳过退化上三角，南极跳过退化下三角。
    for lat in 0..lat_count {
        for lon in 0..lon_count {
            let i00 = to_u32(lat * stride + lon);
            let i10 = to_u32(lat * stride + lon + 1);
            let i01 = to_u32((lat + 1) * stride + lon);
            let i11 = to_u32((lat + 1) * stride + lon + 1);

            if lat > 0 {
                indices.extend_from_slice(&[i00, i10, i11]);
            }
            if lat + 1 < lat_count {
                indices.extend_from_slice(&[i00, i11, i01]);
            }
        }
    }

    PresetMeshData { vertices, indices }
}

/// 生成解析倒角立方体网格（每面 12 x 12 分段，共 1,728 个三角形）。
///
/// 通过将分段立方体表面投影到内芯立方体 `[-inner, inner]^3` 的 Minkowski 球面和，
/// 获得平面区域严格平直、棱边精确圆柱倒角、角点精确球面圆角的水密闭合网格。
fn build_beveled_cube() -> PresetMeshData {
    const HALF_EXTENT: f32 = 1.0;
    const BEVEL_RADIUS: f32 = 0.22;
    const INNER_EXTENT: f32 = HALF_EXTENT - BEVEL_RADIUS;
    const BEVEL_STEPS: u16 = 3;
    const FLAT_STEPS: u16 = 6;

    // 沿 [-HALF_EXTENT, HALF_EXTENT] 生成三段对称采样点，保证倒角圆弧区域加密且相邻面无缝对齐。
    let axis_samples = build_bevel_axis_samples(HALF_EXTENT, INNER_EXTENT, BEVEL_STEPS, FLAT_STEPS);
    let side_verts = axis_samples.len();
    let side_quads = side_verts - 1;

    // 6 个面的局部正交基 (face_normal, u_axis, v_axis)，均满足 u_axis x v_axis = face_normal。
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ];

    let mut vertices = Vec::with_capacity(6 * side_verts * side_verts);
    let mut indices = Vec::with_capacity(6 * side_quads * side_quads * 6);

    for (face_n, u_axis, v_axis) in faces {
        let base_vertex = vertices.len();
        let face_center = scale3(face_n, HALF_EXTENT);

        for &sv in &axis_samples {
            let v_uv = (sv + HALF_EXTENT) / (2.0 * HALF_EXTENT);
            for &su in &axis_samples {
                let u_uv = (su + HALF_EXTENT) / (2.0 * HALF_EXTENT);
                let cube_pos = add3(face_center, add3(scale3(u_axis, su), scale3(v_axis, sv)));

                let clamped = [
                    cube_pos[0].clamp(-INNER_EXTENT, INNER_EXTENT),
                    cube_pos[1].clamp(-INNER_EXTENT, INNER_EXTENT),
                    cube_pos[2].clamp(-INNER_EXTENT, INNER_EXTENT),
                ];
                let normal = normalize3(sub3(cube_pos, clamped));
                let position = add3(clamped, scale3(normal, BEVEL_RADIUS));
                let color = fluent_cube_color(position, normal);

                vertices.push(
                    MeshVertex3D::new(position, normal)
                        .with_color(color)
                        .with_uv([u_uv, v_uv]),
                );
            }
        }

        for row in 0..side_quads {
            for col in 0..side_quads {
                let i00 = to_u32(base_vertex + row * side_verts + col);
                let i10 = to_u32(base_vertex + row * side_verts + col + 1);
                let i01 = to_u32(base_vertex + (row + 1) * side_verts + col);
                let i11 = to_u32(base_vertex + (row + 1) * side_verts + col + 1);

                indices.extend_from_slice(&[i00, i10, i11, i00, i11, i01]);
            }
        }
    }

    PresetMeshData { vertices, indices }
}

/// 生成倒角立方体单轴的非均匀对称采样点（两端倒角区加密，中间平面区均匀分布）。
fn build_bevel_axis_samples(
    half_extent: f32,
    inner_extent: f32,
    bevel_steps: u16,
    flat_steps: u16,
) -> Vec<f32> {
    let total = usize::from(bevel_steps) * 2 + usize::from(flat_steps) + 1;
    let mut samples = Vec::with_capacity(total);

    for i in 0..bevel_steps {
        let t = f32::from(i) / f32::from(bevel_steps);
        samples.push(-half_extent + t * (half_extent - inner_extent));
    }
    for i in 0..flat_steps {
        let t = f32::from(i) / f32::from(flat_steps);
        samples.push(-inner_extent + t * (2.0 * inner_extent));
    }
    for i in 0..=bevel_steps {
        let t = f32::from(i) / f32::from(bevel_steps);
        samples.push(inner_extent + t * (half_extent - inner_extent));
    }

    samples
}

/// 将网格居中于 X/Z 原点、按最大外接半径统一缩放至 `target_radius`，并抬升至 `Y = ground_clearance` 上方。
///
/// 各向同性缩放与平移不会改变单位法线方向或三角形绕序。
fn normalize_and_ground_mesh(
    vertices: &mut [MeshVertex3D],
    target_radius: f32,
    ground_clearance: f32,
) {
    if vertices.is_empty() {
        return;
    }

    let mut min_p = [f32::INFINITY; 3];
    let mut max_p = [f32::NEG_INFINITY; 3];
    for v in vertices.iter() {
        for axis in 0..3 {
            min_p[axis] = min_p[axis].min(v.position[axis]);
            max_p[axis] = max_p[axis].max(v.position[axis]);
        }
    }

    let center = [
        0.5 * (min_p[0] + max_p[0]),
        0.5 * (min_p[1] + max_p[1]),
        0.5 * (min_p[2] + max_p[2]),
    ];

    let mut max_radius = 0.0_f32;
    for v in vertices.iter() {
        let dist = len3(sub3(v.position, center));
        max_radius = max_radius.max(dist);
    }

    let scale = if max_radius > 1e-6 {
        target_radius / max_radius
    } else {
        1.0
    };

    let mut scaled_min_y = f32::INFINITY;
    for v in vertices.iter_mut() {
        let shifted = scale3(sub3(v.position, center), scale);
        scaled_min_y = scaled_min_y.min(shifted[1]);
        v.position = shifted;
    }

    let lift_y = ground_clearance - scaled_min_y;
    for v in vertices.iter_mut() {
        v.position[1] += lift_y;
        v.normal = normalize3(v.normal);
    }
}

/// 环形结的现代 Fluent 蓝紫/青碧周期连续渐变色。
fn fluent_knot_color(u: f32, sin_phi: f32, cos_phi: f32) -> [f32; 4] {
    let angle = u * TAU;
    let w1 = 0.5 + 0.5 * angle.cos();
    let w2 = 0.5 + 0.5 * angle.sin();
    let rim_boost = 0.08 * (0.5 * cos_phi + 0.5 * sin_phi);

    // 在 Fluent 钴蓝、青碧与靛紫之间平滑插值，首尾严格周期闭合。
    let cobalt = [0.16, 0.44, 0.92, 1.0];
    let cyan = [0.14, 0.78, 0.86, 1.0];
    let violet = [0.54, 0.34, 0.92, 1.0];

    let base = lerp_color(cobalt, cyan, w1);
    let blended = lerp_color(base, violet, w2 * 0.55);
    [
        (blended[0] + rim_boost).clamp(0.05, 0.98),
        (blended[1] + rim_boost).clamp(0.05, 0.98),
        (blended[2] + rim_boost).clamp(0.05, 0.98),
        1.0,
    ]
}

/// 经纬球体的极地青金到赤道天蓝渐变色。
fn fluent_sphere_color(cos_theta: f32, cos_phi: f32, sin_phi: f32) -> [f32; 4] {
    let height_t = (0.5 * (cos_theta + 1.0)).clamp(0.0, 1.0);
    let azimuth_wave = 0.5 + 0.5 * (0.7 * cos_phi + 0.7 * sin_phi);

    let deep_indigo = [0.18, 0.28, 0.68, 1.0];
    let sky_cyan = [0.18, 0.72, 0.90, 1.0];
    let warm_gold = [0.88, 0.72, 0.32, 1.0];

    let vertical = lerp_color(deep_indigo, sky_cyan, height_t);
    lerp_color(vertical, warm_gold, azimuth_wave * 0.28 * height_t)
}

/// 倒角立方体的工业蓝灰/青蓝渐变色（依据高度与倒角法线过渡）。
fn fluent_cube_color(position: [f32; 3], normal: [f32; 3]) -> [f32; 4] {
    let height_t = (0.5 * (position[1] + 1.0)).clamp(0.0, 1.0);
    // 倒角区域法线在多轴均有分量，据此赋予轻微青金高光过渡。
    let max_axis = normal[0].abs().max(normal[1].abs()).max(normal[2].abs());
    let bevel_factor = (1.0 - max_axis).clamp(0.0, 0.45) * 1.4;

    let slate_blue = [0.20, 0.34, 0.62, 1.0];
    let azure = [0.22, 0.66, 0.88, 1.0];
    let accent_gold = [0.86, 0.70, 0.34, 1.0];

    let base = lerp_color(slate_blue, azure, height_t);
    lerp_color(base, accent_gold, bevel_factor.clamp(0.0, 0.6))
}

/// 线性插值两个 RGBA 颜色。
fn lerp_color(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let clamped = t.clamp(0.0, 1.0);
    let inv = 1.0 - clamped;
    [
        a[0] * inv + b[0] * clamped,
        a[1] * inv + b[1] * clamped,
        a[2] * inv + b[2] * clamped,
        a[3] * inv + b[3] * clamped,
    ]
}

/// 三维向量加法。
#[inline]
fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// 三维向量减法。
#[inline]
fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// 三维向量标量乘法。
#[inline]
fn scale3(v: [f32; 3], s: f32) -> [f32; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

/// 三维向量叉积。
#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// 三维向量欧氏长度。
#[inline]
fn len3(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// 将三维向量归一化为单位长度；退化零向量回退为 `+Y` 单位轴以保证有限性。
#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let length = len3(v);
    if length.is_finite() && length > 1e-6 {
        [v[0] / length, v[1] / length, v[2] / length]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// 安全将网格顶点索引转换为 `u32`。
#[inline]
fn to_u32(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

/// Generates a procedural RGBA8 UV-grid / checkerboard albedo texture (`size x size`).
#[must_use]
pub fn build_sample_albedo_rgba8(size: u32) -> Vec<u8> {
    let dim = size.max(16);
    let mut data = Vec::with_capacity((dim * dim * 4) as usize);
    let cells = 8.0_f32;
    for y in 0..dim {
        let v = (y as f32 + 0.5) / dim as f32;
        let cy = (v * cells).floor() as u32;
        let fy = (v * cells).fract();
        for x in 0..dim {
            let u = (x as f32 + 0.5) / dim as f32;
            let cx = (u * cells).floor() as u32;
            let fx = (u * cells).fract();
            let is_border = fx < 0.06 || fx > 0.94 || fy < 0.06 || fy > 0.94;
            let is_even = (cx + cy) % 2 == 0;
            let (r, g, b): (f32, f32, f32) = if is_border {
                (38.0, 56.0, 84.0)
            } else if is_even {
                (224.0 + u * 24.0, 218.0 + v * 20.0, 204.0)
            } else {
                (68.0 + u * 28.0, 118.0 + v * 32.0, 182.0)
            };
            data.push(r.clamp(0.0, 255.0) as u8);
            data.push(g.clamp(0.0, 255.0) as u8);
            data.push(b.clamp(0.0, 255.0) as u8);
            data.push(255);
        }
    }
    data
}

/// Generates a procedural RGBA8 studio-lit sphere MatCap texture (`size x size`).
#[must_use]
pub fn build_sample_matcap_rgba8(size: u32) -> Vec<u8> {
    let dim = size.max(16);
    let mut data = Vec::with_capacity((dim * dim * 4) as usize);
    let key_dir = [0.45_f32, 0.65, 0.61];
    let rim_dir = [-0.62_f32, 0.35, 0.70];
    let key_len =
        (key_dir[0] * key_dir[0] + key_dir[1] * key_dir[1] + key_dir[2] * key_dir[2]).sqrt();
    let rim_len =
        (rim_dir[0] * rim_dir[0] + rim_dir[1] * rim_dir[1] + rim_dir[2] * rim_dir[2]).sqrt();
    let kx = key_dir[0] / key_len;
    let ky = key_dir[1] / key_len;
    let kz = key_dir[2] / key_len;
    let rx = rim_dir[0] / rim_len;
    let ry = rim_dir[1] / rim_len;
    let rz = rim_dir[2] / rim_len;

    for y in 0..dim {
        let ny_raw = 1.0 - 2.0 * ((y as f32 + 0.5) / dim as f32);
        for x in 0..dim {
            let nx_raw = 2.0 * ((x as f32 + 0.5) / dim as f32) - 1.0;
            let r2 = nx_raw * nx_raw + ny_raw * ny_raw;
            let (nx, ny, nz) = if r2 >= 1.0 {
                let inv = r2.sqrt().recip();
                (nx_raw * inv, ny_raw * inv, 0.0)
            } else {
                (nx_raw, ny_raw, (1.0 - r2).sqrt())
            };

            let ndl_key = (nx * kx + ny * ky + nz * kz).max(0.0);
            let ndl_rim = (nx * rx + ny * ry + nz * rz).max(0.0);
            let hemi = 0.5 + 0.5 * ny;

            // Half-vector with view = (0, 0, 1) for glossy studio highlight.
            let hx = kx;
            let hy = ky;
            let hz = kz + 1.0;
            let h_len = (hx * hx + hy * hy + hz * hz).sqrt();
            let ndh = ((nx * hx + ny * hy + nz * hz) / h_len).max(0.0);
            let spec = ndh.powf(36.0) * 0.85;
            let fresnel = (1.0 - nz).powf(3.0) * 0.35;

            let r = 0.14 + hemi * 0.12 + ndl_key * 0.58 + ndl_rim * 0.18 + spec + fresnel * 0.45;
            let g = 0.16 + hemi * 0.14 + ndl_key * 0.52 + ndl_rim * 0.24 + spec + fresnel * 0.62;
            let b = 0.22 + hemi * 0.18 + ndl_key * 0.44 + ndl_rim * 0.38 + spec + fresnel * 0.85;

            data.push((r.clamp(0.0, 1.0) * 255.0).round() as u8);
            data.push((g.clamp(0.0, 1.0) * 255.0).round() as u8);
            data.push((b.clamp(0.0, 1.0) * 255.0).round() as u8);
            data.push(255);
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::compute_mesh_aabb;

    #[test]
    fn preset_index_round_trip_and_labels_are_consistent() {
        assert_eq!(ShowcaseMeshPreset::default(), ShowcaseMeshPreset::TorusKnot);
        assert_eq!(ShowcaseMeshPreset::ALL.len(), 3);

        for (expected_idx, &preset) in ShowcaseMeshPreset::ALL.iter().enumerate() {
            assert_eq!(preset.index(), expected_idx);
            assert_eq!(ShowcaseMeshPreset::from_index(expected_idx), preset);
            assert!(!preset.label().is_empty());
        }

        // 越界索引应安全回退至默认预设。
        assert_eq!(
            ShowcaseMeshPreset::from_index(99),
            ShowcaseMeshPreset::default()
        );
    }

    #[test]
    fn all_presets_satisfy_geometry_invariants() {
        for &preset in &ShowcaseMeshPreset::ALL {
            let mesh = build_preset_mesh(preset);

            assert!(
                !mesh.vertices.is_empty(),
                "preset {:?} must generate non-empty vertices",
                preset
            );
            assert!(
                !mesh.indices.is_empty(),
                "preset {:?} must generate non-empty indices",
                preset
            );
            assert_eq!(
                mesh.indices.len() % 3,
                0,
                "preset {:?} index count must be a multiple of 3",
                preset
            );

            let vertex_count = mesh.vertices.len();
            for &idx in &mesh.indices {
                assert!(
                    (idx as usize) < vertex_count,
                    "preset {:?} has out-of-bounds index {idx} >= {vertex_count}",
                    preset
                );
            }

            for (vi, v) in mesh.vertices.iter().enumerate() {
                assert!(
                    v.position.iter().all(|c| c.is_finite()),
                    "preset {:?} vertex {vi} has non-finite position",
                    preset
                );
                assert!(
                    v.normal.iter().all(|c| c.is_finite()),
                    "preset {:?} vertex {vi} has non-finite normal",
                    preset
                );
                assert!(
                    v.color.iter().all(|c| c.is_finite()),
                    "preset {:?} vertex {vi} has non-finite color",
                    preset
                );
                assert!(
                    v.uv.iter().all(|c| c.is_finite()),
                    "preset {:?} vertex {vi} has non-finite uv",
                    preset
                );

                let n_len = len3(v.normal);
                assert!(
                    (n_len - 1.0).abs() < 1e-3,
                    "preset {:?} vertex {vi} normal length {n_len} deviates from 1.0",
                    preset
                );
            }

            let (aabb_min, aabb_max) = compute_mesh_aabb(&mesh.vertices);
            for axis in 0..3 {
                let span = aabb_max[axis] - aabb_min[axis];
                assert!(
                    span > 0.5,
                    "preset {:?} axis {axis} span {span} is degenerate",
                    preset
                );
            }
            assert!(
                aabb_min[1] >= 0.0,
                "preset {:?} min_y {} must sit above Y=0 ground plane",
                preset,
                aabb_min[1]
            );
        }
    }

    #[test]
    fn all_presets_have_outward_ccw_winding() {
        for &preset in &ShowcaseMeshPreset::ALL {
            let mesh = build_preset_mesh(preset);
            for tri in mesh.indices.chunks_exact(3) {
                let v0 = mesh.vertices[tri[0] as usize];
                let v1 = mesh.vertices[tri[1] as usize];
                let v2 = mesh.vertices[tri[2] as usize];

                let edge1 = sub3(v1.position, v0.position);
                let edge2 = sub3(v2.position, v0.position);
                let face_n = cross3(edge1, edge2);
                let avg_n = add3(v0.normal, add3(v1.normal, v2.normal));
                let dot = face_n[0] * avg_n[0] + face_n[1] * avg_n[1] + face_n[2] * avg_n[2];

                assert!(
                    dot > 0.0,
                    "preset {:?} triangle {:?} has inward or degenerate winding (dot={dot})",
                    preset,
                    tri
                );
            }
        }
    }
}
