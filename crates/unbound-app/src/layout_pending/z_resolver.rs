//! 布局后发射管线的单一深度真相源（`ZResolver`，ADR-0060 / ADR-0126）。
//!
//! 将主内容树与浮层域（`z_base > LayerTier::FLOW_MAX`）的容器深度、文本、媒体、程序化表面、
//! 画布、导航、地址栏、通用控件与表面材质深度计算收口到同一模块，强制维护浮层原子 Z 包络
//! `[z_base, z_base + 63]`，杜绝局部常量线性叠加越界穿刺上层浮层。

use unbound_abi::LayerTier;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_widgets::{SurfaceRole, WidgetOutput};

/// 布局后图元与命中区深度解析的单一真相源。
pub(crate) struct ZResolver;

impl ZResolver {
    /// 浮层域（Portal）起始基准 Z 值（`LayerTier::FLOW_MAX + 1 = 1_000`）。
    pub(crate) const PORTAL_BASE: u16 = LayerTier::FLOW_MAX + 1;
    /// 浮层原子 Z 包络最大相对偏移（`[z_base, z_base + 63]`）。
    pub(crate) const ENVELOPE_MAX_OFFSET: u16 = 63;
    /// 浮层域容器深度偏移上限（`4 + (depth * 2).min(48)` -> `4..=52`）。
    pub(crate) const CONTAINER_MAX_DEPTH_OFFSET: u16 = 52;
    /// 浮层域常规控件与内容图元最大相对偏移（严守滚动条 `+56` / 框选 `+58` / 手柄 `+60..62` 之下）。
    pub(crate) const WIDGET_MAX_OFFSET: u16 = 55;
    /// 浮层域滚动条相对偏移。
    pub(crate) const SCROLLBAR_PORTAL_OFFSET: u16 = 56;
    /// 主内容树滚动条相对偏移。
    pub(crate) const SCROLLBAR_FLOW_OFFSET: u16 = 740;
    /// 浮层域框选叠加层相对偏移。
    pub(crate) const MARQUEE_PORTAL_OFFSET: u16 = 58;
    /// 主内容树框选叠加层相对偏移。
    pub(crate) const MARQUEE_FLOW_OFFSET: u16 = 745;
    /// 浮层域调尺寸边热区相对偏移。
    pub(crate) const RESIZE_EDGE_PORTAL_OFFSET: u16 = 60;
    /// 浮层域调尺寸角热区相对偏移。
    pub(crate) const RESIZE_CORNER_PORTAL_OFFSET: u16 = 62;
    /// 主内容树历史文本层偏移，保持常规流深度体系零扰动。
    pub(crate) const MAIN_TREE_TEXT_OFFSET: u16 = 705;
    /// 主内容树非 Portal 表面深度封顶（保持 `< 690` 媒体层与 `< 705` 文本层的历史层次）。
    pub(crate) const NON_PORTAL_SURFACE_MAX: u16 = 680;

    /// 判断给定 `z_base` 是否处于浮层域（`> LayerTier::FLOW_MAX`）。
    #[inline]
    #[must_use]
    pub(crate) const fn is_portal(z_base: u16) -> bool {
        z_base > LayerTier::FLOW_MAX
    }

    /// 计算容器节点相对所属 `z_base` 的深度偏移：
    /// - 浮层域（`z_base > LayerTier::FLOW_MAX`）：紧致原子包络 `4 + (depth * 2).min(48)`（区间 `4..=52`）；
    /// - 主内容树（`z_base <= LayerTier::FLOW_MAX`）：保持历史 `(80 + depth * 6).min(480)` 体系零扰动。
    #[inline]
    #[must_use]
    pub(crate) const fn container_depth_offset(z_base: u16, depth: u16) -> u16 {
        if Self::is_portal(z_base) {
            let step = depth.saturating_mul(2);
            let clamped = if step > 48 { 48 } else { step };
            4u16.saturating_add(clamped)
        } else {
            let raw = 80u16.saturating_add(depth.saturating_mul(6));
            if raw > 480 { 480 } else { raw }
        }
    }

