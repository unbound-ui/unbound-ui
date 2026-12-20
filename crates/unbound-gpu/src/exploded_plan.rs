//! 单帧爆炸视图 3D/2D 双段录制计划（ADR-0111）。
//!
//! 本模块为纯 CPU 计划数据，零 Vulkan 设备依赖，可在任意无 GPU 环境下独立单测。

use ash::vk;

/// 单帧爆炸视图 3D/2D 双段录制计划（仅在爆炸视图激活时构建）。
#[derive(Copy, Clone, Debug)]
pub(crate) struct ExplodedFramePlan {
    /// 3D 爆炸段总图元数（宿主 3D 图元 + 毛玻璃 3D 代理 + 可选层线框），位于 `[0..seg3d_count)`。
    pub(crate) seg3d_count: u32,
    /// 2D 屏幕叠加段起始偏移与数量（DevTools 抽屉 + HUD + 2D 标签）。
    pub(crate) overlay_2d_start: u32,
    pub(crate) overlay_2d_count: u32,
    /// 可选语义舞台暗场底板起始偏移与数量（位于 `host_content_vp` 2D 最底层）。
    pub(crate) stage_start: u32,
    pub(crate) stage_count: u32,
    /// 3D 段外扩整数物理像素硬件 Scissor（严格隔离 `host_content_vp`）。
    pub(crate) host_scissor: vk::Rect2D,
    /// 本帧槽位对应的 `ExplodedViewParamsBuf` BDA 地址。
    pub(crate) params_bda: u64,
    /// 是否冻结 `CustomViewport` 离屏刷新。
    pub(crate) freeze_custom_viewports: bool,
}

impl ExplodedFramePlan {
    /// 计算本帧爆炸视图提交的总图元数量（3D 段 + 2D 叠加段 + 舞台暗场底板，饱和加法）。
    #[must_use]
    pub(crate) const fn total_submitted(&self) -> u32 {
        self.seg3d_count
            .saturating_add(self.overlay_2d_count)
            .saturating_add(self.stage_count)
    }
}

#[cfg(test)]
mod tests {
    use super::ExplodedFramePlan;
    use ash::vk;

    #[test]
    fn total_submitted_sums_all_segments_with_saturation() {
        let plan = ExplodedFramePlan {
            seg3d_count: 120,
            overlay_2d_start: 120,
            overlay_2d_count: 35,
            stage_start: 155,
            stage_count: 4,
            host_scissor: vk::Rect2D::default(),
            params_bda: 0x1000,
            freeze_custom_viewports: true,
        };
        assert_eq!(plan.total_submitted(), 159);

        let saturating = ExplodedFramePlan {
            seg3d_count: u32::MAX,
            overlay_2d_count: 10,
            stage_count: 2,
            ..plan
        };
        assert_eq!(saturating.total_submitted(), u32::MAX);
    }

    #[test]
    fn exploded_frame_plan_preserves_scissor_and_freeze_flag() {
        let scissor = vk::Rect2D {
            offset: vk::Offset2D { x: 16, y: 24 },
            extent: vk::Extent2D {
                width: 800,
                height: 600,
            },
        };
        let plan = ExplodedFramePlan {
            seg3d_count: 10,
            overlay_2d_start: 10,
            overlay_2d_count: 5,
            stage_start: 15,
            stage_count: 1,
            host_scissor: scissor,
            params_bda: 0xDEAD_BEEF,
            freeze_custom_viewports: false,
        };
        assert_eq!(plan.host_scissor, scissor);
        assert_eq!(plan.params_bda, 0xDEAD_BEEF);
        assert!(!plan.freeze_custom_viewports);
    }
}
