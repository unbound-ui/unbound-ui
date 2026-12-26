#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AssetId(pub u32);

impl AssetId {
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AssetKind {
    Image,
    Vector,
    Font,
    Raw,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedAsset {
    pub kind: AssetKind,
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl DecodedAsset {
    #[must_use]
    pub fn raw(bytes: Vec<u8>) -> Self {
        Self {
            kind: AssetKind::Raw,
            bytes,
            width: 0,
            height: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AssetError {
    QueueFull,
    Decode(String),
    Staging(crate::ring::StagingError),
    WorkerGone,
}

impl core::fmt::Display for AssetError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::QueueFull => write!(f, "the asset request queue is full"),
            Self::Decode(message) => write!(f, "decode failed: {message}"),
            Self::Staging(error) => write!(f, "{error}"),
            Self::WorkerGone => write!(f, "a decode worker died"),
        }
    }
}

impl std::error::Error for AssetError {}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QueueFamily(pub u32);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ImageLayout {
    Undefined,
    TransferSrc,
    TransferDst,
    ShaderReadOnly,
}

pub mod bits {
    pub const TRANSFER: u32 = 0x0000_1000;
    pub const FRAGMENT_SHADER: u32 = 0x0080_0000;
    pub const COMPUTE_SHADER: u32 = 0x0000_8000;
    pub const TRANSFER_WRITE: u32 = 0x0000_0800;
    pub const SHADER_READ: u32 = 0x0020_0000;
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct OwnershipTransfer {
    pub from: QueueFamily,
    pub to: QueueFamily,
    pub old_layout: ImageLayout,
    pub new_layout: ImageLayout,
    pub timeline_value: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TransferBarrier {
    pub src_stage: u32,
    pub dst_stage: u32,
    pub src_access: u32,
    pub dst_access: u32,
    pub src_family: QueueFamily,
    pub dst_family: QueueFamily,
    pub old_layout: ImageLayout,
    pub new_layout: ImageLayout,
}

#[must_use]
pub fn ownership_barrier(transfer: &OwnershipTransfer) -> TransferBarrier {
    TransferBarrier {
        src_stage: bits::TRANSFER,
        dst_stage: bits::FRAGMENT_SHADER | bits::COMPUTE_SHADER,
        src_access: bits::TRANSFER_WRITE,
        dst_access: bits::SHADER_READ,
        src_family: transfer.from,
        dst_family: transfer.to,
        old_layout: transfer.old_layout,
        new_layout: transfer.new_layout,
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TimelineGate {
    value: u64,
}

impl Default for TimelineGate {
    fn default() -> Self {
        Self::new()
    }
}

impl TimelineGate {
    #[must_use]
    pub const fn new() -> Self {
        Self { value: 0 }
    }

    #[must_use]
    pub const fn next_value(&self) -> u64 {
        self.value.saturating_add(1)
    }

    pub fn signal(&mut self, value: u64) {
        if value > self.value {
            self.value = value;
        }
    }

    #[must_use]
    pub const fn signalled(&self) -> u64 {
        self.value
    }

    #[must_use]
    pub const fn is_ready(&self, value: u64) -> bool {
        self.value >= value
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AssetStatus {
    Pending,
    Staged,
    Ready,
    Failed,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Placeholder {
    Real,
    LowResolution,
    Skeleton,
}

#[must_use]
pub const fn placeholder_for(status: AssetStatus) -> Placeholder {
    match status {
        AssetStatus::Ready => Placeholder::Real,
        AssetStatus::Pending | AssetStatus::Staged => Placeholder::Skeleton,
        AssetStatus::Failed => Placeholder::LowResolution,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_barrier_releases_on_the_transfer_side_and_acquires_on_the_graphics_side() {
        let transfer = OwnershipTransfer {
            from: QueueFamily(1),
            to: QueueFamily(0),
            old_layout: ImageLayout::TransferDst,
            new_layout: ImageLayout::ShaderReadOnly,
            timeline_value: 7,
        };
        let barrier = ownership_barrier(&transfer);
        assert_eq!(barrier.src_stage, bits::TRANSFER);
        assert_eq!(barrier.src_access, bits::TRANSFER_WRITE);
        assert_eq!(barrier.dst_access, bits::SHADER_READ);
        assert_eq!(barrier.src_family, QueueFamily(1));
        assert_eq!(barrier.dst_family, QueueFamily(0));
        assert_eq!(barrier.new_layout, ImageLayout::ShaderReadOnly);
    }

    #[test]
    fn the_gate_only_moves_forward() {
        let mut gate = TimelineGate::new();
        assert_eq!(gate.next_value(), 1);
        gate.signal(3);
        assert_eq!(gate.signalled(), 3);
        assert!(gate.is_ready(2));
        assert!(gate.is_ready(3));
        assert!(!gate.is_ready(4));
        gate.signal(1);
        assert_eq!(gate.signalled(), 3);
        gate.signal(u64::MAX);
        assert_eq!(gate.next_value(), u64::MAX);
    }

    #[test]
    fn a_pending_asset_never_blocks_the_frame() {
        assert_eq!(placeholder_for(AssetStatus::Ready), Placeholder::Real);
        assert_eq!(placeholder_for(AssetStatus::Pending), Placeholder::Skeleton);
        assert_eq!(placeholder_for(AssetStatus::Staged), Placeholder::Skeleton);
        assert_eq!(
            placeholder_for(AssetStatus::Failed),
            Placeholder::LowResolution
        );
    }
}