    /// 解析独立浮层面板（`ContextMenu`、`Tooltip`、`CommandPalette` 及其级联子菜单）的基准绘制深度。
    ///
    /// - `submenu_depth == 0` 时锚定在 `z_base`（与 `BackdropRequest.z` 对齐）；
    /// - 级联子菜单按每级 `+4` 递增并预留 `internal_headroom` 净空，确保面板及其内部行/文本/滚动条
    ///   严格留在 `[z_base, z_base + 63]` 原子包络内。
    #[inline]
    #[must_use]
    pub(crate) const fn resolve_overlay_panel_z(
        z_base: u16,
        submenu_depth: u16,
        internal_headroom: u16,
    ) -> u16 {
        let max_panel_offset = Self::ENVELOPE_MAX_OFFSET.saturating_sub(internal_headroom);
        let raw_offset = submenu_depth.saturating_mul(4);
        let clamped_offset = if raw_offset > max_panel_offset {
            max_panel_offset
        } else {
            raw_offset
        };
        z_base.saturating_add(clamped_offset)
    }

    /// 解析容器派生图元（`BoxSurface`、`BoxOutline`、`InteractiveHit`）的最终绘制/命中深度：
    /// - 浮层域：结合最新 `z_base` 解析相对偏移并严格钳制在 `[z_base, z_base + 63]` 原子包络内；
    /// - 主内容树：保持 `z_base + local_z_offset` 线性语义。
    #[inline]
    #[must_use]
    pub(crate) const fn resolve_container_element(z_base: u16, local_z_offset: u16) -> u16 {
        if Self::is_portal(z_base) {
            let clamped = if local_z_offset > Self::ENVELOPE_MAX_OFFSET {
                Self::ENVELOPE_MAX_OFFSET
            } else {
                local_z_offset
            };
            z_base.saturating_add(clamped)
        } else {
            z_base.saturating_add(local_z_offset)
        }
    }

    /// 解析文本图元最终绘制深度：
    /// - 浮层域：紧贴所属容器 `z_base + depth_z.min(52) + 1`（`5..=53`），严格收敛在 `[z_base, z_base + 63]`；
    /// - 主内容树：沿用历史 `MAIN_TREE_TEXT_OFFSET (705)` 偏移。
    #[inline]
    #[must_use]
    pub(crate) const fn resolve_text(z_base: u16, depth_z: u16) -> u16 {
        if Self::is_portal(z_base) {
            let clamped_depth = if depth_z > Self::CONTAINER_MAX_DEPTH_OFFSET {
                Self::CONTAINER_MAX_DEPTH_OFFSET
            } else {
                depth_z
            };
            z_base.saturating_add(clamped_depth.saturating_add(1))
        } else {
            z_base.saturating_add(Self::MAIN_TREE_TEXT_OFFSET)
        }
    }

    /// 解析叶子控件（媒体、程序化表面、画布、地址栏、导航等）的最终绘制深度。
    #[inline]
    #[must_use]
    pub(crate) const fn resolve_leaf(z_base: u16, depth_z: u16, local_z: u16) -> u16 {
        Self::resolve_leaf_with_headroom(z_base, depth_z, local_z, 0)
    }

