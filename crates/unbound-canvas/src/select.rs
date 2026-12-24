//! 选择集、框选（Marquee）与变换控制柄。
//!
//! 画布从不向*组件*询问其位置：选择模型完全基于世界空间矩形工作，
//! 这些矩形由调用方从空间索引中解析得到。这使得 20 px 图标、40 000 px 画框与多选分组
//! 共用完全一致的手势代码，并保证每次指针交互都是 `(start bounds, pointer, modifiers)` 的纯函数。
//!
//!
//!
//! 此处所有状态均为瞬态：除非调用方在撤销栈上开启事务，否则不会发生任何 [`Selection`] 变更，
//! 因此取消拖拽不会留下任何痕迹。
//!

#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_math::{Rect, RectAnchor, Vec2};

use crate::obb::{Obb, quad_intersects_rect};
use crate::quadtree::LooseQuadtree;

/// 改变手势语义的键盘修饰键状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl Modifiers {
    pub const NONE: Self = Self {
        shift: false,
        alt: false,
        ctrl: false,
    };
}

/// 八个缩放控制柄加上位于顶边上方的旋转控制柄。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Handle {
    NorthWest,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    Rotate,
}

impl Handle {
    /// 按绘制顺序排列的所有控制柄。
    pub const ALL: [Self; 9] = [
        Self::NorthWest,
        Self::North,
        Self::NorthEast,
        Self::East,
        Self::SouthEast,
        Self::South,
        Self::SouthWest,
        Self::West,
        Self::Rotate,
    ];

    /// 当控制柄同时缩放双轴时返回 true。
    #[must_use]
    pub fn is_corner(self) -> bool {
        matches!(
            self,
            Self::NorthWest | Self::NorthEast | Self::SouthEast | Self::SouthWest
        )
    }

    /// 将 8 方向缩放控制柄映射至通用九宫格锚点；旋转控制柄无对应锚点，返回 `None`。
    #[inline]
    #[must_use]
    pub const fn to_rect_anchor(&self) -> Option<RectAnchor> {
        match self {
            Self::NorthWest => Some(RectAnchor::TopLeft),
            Self::North => Some(RectAnchor::TopCenter),
            Self::NorthEast => Some(RectAnchor::TopRight),
            Self::East => Some(RectAnchor::CenterRight),
            Self::SouthEast => Some(RectAnchor::BottomRight),
            Self::South => Some(RectAnchor::BottomCenter),
            Self::SouthWest => Some(RectAnchor::BottomLeft),
            Self::West => Some(RectAnchor::CenterLeft),
            Self::Rotate => None,
        }
    }

    /// 控制柄在 `bounds` 上对应的世界空间位置。
    #[must_use]
    pub fn position(self, bounds: Rect, rotate_offset: f32) -> Vec2 {
        let min = bounds.min();
        let max = bounds.max();
        let mid = bounds.center();
        match self {
            Self::NorthWest => Vec2::new(min.x, min.y),
            Self::North => Vec2::new(mid.x, min.y),
            Self::NorthEast => Vec2::new(max.x, min.y),
            Self::East => Vec2::new(max.x, mid.y),
            Self::SouthEast => Vec2::new(max.x, max.y),
            Self::South => Vec2::new(mid.x, max.y),
            Self::SouthWest => Vec2::new(min.x, max.y),
            Self::West => Vec2::new(min.x, mid.y),
            Self::Rotate => Vec2::new(mid.x, min.y - rotate_offset),
        }
    }

    /// World-space position of this handle on an oriented bounding box rotated clockwise
    /// by `rotation` radians around `bounds.center()`.
    #[must_use]
    pub fn position_rotated(self, bounds: Rect, rotation: f32, rotate_offset: f32) -> Vec2 {
        let unrotated = self.position(bounds, rotate_offset);
        if rotation.abs() < 1e-6 || !rotation.is_finite() {
            return unrotated;
        }
        let center = bounds.center();
        let (sin, cos) = rotation.sin_cos();
        center + (unrotated - center).rotate(cos, sin)
    }

    /// World-space corners `[NW, NE, SE, SW]` of an oriented bounding box rotated clockwise
    /// by `rotation` radians around `bounds.center()`.
    #[must_use]
    pub fn obb_corners(bounds: Rect, rotation: f32) -> [Vec2; 4] {
        let min = bounds.min();
        let max = bounds.max();
        let raw = [
            Vec2::new(min.x, min.y),
            Vec2::new(max.x, min.y),
            Vec2::new(max.x, max.y),
            Vec2::new(min.x, max.y),
        ];
        if rotation.abs() < 1e-6 || !rotation.is_finite() {
            return raw;
        }
        let center = bounds.center();
        let (sin, cos) = rotation.sin_cos();
        [
            center + (raw[0] - center).rotate(cos, sin),
            center + (raw[1] - center).rotate(cos, sin),
            center + (raw[2] - center).rotate(cos, sin),
            center + (raw[3] - center).rotate(cos, sin),
        ]
    }

    /// 查找 `point` 命中的控制柄（若有）。`radius` 单位为世界单位。
    #[must_use]
    pub fn hit(bounds: Rect, point: Vec2, radius: f32, rotate_offset: f32) -> Option<Self> {
        Self::hit_rotated(bounds, 0.0, point, radius, rotate_offset)
    }

