//! lang-allow: 中文注释与文档
//! `ViewBuilder` 键作用域扩展接缝（为后续并行工单 `[3/6]` `with_key_scope` 与 `MountedKey` 预留正交边界）。

use crate::ViewBuilder;
use crate::key_scope::KeyScope;

impl<'a> ViewBuilder<'a> {
    /// 获取当前生效的作用域对象。
    #[must_use]
    pub fn key_scope(&self) -> KeyScope {
        self.key_scope
    }
}