    /// 解析叶子控件最终绘制深度，并在浮层域为控件内部派生子图元（如边框、模糊暗化层或内嵌滚动条）
    /// 预留 `headroom` 深度净空，确保全部派生图元严格落在 `[z_base, z_base + 55]` 内。
    ///
    /// - 当 `local_z` 处于合法的浮层相对偏移区间 `1..=WIDGET_MAX_OFFSET` 时，保留调用方显式
    ///   指定的相对叠层序位并钳制到 `WIDGET_MAX_OFFSET - headroom`；
    /// - 当 `local_z == 0`（未显式指定）或 `local_z > WIDGET_MAX_OFFSET`（如历史常规流默认值 `690`）
    ///   时，收敛回容器深度 `clamped_depth + 1` 并钳制到 `WIDGET_MAX_OFFSET - headroom`。
    #[inline]
    #[must_use]
    pub(crate) const fn resolve_leaf_with_headroom(
        z_base: u16,
        depth_z: u16,
        local_z: u16,
        headroom: u16,
    ) -> u16 {
        if Self::is_portal(z_base) {
            let max_offset = Self::WIDGET_MAX_OFFSET.saturating_sub(headroom);
            let target_offset = if local_z > 0 && local_z <= Self::WIDGET_MAX_OFFSET {
                local_z
            } else {
                let clamped_depth = if depth_z > Self::CONTAINER_MAX_DEPTH_OFFSET {
                    Self::CONTAINER_MAX_DEPTH_OFFSET
                } else {
                    depth_z
                };
                clamped_depth.saturating_add(1)
            };
            let effective_offset = if target_offset > max_offset {
                max_offset
            } else {
                target_offset
            };
            z_base.saturating_add(effective_offset)
        } else {
            z_base.saturating_add(local_z)
        }
    }

    /// 解析 `SurfaceChrome` 的最终绘制深度：
    /// - 浮层域：根浮层/弹窗材质（`Overlay` / `Dialog`）锁定在 `z_base` 以与 `BackdropRequest.split_z`
    ///   严格对齐；嵌套于浮层域内的 `Card` / `Panel` 等子表面材质按 `depth_z` 落位于 `z_base + depth_z.min(52)`；
    /// - 非 Portal 容器（`z_base < PORTAL_Z_BASE`）：修复旧路径覆写为 `0` 的缺陷，采用容器解析后的有效
    ///   `surface_z`（`z_base + depth_z` 并封顶于 `NON_PORTAL_SURFACE_MAX = 680`）。
    #[inline]
    #[must_use]
    pub(crate) const fn resolve_surface_chrome(
        z_base: u16,
        depth_z: u16,
        role: SurfaceRole,
        template_z: u16,
    ) -> u16 {
        if Self::is_portal(z_base) {
            match role {
                SurfaceRole::Overlay => z_base,
                SurfaceRole::Dialog => {
                    if template_z > z_base
                        && template_z <= z_base.saturating_add(Self::CONTAINER_MAX_DEPTH_OFFSET)
                    {
                        template_z
                    } else {
                        z_base
                    }
                }
                _ => {
                    let clamped_depth = if depth_z > Self::CONTAINER_MAX_DEPTH_OFFSET {
                        Self::CONTAINER_MAX_DEPTH_OFFSET
                    } else {
                        depth_z
                    };
                    z_base.saturating_add(clamped_depth)
                }
            }
        } else {
            let local_surface = if template_z > depth_z && template_z < Self::PORTAL_BASE {
                template_z
            } else {
                depth_z
            };
            let resolved = z_base.saturating_add(local_surface);
            if resolved > Self::NON_PORTAL_SURFACE_MAX {
                Self::NON_PORTAL_SURFACE_MAX
            } else {
                resolved
            }
        }
    }

    /// 解析滚动条深度。
    #[inline]
    #[must_use]
    pub(crate) const fn resolve_scrollbar(z_base: u16) -> u16 {
        if Self::is_portal(z_base) {
            z_base.saturating_add(Self::SCROLLBAR_PORTAL_OFFSET)
        } else {
            z_base.saturating_add(Self::SCROLLBAR_FLOW_OFFSET)
        }
    }

    /// 解析框选叠加层深度。
    #[inline]
    #[must_use]
    pub(crate) const fn resolve_marquee(z_base: u16) -> u16 {
        if Self::is_portal(z_base) {
            z_base.saturating_add(Self::MARQUEE_PORTAL_OFFSET)
        } else {
            z_base.saturating_add(Self::MARQUEE_FLOW_OFFSET)
        }
    }