    /// Find the closest handle on an oriented bounding box hit by `point` within `radius`.
    #[must_use]
    pub fn hit_rotated(
        bounds: Rect,
        rotation: f32,
        point: Vec2,
        radius: f32,
        rotate_offset: f32,
    ) -> Option<Self> {
        if !bounds.is_finite()
            || !rotation.is_finite()
            || !point.is_finite()
            || !radius.is_finite()
            || !rotate_offset.is_finite()
            || radius < 0.0
        {
            return None;
        }
        let radius_sq = radius * radius;
        let center = bounds.center();
        let rot = if rotation.abs() >= 1e-6 {
            Some(rotation.sin_cos())
        } else {
            None
        };
        let mut best: Option<(f32, Self)> = None;
        for handle in Self::ALL {
            let unrotated = handle.position(bounds, rotate_offset);
            let pos = match rot {
                Some((sin, cos)) => center + (unrotated - center).rotate(cos, sin),
                None => unrotated,
            };
            let distance = (pos - point).length_squared();
            if distance.is_finite()
                && distance <= radius_sq
                && best.is_none_or(|(d, _)| distance < d)
            {
                best = Some((distance, handle));
            }
        }
        best.map(|(_, handle)| handle)
    }

    /// 仅沿单轴移动的控制柄返回 true。
    #[must_use]
    pub fn axis_locked(self) -> bool {
        matches!(self, Self::North | Self::South | Self::East | Self::West)
    }
}

/// 与顺序无关的已选实体 ID 集合。
///
/// 此处有序 `Vec` 优于哈希集合：选择集通常较小，迭代顺序必须对归约器 `Action` 日志保持确定性，
/// 且成员测试只是连续内存上的二分查找。
///
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    ids: Vec<u32>,
}

impl Selection {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    #[must_use]
    pub fn contains(&self, id: u32) -> bool {
        self.ids.binary_search(&id).is_ok()
    }

    /// 按升序排列的已选 ID 切片。
    #[must_use]
    pub fn ids(&self) -> &[u32] {
        &self.ids
    }

    pub fn clear(&mut self) {
        self.ids.clear();
    }

    /// 若不存在则添加。集合发生变更时返回 `true`。
    pub fn insert(&mut self, id: u32) -> bool {
        match self.ids.binary_search(&id) {
            Ok(_) => false,
            Err(pos) => {
                self.ids.insert(pos, id);
                true
            }
        }
    }

    /// 若存在则移除。集合发生变更时返回 `true`。
    pub fn remove(&mut self, id: u32) -> bool {
        match self.ids.binary_search(&id) {
            Ok(pos) => {
                self.ids.remove(pos);
                true
            }
            Err(_) => false,
        }
    }

    /// 翻转选中状态。若最终为选中状态则返回 `true`。
    pub fn toggle(&mut self, id: u32) -> bool {
        if self.remove(id) {
            false
        } else {
            self.insert(id);
            true
        }
    }

    /// 替换整个选择集。
    pub fn set(&mut self, ids: &[u32]) {
        self.ids.clear();
        self.ids.extend_from_slice(ids);
        self.ids.sort_unstable();
        self.ids.dedup();
    }

    /// 通过 `lookup` 解析并计算所有已选实体的包围盒并集。
    #[must_use]
    pub fn bounds(&self, mut lookup: impl FnMut(u32) -> Option<Rect>) -> Option<Rect> {
        let mut acc: Option<Rect> = None;
        for id in &self.ids {
            let Some(rect) = lookup(*id) else { continue };
            acc = Some(match acc {
                None => rect,
                Some(current) => current.union(&rect),
            });
        }
        acc
    }

    /// 在指定组旋转角 `group_rotation` 下，通过 `lookup` 计算所有已选旋转实体的紧致组 OBB 边界。
    #[must_use]
    pub fn obb_bounds(
        &self,
        group_rotation: f32,
        mut lookup: impl FnMut(u32) -> Option<Obb>,
    ) -> Option<Obb> {
        Obb::group_bounds(self.ids.iter().filter_map(|id| lookup(*id)), group_rotation)
    }
}

/// 框选拖拽对现有选择集的作用模式。
///
/// 修饰键解析严格遵循 **`Alt(减选) > Ctrl(反选) > Shift(加选) > Replace`** 优先级，
/// 与 `unbound-widgets::MarqueeMode` 保持一致。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SelectionMode {
    /// 无修饰键：替换当前选择集。
    #[default]
    Replace,
    /// `Shift`：向当前选择集追加命中项。
    Add,
    /// `Alt`：从当前选择集中减去命中项。
    Subtract,
    /// `Ctrl`：对命中项执行反选切换。
    Toggle,
}

impl SelectionMode {
    /// 按严格优先级 **`Alt(减选) > Ctrl(反选) > Shift(加选) > Replace`**
    /// 从修饰键状态推导框选模式。
    #[inline]
    #[must_use]
    pub const fn from(modifiers: Modifiers) -> Self {
        Self::from_modifiers(modifiers.alt, modifiers.ctrl, modifiers.shift)
    }

    /// 按严格优先级 **`Alt > Ctrl > Shift > Replace`** 从实时布尔修饰键状态推导框选模式。
    #[inline]
    #[must_use]
    pub const fn from_modifiers(alt: bool, ctrl: bool, shift: bool) -> Self {
        if alt {
            Self::Subtract
        } else if ctrl {
            Self::Toggle
        } else if shift {
            Self::Add
        } else {
            Self::Replace
        }
    }
}

/// 橡皮筋框选拖拽状态。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Marquee {
    pub origin: Vec2,
    pub current: Vec2,
}

impl Marquee {
    #[must_use]
    pub fn new(origin: Vec2) -> Self {
        Self {
            origin,
            current: origin,
        }
    }

    /// 更新自由角点坐标。
    pub fn drag_to(&mut self, point: Vec2) {
        self.current = point;
    }

    /// 归一化矩形，保证宽高永不为负。
    #[must_use]
    pub fn rect(&self) -> Rect {
        Rect::from_points(self.origin, self.current)
    }

    /// 当拖拽距离大到足以构成框选而非点击时返回 true。
    #[must_use]
    pub fn is_active(&self, threshold: f32) -> bool {
        if !self.origin.is_finite() || !self.current.is_finite() || !threshold.is_finite() {
            return false;
        }
        let r = self.rect();
        r.size.x.max(r.size.y) >= threshold
    }

