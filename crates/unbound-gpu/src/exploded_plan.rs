use ash::vk;

#[derive(Copy, Clone, Debug)]
pub(crate) struct ExplodedFramePlan {
    pub(crate) seg3d_count: u32,
    pub(crate) overlay_2d_start: u32,
    pub(crate) overlay_2d_count: u32,
    pub(crate) stage_start: u32,
    pub(crate) stage_count: u32,
    pub(crate) host_scissor: vk::Rect2D,
    pub(crate) params_bda: u64,
    pub(crate) freeze_custom_viewports: bool,
}

impl ExplodedFramePlan {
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