    /// 解析浮层调尺寸边/角热区深度（边 `+60`、角 `+62`）。
    #[inline]
    #[must_use]
    pub(crate) const fn resolve_resize_handle(z_base: u16, is_corner: bool) -> u16 {
        let offset = if is_corner {
            Self::RESIZE_CORNER_PORTAL_OFFSET
        } else {
            Self::RESIZE_EDGE_PORTAL_OFFSET
        };
        z_base.saturating_add(offset)
    }

    /// 解析 `CustomViewport` 最终深度（浮层域严格钳制在原子包络与所属 `LayerTier` 上界内）。
    #[inline]
    #[must_use]
    pub(crate) const fn resolve_custom_viewport(z_base: u16, local_z: u16, band_max: u16) -> u16 {
        let raw = if Self::is_portal(z_base) {
            // 为视口边框（`z + 1`）预留 1 档净空，严守 `[z_base, z_base + 63]`。
            let max_vp_offset = Self::ENVELOPE_MAX_OFFSET.saturating_sub(1);
            let clamped = if local_z > max_vp_offset {
                max_vp_offset
            } else {
                local_z
            };
            z_base.saturating_add(clamped)
        } else {
            z_base.saturating_add(local_z)
        };
        if raw > band_max { band_max } else { raw }
    }

    /// 解析 `CustomLayoutWidget` 的有效基准深度（浮层域钳制在原子包络与所属 `LayerTier` 上界内）。
    #[inline]
    #[must_use]
    pub(crate) const fn resolve_custom_layout_z_base(
        z_base: u16,
        z_offset: u16,
        band_max: u16,
    ) -> u16 {
        let raw = if Self::is_portal(z_base) {
            let clamped = if z_offset > Self::WIDGET_MAX_OFFSET {
                Self::WIDGET_MAX_OFFSET
            } else {
                z_offset
            };
            z_base.saturating_add(clamped)
        } else {
            z_base.saturating_add(z_offset)
        };
        if raw > band_max { band_max } else { raw }
    }

    /// 将浮层域内控件输出的命中区域统一抬升至 `PORTAL_LAYER`。
    #[inline]
    pub(crate) fn ensure_portal_hit_layer(out: &mut WidgetOutput, z_base: u16) {
        if Self::is_portal(z_base) {
            let layer = unbound_input::HitLayer::from_z(z_base);
            if let Some(hit) = out.hit.as_mut() {
                hit.layer = layer;
            }
            for sub_hit in &mut out.sub_hits {
                sub_hit.layer = layer;
            }
        }
    }