    /// 收集与框选带相交的实体，并按 `mode` 更新 `selection`。
    ///
    /// 候选集来自四叉树，因此在百万实体画布上也只需测试与框选带实际重叠的对象。
    ///
    pub fn apply(&self, tree: &mut LooseQuadtree, mode: SelectionMode, selection: &mut Selection) {
        let band = self.rect();
        let mut hits = Vec::new();
        tree.query_exact(band, &mut hits);
        Self::apply_hits(&hits, mode, selection);
    }

    /// 精确旋转 OBB 框选：先经四叉树 AABB 粗筛，再对每个候选实体执行 SAT 精确相交判定，
    /// 避免旋转元素外接膨胀 AABB 的角落空隙被误框选。
    pub fn apply_obb(
        &self,
        tree: &mut LooseQuadtree,
        mode: SelectionMode,
        selection: &mut Selection,
        mut lookup_obb: impl FnMut(u32) -> Option<Obb>,
    ) {
        let band = self.rect();
        let mut candidates = Vec::new();
        tree.query_exact(band, &mut candidates);
        candidates.retain(|&id| lookup_obb(id).is_some_and(|obb| obb.intersects_rect(band)));
        Self::apply_hits(&candidates, mode, selection);
    }

    /// 精确旋转凸四边形框选：先经四叉树 AABB 粗筛，再对每个候选实体的世界空间四边形执行 SAT 判定。
    pub fn apply_quad(
        &self,
        tree: &mut LooseQuadtree,
        mode: SelectionMode,
        selection: &mut Selection,
        mut lookup_quad: impl FnMut(u32) -> Option<[Vec2; 4]>,
    ) {
        let band = self.rect();
        let mut candidates = Vec::new();
        tree.query_exact(band, &mut candidates);
        candidates
            .retain(|&id| lookup_quad(id).is_some_and(|quad| quad_intersects_rect(&quad, band)));
        Self::apply_hits(&candidates, mode, selection);
    }

    fn apply_hits(hits: &[u32], mode: SelectionMode, selection: &mut Selection) {
        match mode {
            SelectionMode::Replace => selection.set(hits),
            SelectionMode::Add => {
                for &id in hits {
                    selection.insert(id);
                }
            }
            SelectionMode::Subtract => {
                for &id in hits {
                    selection.remove(id);
                }
            }
            SelectionMode::Toggle => {
                for &id in hits {
                    selection.toggle(id);
                }
            }
        }
    }
}

/// 控制柄拖拽产生的仿射变换修正量。
///
/// 该变换始终作用于被拖拽元素的*起始*矩形，因此 10 帧拖拽绝不会累积浮点误差：
/// 每一帧都直接基于初始快照重新计算。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Transform2 {
    pub anchor: Vec2,
    pub scale: Vec2,
    pub translate: Vec2,
    pub rotation: f32,
}

impl Default for Transform2 {
    fn default() -> Self {
        Self {
            anchor: Vec2::ZERO,
            scale: Vec2::ONE,
            translate: Vec2::ZERO,
            rotation: 0.0,
        }
    }
}

impl Transform2 {
    /// 恒等变换，用于无移动的点击。
    #[must_use]
    pub fn identity() -> Self {
        Self::default()
    }

    /// 当应用此变换不会产生任何改变时返回 true。
    #[must_use]
    pub fn is_identity(&self) -> bool {
        (self.scale.x - 1.0).abs() < 1e-6
            && (self.scale.y - 1.0).abs() < 1e-6
            && self.translate == Vec2::ZERO
            && self.rotation.abs() < 1e-6
    }

    /// 当 X 轴缩放因子为负（处于水平镜像翻转态）时返回 `true`。
    #[inline]
    #[must_use]
    pub fn is_flipped_x(&self) -> bool {
        self.scale.x < 0.0
    }

    /// 当 Y 轴缩放因子为负（处于垂直镜像翻转态）时返回 `true`。
    #[inline]
    #[must_use]
    pub fn is_flipped_y(&self) -> bool {
        self.scale.y < 0.0
    }

    /// 通过变换矩阵映射一个点。
    #[must_use]
    pub fn apply_point(&self, point: Vec2) -> Vec2 {
        let local = point - self.anchor;
        let rotated = if self.rotation.is_finite() && self.rotation.abs() >= 1e-6 {
            let (sin, cos) = self.rotation.sin_cos();
            local.rotate(cos, sin)
        } else {
            local
        };
        Vec2::new(
            self.anchor.x + rotated.x * self.scale.x + self.translate.x,
            self.anchor.y + rotated.y * self.scale.y + self.translate.y,
        )
    }

    /// 映射一个矩形，取四个变换后角点的包围盒。
    #[must_use]
    pub fn apply_rect(&self, rect: Rect) -> Rect {
        let min = rect.min();
        let max = rect.max();
        let rot = if self.rotation.is_finite() && self.rotation.abs() >= 1e-6 {
            Some(self.rotation.sin_cos())
        } else {
            None
        };
        let map_corner = |p: Vec2| {
            let local = p - self.anchor;
            let rotated = match rot {
                Some((sin, cos)) => local.rotate(cos, sin),
                None => local,
            };
            Vec2::new(
                self.anchor.x + rotated.x * self.scale.x + self.translate.x,
                self.anchor.y + rotated.y * self.scale.y + self.translate.y,
            )
        };
        let corners = [
            map_corner(min),
            map_corner(Vec2::new(max.x, min.y)),
            map_corner(max),
            map_corner(Vec2::new(min.x, max.y)),
        ];
        let mut out_min = corners[0];
        let mut out_max = corners[0];
        for corner in &corners[1..] {
            out_min = out_min.min(*corner);
            out_max = out_max.max(*corner);
        }
        Rect::new(
            out_min.x,
            out_min.y,
            out_max.x - out_min.x,
            out_max.y - out_min.y,
        )
    }
}

