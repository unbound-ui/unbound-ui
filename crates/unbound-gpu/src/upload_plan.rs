#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UploadPlan {
    pub(crate) patch_count: u32,
    pub(crate) bytes: u32,
    pub(crate) ring_offset: u32,
    pub(crate) full_upload: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct UploadGeneration {
    committed: u64,
    staged: Option<u64>,
}

impl UploadGeneration {
    #[must_use]
    pub(crate) const fn empty() -> Self {
        Self {
            committed: u64::MAX,
            staged: None,
        }
    }

    #[must_use]
    pub(crate) fn needs_full(&self, generation: u64) -> bool {
        self.committed != generation
    }

    pub(crate) fn stage(&mut self, generation: u64) {
        self.staged = Some(generation);
    }

    pub(crate) fn commit(&mut self) {
        if let Some(generation) = self.staged.take() {
            self.committed = generation;
        }
    }

    #[must_use]
    pub(crate) const fn committed_generation(&self) -> Option<u64> {
        if self.committed == u64::MAX {
            None
        } else {
            Some(self.committed)
        }
    }

    pub(crate) fn invalidate(&mut self) {
        self.committed = u64::MAX;
        self.staged = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{UploadGeneration, UploadPlan};

    #[test]
    fn a_staged_generation_is_claimed_only_after_the_frame_reached_the_gpu() {
        let mut generation = UploadGeneration::empty();
        assert!(generation.needs_full(1), "an empty pool has to be filled");

        generation.stage(1);
        assert!(
            generation.needs_full(1),
            "a staged generation is not a committed one"
        );

        generation.commit();
        assert!(
            !generation.needs_full(1),
            "the committed generation is already in the pool"
        );
        assert!(
            generation.needs_full(2),
            "a new scene has to be uploaded in full"
        );
    }

    #[test]
    fn a_failed_frame_keeps_the_generation_unclaimed() {
        let mut generation = UploadGeneration::empty();
        generation.stage(7);
        assert!(generation.needs_full(7));
        generation.stage(7);
        generation.commit();
        assert!(!generation.needs_full(7));
    }

    #[test]
    fn an_invalidated_pool_has_to_be_filled_again() {
        let mut generation = UploadGeneration::empty();
        generation.stage(3);
        generation.commit();
        assert!(!generation.needs_full(3));
        generation.invalidate();
        assert!(generation.needs_full(3));
    }

    #[test]
    fn committed_generation_returns_none_when_empty_or_invalidated() {
        let mut generation = UploadGeneration::empty();
        assert_eq!(generation.committed_generation(), None);
        generation.stage(42);
        assert_eq!(generation.committed_generation(), None);
        generation.commit();
        assert_eq!(generation.committed_generation(), Some(42));
        generation.invalidate();
        assert_eq!(generation.committed_generation(), None);
    }

    #[test]
    fn upload_plan_default_is_empty() {
        let plan = UploadPlan::default();
        assert_eq!(plan.patch_count, 0);
        assert_eq!(plan.bytes, 0);
        assert_eq!(plan.ring_offset, 0);
        assert!(!plan.full_upload);
    }
}
