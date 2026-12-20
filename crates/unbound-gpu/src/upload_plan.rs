//! 持久化池上传计划与代次确认状态机。
//!
//! 本模块为纯 CPU 逻辑，零 Vulkan 设备依赖，可在任意无 GPU 环境下独立单测。

/// 单帧场景上传计划（补丁数量、暂存字节数、瞬态环偏移与是否全量上传）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UploadPlan {
    pub(crate) patch_count: u32,
    pub(crate) bytes: u32,
    pub(crate) ring_offset: u32,
    pub(crate) full_upload: bool,
}

/// 持久化池当前所处的上传版本号追踪器（仅在帧成功提交到 GPU 后才确认）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct UploadGeneration {
    /// 池中当前已确认持有的版本号。
    committed: u64,
    /// 当前帧已暂存但尚未确认的版本号。
    staged: Option<u64>,
}

impl UploadGeneration {
    /// 尚无任何已上传内容的初始状态。
    #[must_use]
    pub(crate) const fn empty() -> Self {
        Self {
            committed: u64::MAX,
            staged: None,
        }
    }

    /// 判断当前场景是否需要全量上传。
    #[must_use]
    pub(crate) fn needs_full(&self, generation: u64) -> bool {
        self.committed != generation
    }

    /// 为即将绘制的帧暂存版本号。
    pub(crate) fn stage(&mut self, generation: u64) {
        self.staged = Some(generation);
    }

    /// 确认已暂存的版本号：帧已成功送达 GPU。
    pub(crate) fn commit(&mut self) {
        if let Some(generation) = self.staged.take() {
            self.committed = generation;
        }
    }

    /// 返回已提交到 GPU 的主窗场景代数（未提交或已失效时为 `None`）。
    #[must_use]
    pub(crate) const fn committed_generation(&self) -> Option<u64> {
        if self.committed == u64::MAX {
            None
        } else {
            Some(self.committed)
        }
    }

    /// 重置池版本号：强制下一帧执行全量上传。
    pub(crate) fn invalidate(&mut self) {
        self.committed = u64::MAX;
        self.staged = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{UploadGeneration, UploadPlan};

    /// 暂存版本号在帧真正送达 GPU 前不得被确认，防止失败帧导致后续画面永久停留在旧状态。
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

    /// 未送达 GPU 的失败帧不得确认版本号。
    #[test]
    fn a_failed_frame_keeps_the_generation_unclaimed() {
        let mut generation = UploadGeneration::empty();
        generation.stage(7);
        // 帧失败：不提交版本号。
        assert!(generation.needs_full(7));
        // 下一次尝试必须重新全量上传。
        generation.stage(7);
        generation.commit();
        assert!(!generation.needs_full(7));
    }

    /// 发生搬迁的池块必须重新填充。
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