/// 进行中的缩放或旋转拖拽会话。
#[derive(Copy, Clone, Debug)]
pub struct HandleDrag {
    handle: Handle,
    start_bounds: Rect,
    /// Initial clockwise OBB rotation in radians around `start_bounds.center()`.
    start_rotation: f32,
    start_pointer: Vec2,
    /// 允许的最小尺寸（世界单位；文档中的 24 px 目标适用于命中区域，
    /// 此处是防止矩形翻转的几何下限）。
    min_size: f32,
    /// 旋转控制柄位于顶边上方的距离（世界单位）。
    rotate_offset: f32,
    /// 是否允许拖过锚点后跨轴镜像翻转（产生负缩放因子）；默认为 `false` 以保持旧行为兼容。
    allow_flip: bool,
}

impl HandleDrag {
    /// 在 `pointer` 处开始拖拽 `handle`。
    #[must_use]
    pub fn new(handle: Handle, start_bounds: Rect, pointer: Vec2, rotate_offset: f32) -> Self {
        Self::new_rotated(handle, start_bounds, 0.0, pointer, rotate_offset)
    }

    /// Start dragging `handle` on an oriented bounding box with `start_rotation` radians.
    #[must_use]
    pub fn new_rotated(
        handle: Handle,
        start_bounds: Rect,
        start_rotation: f32,
        pointer: Vec2,
        rotate_offset: f32,
    ) -> Self {
        Self {
            handle,
            start_bounds,
            start_rotation: if start_rotation.is_finite() {
                start_rotation
            } else {
                0.0
            },
            start_pointer: pointer,
            min_size: 1.0,
            rotate_offset,
            allow_flip: false,
        }
    }

    /// 配置是否允许拖过锚点时跨轴镜像翻转（默认 `false`）。
    #[must_use]
    pub fn with_allow_flip(mut self, allow_flip: bool) -> Self {
        self.allow_flip = allow_flip;
        self
    }

    /// 返回当前是否启用跨轴镜像翻转模式。
    #[must_use]
    pub fn allow_flip(&self) -> bool {
        self.allow_flip
    }

    /// 动态切换跨轴镜像翻转模式。
    pub fn set_allow_flip(&mut self, allow_flip: bool) {
        self.allow_flip = allow_flip;
    }

    /// Initial OBB rotation angle in radians recorded when the drag started.
    #[must_use]
    pub fn start_rotation(&self) -> f32 {
        self.start_rotation
    }

    #[must_use]
    pub fn handle(&self) -> Handle {
        self.handle
    }

    /// 针对当前指针位置求解变换。
    ///
    /// 缩放比例为当前锚点到指针向量与拖拽起始时向量之比。
    /// 这单个表达式同时覆盖常规情况（锚点在对边）与 Alt 情况（锚点在中心），无需特殊分支，
    /// 且因始终基于起始快照重算而绝不累积误差。
    ///
    ///
    pub fn update(&mut self, pointer: Vec2, modifiers: Modifiers) -> Transform2 {
        if !pointer.is_finite() || !self.start_pointer.is_finite() || !self.start_bounds.is_finite()
        {
            return Transform2::identity();
        }
        if self.handle == Handle::Rotate {
            return self.rotate(pointer, modifiers);
        }
        let bounds = self.start_bounds;
        let min = bounds.min();
        let max = bounds.max();
        let centre = bounds.center();

        // 固定锚点：对边/对角，或按住 Alt 时的中心点。
        let anchor = if modifiers.alt {
            centre
        } else {
            match self.handle {
                Handle::East => Vec2::new(min.x, centre.y),
                Handle::West => Vec2::new(max.x, centre.y),
                Handle::North => Vec2::new(centre.x, max.y),
                Handle::South => Vec2::new(centre.x, min.y),
                Handle::NorthWest => max,
                Handle::NorthEast => Vec2::new(min.x, max.y),
                Handle::SouthEast => min,
                Handle::SouthWest => Vec2::new(max.x, min.y),
                Handle::Rotate => centre,
            }
        };

        let (start_local, now_local) = if self.start_rotation.abs() > 1e-6 {
            let (sin, cos) = (-self.start_rotation).sin_cos();
            (
                centre + (self.start_pointer - centre).rotate(cos, sin),
                centre + (pointer - centre).rotate(cos, sin),
            )
        } else {
            (self.start_pointer, pointer)
        };
        let start_vec = start_local - anchor;
        let now_vec = now_local - anchor;
        let mut scale = Vec2::ONE;
        // 零跨度轴（细线）保持其缩放：没有可缩放的长度，除以零会污染变换。
        //
        if start_vec.x.abs() > 1e-6 {
            let ratio = now_vec.x / start_vec.x;
            if ratio.is_finite() {
                scale.x = ratio;
            }
        }
        if start_vec.y.abs() > 1e-6 {
            let ratio = now_vec.y / start_vec.y;
            if ratio.is_finite() {
                scale.y = ratio;
            }
        }

        // 锁定单轴的控制柄不得将缩放泄漏到另一轴。
        match self.handle {
            Handle::East | Handle::West => scale.y = 1.0,
            Handle::North | Handle::South => scale.x = 1.0,
            _ => {}
        }

        let floor_x = self.min_size / bounds.size.x.max(self.min_size);
        let floor_y = self.min_size / bounds.size.y.max(self.min_size);
        if self.allow_flip {
            // 允许跨轴镜像翻转：保留缩放符号，同时防止幅值塌缩至奇异零值。
            scale.x = clamp_scale_with_flip(scale.x, floor_x);
            scale.y = clamp_scale_with_flip(scale.y, floor_y);
            if modifiers.shift && self.handle.is_corner() {
                // 等比缩放：取幅度更大的轴为主导，并各自保留 X/Y 的翻转符号。
                let uniform = scale.x.abs().max(scale.y.abs());
                scale = Vec2::new(scale.x.signum() * uniform, scale.y.signum() * uniform);
            }
        } else {
            // 默认模式：拖过锚点时停在几何下限处，绝不翻转。
            scale.x = scale.x.max(floor_x);
            scale.y = scale.y.max(floor_y);
            if modifiers.shift && self.handle.is_corner() {
                // 等比缩放：取指针移动幅度更大的轴为主导。
                let uniform = scale.x.max(scale.y);
                scale = Vec2::splat(uniform);
            }
        }

        Transform2 {
            anchor,
            scale,
            translate: Vec2::ZERO,
            rotation: 0.0,
        }
    }

