use unbound_widgets::diff::SceneDiff;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FrameSize {
    pub physical: (u32, u32),
    pub logical: (f32, f32),
}

#[must_use]
pub fn frame_size(chain_extent: (u32, u32), scale: f32) -> FrameSize {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let physical = (chain_extent.0.max(1), chain_extent.1.max(1));
    FrameSize {
        physical,
        logical: (physical.0 as f32 / scale, physical.1 as f32 / scale),
    }
}

#[must_use]
pub fn needs_rebuild(requested: (u32, u32), committed_request: (u32, u32), dirty: bool) -> bool {
    dirty || requested != committed_request
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct UploadPlan<'a> {
    pub generation: u64,
    pub ranges: &'a [(u32, u32)],
}

#[must_use]
pub fn upload_plan<'a>(generation: u64, diff: &'a SceneDiff, dropped: bool) -> UploadPlan<'a> {
    let mut generation = generation;
    if diff.bumps_generation() {
        generation = generation.wrapping_add(1);
    }
    if dropped {
        return UploadPlan {
            generation: generation.wrapping_add(1),
            ranges: &[],
        };
    }
    UploadPlan {
        generation,
        ranges: diff.ranges(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_widgets::diff::SceneDiff;

    #[test]
    fn the_layout_follows_the_committed_extent() {
        let size = frame_size((1919, 1039), 1.5);
        assert_eq!(size.physical, (1919, 1039));
        assert!((size.logical.0 - 1919.0 / 1.5).abs() < 1e-4);
        assert!((size.logical.1 - 1039.0 / 1.5).abs() < 1e-4);
    }

    #[test]
    fn a_broken_scale_falls_back_to_one() {
        let size = frame_size((800, 600), 0.0);
        assert_eq!(size.logical, (800.0, 600.0));
        let size = frame_size((800, 600), f32::NAN);
        assert_eq!(size.logical, (800.0, 600.0));
    }

    #[test]
    fn a_one_pixel_difference_does_not_rebuild_forever() {
        assert!(
            !needs_rebuild((1920, 1040), (1920, 1040), false),
            "the request did not change"
        );
        assert!(
            needs_rebuild((1921, 1040), (1920, 1040), false),
            "the window asked for a different size"
        );
        assert!(
            needs_rebuild((1920, 1040), (1920, 1040), true),
            "the driver asked for a rebuild"
        );
    }

    #[test]
    fn a_dropped_frame_forces_a_full_upload() {
        let diff = SceneDiff::Ranges(vec![(3, 4)]);
        let plan = upload_plan(7, &diff, true);
        assert!(
            plan.ranges.is_empty(),
            "a patch would repair the wrong slices"
        );
        assert_ne!(
            plan.generation, 7,
            "the generation has to move so the renderer re-uploads everything"
        );
    }

    #[test]
    fn an_uploaded_frame_keeps_its_patch() {
        let diff = SceneDiff::Ranges(vec![(3, 4)]);
        let plan = upload_plan(7, &diff, false);
        assert_eq!(plan.ranges, &[(3, 4)]);
        assert_eq!(plan.generation, 7);
    }

    #[test]
    fn a_shape_change_moves_the_generation() {
        let plan = upload_plan(7, &SceneDiff::Whole, false);
        assert_eq!(plan.generation, 8);
        assert!(plan.ranges.is_empty());
    }
}