    /// 将浮层/模态框的基准深度偏移统一应用至通用 [`WidgetOutput`]（图元、图标、表面材质与命中区域）：
    /// - 浮层域（`z_base > LayerTier::FLOW_MAX`）：将组件内部局部深度重基准至紧致原子包络
    ///   `[z_base + depth_z + 1, z_base + 55]`（严守滚动条 `+56` / 框选 `+58` / 手柄 `+60..62` 之下，
    ///   同时保持组件内图元/图标/命中区相对先后关系）；
    /// - 常规 sub-portal（`0 < z_base <= LayerTier::FLOW_MAX`）：维持原有线性叠加；
    /// - 主内容树（`z_base == 0`）：零改动直通。
    #[must_use]
    pub(crate) fn apply_widget_output(
        mut out: WidgetOutput,
        z_base: u16,
        depth_z: u16,
    ) -> WidgetOutput {
        if z_base == 0 {
            return out;
        }
        let portal_base = Self::PORTAL_BASE;
        if z_base >= portal_base {
            let target_base = z_base.saturating_add(
                depth_z
                    .min(Self::CONTAINER_MAX_DEPTH_OFFSET)
                    .saturating_add(1),
            );
            let max_widget_z = z_base.saturating_add(Self::WIDGET_MAX_OFFSET);

            let mut min_prim_z = u16::MAX;
            for prim in &out.primitives {
                let z = prim.depth_u16();
                if z < portal_base {
                    min_prim_z = min_prim_z.min(z);
                }
            }
            for cmd in &out.icons {
                if cmd.options.z < portal_base {
                    min_prim_z = min_prim_z.min(cmd.options.z);
                }
            }
            for surface in &out.surfaces {
                if surface.z < portal_base {
                    min_prim_z = min_prim_z.min(surface.z);
                }
            }
            let prim_baseline = if min_prim_z == u16::MAX {
                0
            } else {
                min_prim_z
            };

            let mut min_hit_z = u32::MAX;
            if let Some(hit) = out.hit.as_ref()
                && hit.z < u32::from(portal_base)
            {
                min_hit_z = min_hit_z.min(hit.z);
            }
            for sub_hit in &out.sub_hits {
                if sub_hit.z < u32::from(portal_base) {
                    min_hit_z = min_hit_z.min(sub_hit.z);
                }
            }
            let envelope_headroom = u32::from(max_widget_z.saturating_sub(target_base));
            let hit_baseline = if min_hit_z == u32::MAX {
                0
            } else if min_prim_z != u16::MAX
                && min_hit_z >= u32::from(prim_baseline)
                && min_hit_z.saturating_sub(u32::from(prim_baseline)) <= envelope_headroom
            {
                u32::from(prim_baseline)
            } else {
                min_hit_z
            };

            for prim in &mut out.primitives {
                let z = prim.depth_u16();
                if z < portal_base {
                    let rel = z.saturating_sub(prim_baseline);
                    let new_z = target_base.saturating_add(rel).min(max_widget_z);
                    let op = prim.opacity();
                    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(new_z, op);
                }
            }
            for cmd in &mut out.icons {
                if cmd.options.z < portal_base {
                    let rel = cmd.options.z.saturating_sub(prim_baseline);
                    cmd.options.z = target_base.saturating_add(rel).min(max_widget_z);
                }
            }
            for surface in &mut out.surfaces {
                if surface.z < portal_base {
                    let rel = surface.z.saturating_sub(prim_baseline);
                    surface.z = target_base.saturating_add(rel).min(max_widget_z);
                }
            }
            let hit_layer = unbound_input::HitLayer::from_z(z_base);
            if let Some(hit) = out.hit.as_mut() {
                hit.layer = hit_layer;
                if hit.z < u32::from(portal_base) {
                    let rel = u16::try_from(hit.z.saturating_sub(hit_baseline))
                        .unwrap_or(Self::WIDGET_MAX_OFFSET);
                    hit.z = u32::from(target_base.saturating_add(rel).min(max_widget_z));
                }
            }
            for sub_hit in &mut out.sub_hits {
                sub_hit.layer = hit_layer;
                if sub_hit.z < u32::from(portal_base) {
                    let rel = u16::try_from(sub_hit.z.saturating_sub(hit_baseline))
                        .unwrap_or(Self::WIDGET_MAX_OFFSET);
                    sub_hit.z = u32::from(target_base.saturating_add(rel).min(max_widget_z));
                }
            }
        } else {
            for prim in &mut out.primitives {
                let new_z = prim.depth_u16().saturating_add(z_base);
                let op = prim.opacity();
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(new_z, op);
            }
            for cmd in &mut out.icons {
                cmd.options.z = cmd.options.z.saturating_add(z_base);
            }
            for surface in &mut out.surfaces {
                surface.z = surface.z.saturating_add(z_base);
            }
            if let Some(hit) = out.hit.as_mut() {
                hit.z = hit.z.saturating_add(u32::from(z_base));
            }
            for sub_hit in &mut out.sub_hits {
                sub_hit.z = sub_hit.z.saturating_add(u32::from(z_base));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::ZResolver;
    use unbound_widgets::SurfaceRole;

    #[test]
    fn portal_leaf_clamps_legacy_690_into_atomic_envelope() {
        let wco_z = 1_020u16;
        let depth_z = ZResolver::container_depth_offset(wco_z, 1);
        assert_eq!(depth_z, 6);

        // 模拟 Image / ExternalImage / VideoSurface 默认 local_z = 690：
        // 严禁线性相加产出 1710，必须收敛在 [1020, 1075]（<= 1020 + 63）。
        let img_z = ZResolver::resolve_leaf_with_headroom(wco_z, depth_z, 690, 1);
        assert_eq!(img_z, 1_027);
        assert!(img_z > wco_z + depth_z);
        assert!(img_z < wco_z + ZResolver::WIDGET_MAX_OFFSET);

        // 深层嵌套（depth = 60）饱和时仍为边框/模糊暗化预留 1 档净空且不越界。
        let deep_depth = ZResolver::container_depth_offset(wco_z, 60);
        assert_eq!(deep_depth, 52);
        let deep_img_z = ZResolver::resolve_leaf_with_headroom(wco_z, deep_depth, 690, 1);
        assert_eq!(deep_img_z, 1_073);
        assert!(deep_img_z < wco_z + ZResolver::WIDGET_MAX_OFFSET);
    }

    #[test]
    fn flow_leaf_preserves_legacy_linear_offset() {
        let depth_z = ZResolver::container_depth_offset(0, 2);
        assert_eq!(ZResolver::resolve_leaf(0, depth_z, 690), 690);
        assert_eq!(ZResolver::resolve_leaf(200, depth_z, 100), 300);
        assert_eq!(ZResolver::resolve_text(0, depth_z), 705);
    }

    #[test]
    fn non_portal_surface_chrome_uses_effective_container_surface_z_instead_of_zero() {
        let depth_z = ZResolver::container_depth_offset(0, 0);
        assert_eq!(depth_z, 80);
        let card_z = ZResolver::resolve_surface_chrome(0, depth_z, SurfaceRole::Card, 0);
        assert_eq!(card_z, 80);
        assert!(card_z > 0 && card_z <= ZResolver::NON_PORTAL_SURFACE_MAX);

        // 浮层域内 Overlay / Dialog 材质严格锚定于 z_base（对齐 BackdropRequest.split_z）。
        let popup_base = unbound_abi::LayerTier::TRANSIENT_POPUP_BASE;
        let modal_base = unbound_abi::LayerTier::MODAL_STACK_BASE;
        assert_eq!(
            ZResolver::resolve_surface_chrome(popup_base, 4, SurfaceRole::Overlay, 0),
            popup_base
        );
        assert_eq!(
            ZResolver::resolve_surface_chrome(modal_base, 4, SurfaceRole::Dialog, 0),
            modal_base
        );
        // 浮层域内嵌套 Card 材质按 depth_z 位于根底板之上、子文本之下。
        assert_eq!(
            ZResolver::resolve_surface_chrome(modal_base, 6, SurfaceRole::Card, 0),
            modal_base + 6
        );
    }

    #[test]
    fn overlay_panel_and_cascaded_submenus_stay_within_envelope_with_headroom() {
        let base = unbound_abi::LayerTier::TRANSIENT_POPUP_BASE;
        assert_eq!(ZResolver::resolve_overlay_panel_z(base, 0, 3), base);
        assert_eq!(ZResolver::resolve_overlay_panel_z(base, 1, 3), base + 4);
        assert_eq!(ZResolver::resolve_overlay_panel_z(base, 2, 3), base + 8);
        // 即使极端深层级联子菜单，加上内部 +3 净空后仍严守 `[base, base + 63]`。
        let deep = ZResolver::resolve_overlay_panel_z(base, 25, 3);
        assert_eq!(deep, base + 60);
        assert!(deep + 3 <= base + ZResolver::ENVELOPE_MAX_OFFSET);
    }

    #[test]
    fn portal_leaf_preserves_explicit_relative_local_z_within_envelope() {
        let wco_z = 1_020u16;

        // 浮层域内显式指定合法相对偏移（1..=WIDGET_MAX_OFFSET）时，不得被容器深度覆写导致 Z 序反转。
        let outgoing_z = ZResolver::resolve_leaf_with_headroom(wco_z, 18, 28, 1);
        let backing_z = ZResolver::resolve_leaf_with_headroom(wco_z, 17, 29, 1);
        let main_z = ZResolver::resolve_leaf_with_headroom(wco_z, 16, 30, 1);
        assert_eq!(outgoing_z, 1_048);
        assert_eq!(backing_z, 1_049);
        assert_eq!(main_z, 1_050);
        assert!(outgoing_z < backing_z && backing_z < main_z);

        // 未指定（local_z == 0）仍回退到容器深度 + 1，避免落入容器底板之下。
        assert_eq!(ZResolver::resolve_leaf_with_headroom(wco_z, 6, 0, 1), 1_027);

        // 处于 WIDGET_MAX_OFFSET 边界的显式 local_z 仍受 headroom 钳制，严守 [z_base, z_base + 55]。
        assert_eq!(
            ZResolver::resolve_leaf_with_headroom(wco_z, 4, ZResolver::WIDGET_MAX_OFFSET, 1),
            wco_z + ZResolver::WIDGET_MAX_OFFSET - 1
        );
    }

    #[test]
    fn is_portal_aligns_with_layer_tier_flow_max_boundary() {
        assert!(!ZResolver::is_portal(0));
        assert!(!ZResolver::is_portal(unbound_abi::LayerTier::FLOW_MAX));
        assert!(ZResolver::is_portal(unbound_abi::LayerTier::FLOW_MAX + 1));
        assert!(ZResolver::is_portal(
            unbound_abi::LayerTier::TRANSIENT_POPUP_BASE
        ));
    }

    #[test]
    fn apply_widget_output_uses_envelope_headroom_without_magic_32_cutoff() {
        use unbound_gpu::data::GpuPrimitiveInstance;
        use unbound_input::HitRegion;
        use unbound_math::Rect;
        use unbound_widgets::WidgetOutput;

        let base = unbound_abi::LayerTier::TRANSIENT_POPUP_BASE;
        let depth_z = 4u16; // target_base = base + 5, headroom = 50
        let prim = GpuPrimitiveInstance {
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10, 1.0),
            ..GpuPrimitiveInstance::default()
        };
        // 命中区位于图元上方 +40（超过旧 <= 32 启发式阈值，但仍在包络净空 50 内）。
        let hit = HitRegion::new(
            1,
            unbound_input::HitLayer::Canvas,
            50,
            Rect::new(0.0, 0.0, 10.0, 10.0),
        );
        let mut out = WidgetOutput {
            hit: Some(hit),
            ..WidgetOutput::default()
        };
        out.primitives.push(prim);
        let resolved = ZResolver::apply_widget_output(out, base, depth_z);
        assert_eq!(resolved.primitives[0].depth_u16(), base + 5);
        assert_eq!(
            resolved.hit.as_ref().expect("hit").z,
            u32::from(base + 5 + 40)
        );
        assert_eq!(
            resolved.hit.as_ref().expect("hit").layer,
            unbound_input::HitLayer::from_z(base)
        );
    }

    #[test]
    fn modal_layer_matches_between_widget_and_z_resolver() {
        let base = unbound_abi::LayerTier::MODAL_STACK_BASE;
        let card = unbound_input::HitRegion::new(
            10,
            unbound_input::HitLayer::ModalStack,
            u32::from(base + 64),
            unbound_math::Rect::new(100.0, 100.0, 200.0, 120.0),
        );
        let scrim = unbound_input::HitRegion::new(
            11,
            unbound_input::HitLayer::ModalStack,
            0,
            unbound_math::Rect::new(0.0, 0.0, 800.0, 600.0),
        );
        assert_eq!(card.layer, scrim.layer);
        assert!(card.z > scrim.z);

        let out = unbound_widgets::WidgetOutput {
            hit: Some(card),
            sub_hits: vec![scrim].into(),
            ..unbound_widgets::WidgetOutput::default()
        };
        let resolved = ZResolver::apply_widget_output(out, base, 0);
        assert_eq!(
            resolved.hit.as_ref().expect("card").layer,
            unbound_input::HitLayer::ModalStack
        );
        assert_eq!(
            resolved.sub_hits[0].layer,
            unbound_input::HitLayer::ModalStack
        );
    }
}