    fn rotate(&self, pointer: Vec2, modifiers: Modifiers) -> Transform2 {
        let centre = self.start_bounds.center();
        if !centre.is_finite() {
            return Transform2::identity();
        }
        let start = (self.start_pointer - centre).normalized();
        let now = (pointer - centre).normalized();
        let mut angle = now.y.atan2(now.x) - start.y.atan2(start.x);
        if !angle.is_finite() {
            return Transform2::identity();
        }
        // 折叠到 (-π, π] 区间。
        while angle > core::f32::consts::PI {
            angle -= core::f32::consts::TAU;
        }
        while angle <= -core::f32::consts::PI {
            angle += core::f32::consts::TAU;
        }
        if modifiers.shift {
            // 以 15° 为步进吸附。
            let step = core::f32::consts::PI / 12.0;
            angle = (angle / step).round() * step;
        }
        Transform2 {
            anchor: centre,
            scale: Vec2::ONE,
            translate: Vec2::ZERO,
            rotation: angle,
        }
    }

    /// 当前指针位置对应的投影包围盒，用于绘制预览轮廓。
    #[must_use]
    pub fn preview(&self, pointer: Vec2, modifiers: Modifiers) -> Rect {
        let mut copy = *self;
        copy.update(pointer, modifiers)
            .apply_rect(self.start_bounds)
    }

    /// 拖拽开始时记录的初始包围盒。
    #[must_use]
    pub fn start_bounds(&self) -> Rect {
        self.start_bounds
    }

    /// 旋转控制柄位于顶边上方的距离，确保调用方用同一数值绘制与命中测试。
    ///
    #[must_use]
    pub fn rotate_offset(&self) -> f32 {
        self.rotate_offset
    }
}

