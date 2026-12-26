use crate::{KeyDiscriminator, mix_key};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct KeyScope {
    scope: u64,
}

impl KeyScope {
    #[must_use]
    pub const fn root() -> Self {
        Self { scope: 0 }
    }

    #[must_use]
    pub const fn from_raw(scope: u64) -> Self {
        Self { scope }
    }

    #[must_use]
    pub fn new(discriminator: impl KeyDiscriminator) -> Self {
        Self {
            scope: Self::derive(0, discriminator),
        }
    }

    #[must_use]
    pub const fn const_derive(parent_scope: u64, discriminator: u64) -> u64 {
        const FNV_OFFSET_BASIS: u64 = 0xCBF2_9CE4_8422_2325;
        const FNV_PRIME: u64 = 0x100000001b3;
        let base = if parent_scope == 0 {
            FNV_OFFSET_BASIS
        } else {
            parent_scope
        };
        let mut hash = base ^ discriminator;
        hash = hash.wrapping_mul(FNV_PRIME);
        if hash == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            hash
        }
    }

    #[must_use]
    pub const fn const_key(scope: u64, discriminator: u64) -> u64 {
        if scope == 0 {
            discriminator
        } else {
            mix_key(scope, discriminator)
        }
    }

    #[inline]
    pub fn derive(parent_scope: u64, discriminator: impl KeyDiscriminator) -> u64 {
        Self::const_derive(parent_scope, discriminator.into_u64())
    }

    #[must_use]
    pub fn scope(&self, discriminator: impl KeyDiscriminator) -> Self {
        Self {
            scope: Self::derive(self.scope, discriminator),
        }
    }

    #[must_use]
    pub fn key(&self, discriminator: impl KeyDiscriminator) -> u64 {
        let disc = discriminator.into_u64();
        if self.scope == 0 {
            disc
        } else {
            mix_key(self.scope, disc)
        }
    }

    #[must_use]
    pub const fn raw(&self) -> u64 {
        self.scope
    }

    #[must_use]
    pub const fn is_root(&self) -> bool {
        self.scope == 0
    }

    #[inline]
    #[must_use]
    pub fn matches(&self, node: u64, discriminator: impl KeyDiscriminator) -> bool {
        self.key(discriminator) == node
    }

    #[must_use]
    pub fn find_index(&self, node: u64, count: usize) -> Option<usize> {
        (0..count).find(|&idx| self.key(idx) == node)
    }
}