#[inline]
fn clamp_scale_with_flip(value: f32, floor: f32) -> f32 {
    if !value.is_finite() {
        return floor;
    }
    if value < 0.0 {
        value.min(-floor)
    } else {
        value.max(floor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn selection_is_ordered_and_deduplicated() {
        let mut s = Selection::new();
        s.set(&[5, 1, 5, 3]);
        assert_eq!(s.ids(), &[1, 3, 5]);
        assert!(s.contains(3));
        assert!(!s.contains(4));
        assert!(!s.insert(3), "insert of an existing id is a no-op");
        assert!(s.insert(2));
        assert_eq!(s.ids(), &[1, 2, 3, 5]);
        assert!(s.remove(2));
        assert!(!s.remove(2));
    }

    #[test]
    fn toggle_reports_the_new_state() {
        let mut s = Selection::new();
        assert!(s.toggle(9));
        assert!(!s.toggle(9));
        assert!(s.is_empty());
    }

    #[test]
    fn bounds_union_skips_missing_ids() {
        let mut s = Selection::new();
        s.set(&[1, 2, 3]);
        let bounds = s
            .bounds(|id| match id {
                1 => Some(rect(0.0, 0.0, 10.0, 10.0)),
                2 => Some(rect(20.0, 5.0, 10.0, 10.0)),
                _ => None,
            })
            .unwrap();
        assert_eq!(bounds, rect(0.0, 0.0, 30.0, 15.0));
    }

    #[test]
    fn marquee_selects_only_intersecting_entities() {
        let mut tree = LooseQuadtree::new(4096.0);
        tree.insert(1, rect(0.0, 0.0, 10.0, 10.0), 0);
        tree.insert(2, rect(100.0, 100.0, 10.0, 10.0), 0);
        tree.insert(3, rect(500.0, 500.0, 10.0, 10.0), 0);
        let mut selection = Selection::new();
        let mut marquee = Marquee::new(Vec2::new(-5.0, -5.0));
        marquee.drag_to(Vec2::new(50.0, 50.0));
        marquee.apply(&mut tree, SelectionMode::Replace, &mut selection);
        assert_eq!(selection.ids(), &[1]);
    }

    #[test]
    fn marquee_modes_compose_with_the_existing_selection() {
        let mut tree = LooseQuadtree::new(4096.0);
        tree.insert(1, rect(0.0, 0.0, 10.0, 10.0), 0);
        tree.insert(2, rect(100.0, 100.0, 10.0, 10.0), 0);
        let mut selection = Selection::new();
        selection.set(&[2]);
        let mut marquee = Marquee::new(Vec2::new(-5.0, -5.0));
        marquee.drag_to(Vec2::new(50.0, 50.0));

        marquee.apply(&mut tree, SelectionMode::Add, &mut selection);
        assert_eq!(selection.ids(), &[1, 2]);

        marquee.apply(&mut tree, SelectionMode::Subtract, &mut selection);
        assert_eq!(selection.ids(), &[2]);

        marquee.apply(&mut tree, SelectionMode::Toggle, &mut selection);
        assert_eq!(selection.ids(), &[1, 2]);
    }

    #[test]
    fn marquee_rect_is_normalised_when_dragged_up_left() {
        let mut m = Marquee::new(Vec2::new(100.0, 100.0));
        m.drag_to(Vec2::new(20.0, 30.0));
        assert_eq!(m.rect(), rect(20.0, 30.0, 80.0, 70.0));
        assert!(m.is_active(2.0));
        assert!(!m.is_active(200.0));
    }

    #[test]
    fn handles_sit_on_the_bounds_and_rotate_grip_above() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        assert_eq!(
            Handle::NorthWest.position(bounds, 20.0),
            Vec2::new(0.0, 0.0)
        );
        assert_eq!(
            Handle::SouthEast.position(bounds, 20.0),
            Vec2::new(100.0, 50.0)
        );
        assert_eq!(Handle::East.position(bounds, 20.0), Vec2::new(100.0, 25.0));
        assert_eq!(
            Handle::Rotate.position(bounds, 20.0),
            Vec2::new(50.0, -20.0)
        );
    }

    #[test]
    fn handle_hit_test_picks_the_nearest_grip() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        // 距离东侧控制柄 2 px，距离东南角控制柄 30 px。
        let hit = Handle::hit(bounds, Vec2::new(98.0, 26.0), 6.0, 20.0);
        assert_eq!(hit, Some(Handle::East));
        assert_eq!(Handle::hit(bounds, Vec2::new(50.0, 25.0), 6.0, 20.0), None);
    }

    #[test]
    fn east_drag_only_changes_width() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let mut drag = HandleDrag::new(Handle::East, bounds, Vec2::new(100.0, 25.0), 20.0);
        let t = drag.update(Vec2::new(150.0, 25.0), Modifiers::NONE);
        let out = t.apply_rect(bounds);
        assert!((out.size.x - 150.0).abs() < 1e-3, "{out:?}");
        assert!((out.size.y - 50.0).abs() < 1e-3, "{out:?}");
        assert!((out.origin.x - 0.0).abs() < 1e-3, "{out:?}");
    }

    #[test]
    fn west_drag_pins_the_right_edge() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let mut drag = HandleDrag::new(Handle::West, bounds, Vec2::new(0.0, 25.0), 20.0);
        let t = drag.update(Vec2::new(-50.0, 25.0), Modifiers::NONE);
        let out = t.apply_rect(bounds);
        assert!((out.max().x - 100.0).abs() < 1e-3, "{out:?}");
        assert!((out.min().x + 50.0).abs() < 1e-3, "{out:?}");
    }

    #[test]
    fn north_west_drag_pins_the_opposite_corner() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let mut drag = HandleDrag::new(Handle::NorthWest, bounds, Vec2::new(0.0, 0.0), 20.0);
        let t = drag.update(Vec2::new(-20.0, -10.0), Modifiers::NONE);
        let out = t.apply_rect(bounds);
        assert!((out.max().x - 100.0).abs() < 1e-3, "{out:?}");
        assert!((out.max().y - 50.0).abs() < 1e-3, "{out:?}");
        assert!((out.size.x - 120.0).abs() < 1e-3, "{out:?}");
        assert!((out.size.y - 60.0).abs() < 1e-3, "{out:?}");
    }

    #[test]
    fn shift_keeps_the_aspect_ratio() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let mut drag = HandleDrag::new(Handle::SouthEast, bounds, Vec2::new(100.0, 50.0), 20.0);
        let t = drag.update(
            Vec2::new(200.0, 50.0),
            Modifiers {
                shift: true,
                ..Modifiers::NONE
            },
        );
        assert!((t.scale.x - t.scale.y).abs() < 1e-6, "{:?}", t.scale);
        assert!((t.scale.x - 2.0).abs() < 1e-3, "{:?}", t.scale);
    }

    #[test]
    fn alt_resizes_about_the_centre() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let mut drag = HandleDrag::new(Handle::East, bounds, Vec2::new(100.0, 25.0), 20.0);
        let t = drag.update(
            Vec2::new(125.0, 25.0),
            Modifiers {
                alt: true,
                ..Modifiers::NONE
            },
        );
        let out = t.apply_rect(bounds);
        assert!((out.center().x - 50.0).abs() < 1e-3, "{out:?}");
        assert!((out.size.x - 150.0).abs() < 1e-3, "{out:?}");
    }

    #[test]
    fn a_drag_never_inverts_the_rectangle() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let mut drag = HandleDrag::new(Handle::East, bounds, Vec2::new(100.0, 25.0), 20.0);
        let t = drag.update(Vec2::new(-500.0, 25.0), Modifiers::NONE);
        let out = t.apply_rect(bounds);
        assert!(out.size.x >= 0.0, "{out:?}");
        assert!(out.size.y >= 0.0, "{out:?}");
    }

    #[test]
    fn rotation_wraps_and_snaps_with_shift() {
        let bounds = rect(0.0, 0.0, 100.0, 100.0);
        let centre = bounds.center();
        let mut drag = HandleDrag::new(
            Handle::Rotate,
            bounds,
            Vec2::new(centre.x, centre.y - 60.0),
            20.0,
        );
        // 顺时针旋转四分之一圈（90°）。
        let t = drag.update(Vec2::new(centre.x + 60.0, centre.y), Modifiers::NONE);
        assert!(
            (t.rotation - core::f32::consts::FRAC_PI_2).abs() < 1e-3,
            "{:?}",
            t.rotation
        );
        let snapped = drag.update(
            Vec2::new(centre.x + 60.0, centre.y),
            Modifiers {
                shift: true,
                ..Modifiers::NONE
            },
        );
        assert!((snapped.rotation - core::f32::consts::FRAC_PI_2).abs() < 1e-3);
    }

    #[test]
    fn rotation_preserves_the_centre() {
        let bounds = rect(10.0, 10.0, 100.0, 40.0);
        let centre = bounds.center();
        let t = Transform2 {
            anchor: centre,
            scale: Vec2::ONE,
            translate: Vec2::ZERO,
            rotation: core::f32::consts::FRAC_PI_2,
        };
        let out = t.apply_rect(bounds);
        assert!((out.center().x - centre.x).abs() < 1e-3, "{out:?}");
        assert!((out.center().y - centre.y).abs() < 1e-3, "{out:?}");
        assert!((out.size.x - 40.0).abs() < 1e-3, "{out:?}");
        assert!((out.size.y - 100.0).abs() < 1e-3, "{out:?}");
    }

    #[test]
    fn identity_transform_is_cheap_and_exact() {
        let t = Transform2::identity();
        assert!(t.is_identity());
        let r = rect(3.0, 4.0, 5.0, 6.0);
        assert_eq!(t.apply_rect(r), r);
    }

    #[test]
    fn selection_mode_follows_modifiers() {
        // 严格对齐 Alt(减选) > Ctrl(反选) > Shift(加选) > Replace 的 8 种组合真值表。
        assert_eq!(SelectionMode::from(Modifiers::NONE), SelectionMode::Replace);
        assert_eq!(
            SelectionMode::from(Modifiers {
                shift: true,
                ..Modifiers::NONE
            }),
            SelectionMode::Add
        );
        assert_eq!(
            SelectionMode::from(Modifiers {
                ctrl: true,
                ..Modifiers::NONE
            }),
            SelectionMode::Toggle
        );
        assert_eq!(
            SelectionMode::from(Modifiers {
                shift: true,
                ctrl: true,
                ..Modifiers::NONE
            }),
            SelectionMode::Toggle
        );
        assert_eq!(
            SelectionMode::from(Modifiers {
                alt: true,
                ..Modifiers::NONE
            }),
            SelectionMode::Subtract
        );
        assert_eq!(
            SelectionMode::from(Modifiers {
                alt: true,
                shift: true,
                ..Modifiers::NONE
            }),
            SelectionMode::Subtract
        );
        assert_eq!(
            SelectionMode::from(Modifiers {
                alt: true,
                ctrl: true,
                ..Modifiers::NONE
            }),
            SelectionMode::Subtract
        );
        assert_eq!(
            SelectionMode::from(Modifiers {
                alt: true,
                ctrl: true,
                shift: true,
            }),
            SelectionMode::Subtract
        );
    }

    #[test]
    fn obb_handle_positions_and_hit_testing_follow_rotation() {
        let bounds = rect(100.0, 100.0, 200.0, 100.0);
        let center = bounds.center();
        let angle = core::f32::consts::FRAC_PI_2;
        let rotate_offset = 20.0;

        // Rotating 90 deg CW sends North (0, -50) to (+50, 0) relative to center.
        let north = Handle::North.position_rotated(bounds, angle, rotate_offset);
        assert!((north.x - (center.x + 50.0)).abs() < 1e-4);
        assert!((north.y - center.y).abs() < 1e-4);

        // Rotate handle sits 20 px beyond North along the rotated local -Y axis.
        let rot = Handle::Rotate.position_rotated(bounds, angle, rotate_offset);
        assert!((rot.x - (center.x + 70.0)).abs() < 1e-4);
        assert!((rot.y - center.y).abs() < 1e-4);

        // Hit-testing with rotation finds the rotated Rotate and SouthEast handles.
        assert_eq!(
            Handle::hit_rotated(
                bounds,
                angle,
                rot + Vec2::new(2.0, -1.0),
                8.0,
                rotate_offset
            ),
            Some(Handle::Rotate)
        );
        let se = Handle::SouthEast.position_rotated(bounds, angle, rotate_offset);
        assert_eq!(
            Handle::hit_rotated(bounds, angle, se + Vec2::new(-2.0, 2.0), 8.0, rotate_offset),
            Some(Handle::SouthEast)
        );
        // Unrotated North position should no longer hit North after 90 deg rotation.
        let unrotated_north = Handle::North.position(bounds, rotate_offset);
        assert_ne!(
            Handle::hit_rotated(bounds, angle, unrotated_north, 8.0, rotate_offset),
            Some(Handle::North)
        );
    }

    #[test]
    fn obb_handle_drag_scales_along_rotated_local_axes() {
        let bounds = rect(100.0, 100.0, 200.0, 100.0);
        let angle = core::f32::consts::FRAC_PI_2;
        let start = Handle::East.position_rotated(bounds, angle, 20.0);
        // At 90 deg CW, local +X points toward world +Y.
        let mut drag = HandleDrag::new_rotated(Handle::East, bounds, angle, start, 20.0);
        assert!((drag.start_rotation() - angle).abs() < 1e-6);
        let tf = drag.update(start + Vec2::new(0.0, 100.0), Modifiers::NONE);
        assert!((tf.scale.x - 1.5).abs() < 1e-4);
        assert!((tf.scale.y - 1.0).abs() < 1e-4);
    }

    #[test]
    fn handle_drag_allow_flip_mirrors_across_anchor_and_preserves_shift_signs() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);

        // 单轴跨锚点水平镜像。
        let mut east = HandleDrag::new(Handle::East, bounds, Vec2::new(100.0, 25.0), 20.0)
            .with_allow_flip(true);
        assert!(east.allow_flip());
        let tf_flip = east.update(Vec2::new(-150.0, 25.0), Modifiers::NONE);
        assert!(tf_flip.is_flipped_x());
        assert!(!tf_flip.is_flipped_y());
        assert!((tf_flip.scale.x + 1.5).abs() < 1e-4);
        assert!((tf_flip.scale.y - 1.0).abs() < 1e-4);
        let mirrored_rect = tf_flip.apply_rect(bounds);
        assert!((mirrored_rect.min().x + 150.0).abs() < 1e-3);
        assert!((mirrored_rect.max().x - 0.0).abs() < 1e-3);

        // 落在锚点正上方时不应塌缩为 0。
        let tf_zero = east.update(Vec2::new(-0.01, 25.0), Modifiers::NONE);
        assert!(tf_zero.scale.x <= -0.01 + 1e-6);

        // 角点跨单轴 + Shift 等比缩放：幅度统一且保留 X 负号与 Y 正号。
        let mut se = HandleDrag::new(Handle::SouthEast, bounds, Vec2::new(100.0, 50.0), 20.0)
            .with_allow_flip(true);
        let tf_shift = se.update(
            Vec2::new(-200.0, 50.0),
            Modifiers {
                shift: true,
                ..Modifiers::NONE
            },
        );
        assert!((tf_shift.scale.x + 2.0).abs() < 1e-4);
        assert!((tf_shift.scale.y - 2.0).abs() < 1e-4);
    }

    #[test]
    fn marquee_apply_obb_excludes_inflated_aabb_corner_false_positives() {
        let obb = Obb::new(rect(0.0, 0.0, 100.0, 100.0), core::f32::consts::FRAC_PI_4);
        let mut tree = LooseQuadtree::new(4096.0);
        tree.insert(1, obb.aabb(), 0);

        let mut selection = Selection::new();
        // 落在旋转外接 AABB 左上角空隙中的框选带：粗筛命中但精确 SAT 剔除。
        let mut miss = Marquee::new(Vec2::new(-20.0, -20.0));
        miss.drag_to(Vec2::new(5.0, 5.0));
        miss.apply_obb(&mut tree, SelectionMode::Replace, &mut selection, |id| {
            (id == 1).then_some(obb)
        });
        assert!(selection.is_empty());

        // 与旋转 OBB 实际相交的框选带应选中实体 1。
        let mut hit = Marquee::new(Vec2::new(-20.0, 35.0));
        hit.drag_to(Vec2::new(0.0, 65.0));
        hit.apply_obb(&mut tree, SelectionMode::Replace, &mut selection, |id| {
            (id == 1).then_some(obb)
        });
        assert_eq!(selection.ids(), &[1]);
    }

    #[test]
    fn selection_obb_bounds_computes_group_obb() {
        let angle = core::f32::consts::FRAC_PI_4;
        let o1 = Obb::new(rect(0.0, 0.0, 40.0, 20.0), angle);
        let o2 = Obb::new(rect(60.0, 20.0, 40.0, 20.0), angle);
        let mut selection = Selection::new();
        selection.set(&[1, 2, 99]);

        let group = selection
            .obb_bounds(angle, |id| match id {
                1 => Some(o1),
                2 => Some(o2),
                _ => None,
            })
            .expect("group OBB");
        let padded = Obb::new(group.bounds.inflate(1e-3), group.rotation);
        for corner in o1.corners().into_iter().chain(o2.corners()) {
            assert!(padded.contains_point(corner));
        }
    }

    #[test]
    fn handle_maps_eight_directions_to_rect_anchor_and_rotate_to_none() {
        let cases = [
            (Handle::NorthWest, Some(RectAnchor::TopLeft)),
            (Handle::North, Some(RectAnchor::TopCenter)),
            (Handle::NorthEast, Some(RectAnchor::TopRight)),
            (Handle::East, Some(RectAnchor::CenterRight)),
            (Handle::SouthEast, Some(RectAnchor::BottomRight)),
            (Handle::South, Some(RectAnchor::BottomCenter)),
            (Handle::SouthWest, Some(RectAnchor::BottomLeft)),
            (Handle::West, Some(RectAnchor::CenterLeft)),
            (Handle::Rotate, None),
        ];
        for (handle, expected) in cases {
            assert_eq!(handle.to_rect_anchor(), expected);
        }
    }

    /// 非有限指针、非有限/负值命中半径与非有限框选均应安全返回而不产生 NaN 变换。
    #[test]
    fn non_finite_inputs_and_negative_radius_return_safely() {
        let bounds = rect(10.0, 20.0, 100.0, 50.0);
        assert!(Handle::hit_rotated(bounds, 0.3, Vec2::new(10.0, 20.0), -5.0, 20.0).is_none());
        assert!(Handle::hit_rotated(bounds, 0.3, Vec2::new(10.0, 20.0), f32::NAN, 20.0).is_none());
        assert!(Handle::hit_rotated(bounds, f32::NAN, Vec2::new(10.0, 20.0), 8.0, 20.0).is_none());
        assert!(
            Handle::hit_rotated(bounds, 0.0, Vec2::new(f32::INFINITY, 20.0), 8.0, 20.0).is_none()
        );

        let mut bad_marquee = Marquee::new(Vec2::new(f32::NAN, 0.0));
        bad_marquee.drag_to(Vec2::new(50.0, 50.0));
        assert!(!bad_marquee.is_active(4.0));
        let mut good_marquee = Marquee::new(Vec2::ZERO);
        good_marquee.drag_to(Vec2::new(50.0, 50.0));
        assert!(!good_marquee.is_active(f32::NAN));

        let mut resize = HandleDrag::new(Handle::SouthEast, bounds, Vec2::new(110.0, 70.0), 20.0);
        assert_eq!(
            resize.update(Vec2::new(f32::NAN, 70.0), Modifiers::NONE),
            Transform2::identity()
        );

        let mut rotate = HandleDrag::new(Handle::Rotate, bounds, Vec2::new(60.0, 0.0), 20.0);
        assert_eq!(
            rotate.update(Vec2::new(60.0, f32::INFINITY), Modifiers::NONE),
            Transform2::identity()
        );
    }
}
