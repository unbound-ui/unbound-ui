use core::ffi::c_void;

use crate::action::RawAction;
use crate::desc::{RawNodeDesc, RawNodeId};

pub const ABI_VERSION: u32 = 4;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub struct ByteBuffer {
    pub ptr: *mut u8,
    pub capacity: u32,
    pub len: u32,
}

impl ByteBuffer {
    #[inline]
    #[must_use]
    pub fn is_valid(&self) -> bool {
        if self.len > self.capacity {
            return false;
        }
        if self.capacity > 0 && self.ptr.is_null() {
            return false;
        }
        usize::try_from(self.capacity).is_ok_and(|cap| cap <= isize::MAX as usize)
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct HostAllocatorVTable {
    pub alloc: unsafe extern "C" fn(size: usize, align: usize) -> *mut u8,
    pub dealloc: unsafe extern "C" fn(ptr: *mut u8, size: usize, align: usize),
    pub realloc: unsafe extern "C" fn(
        ptr: *mut u8,
        old_size: usize,
        align: usize,
        new_size: usize,
    ) -> *mut u8,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct HostRenderContext {
    pub abi_version: u32,
    pub struct_size: u32,
    pub state_generation: u64,
    pub ctx: *mut c_void,

    pub push_node: unsafe extern "C" fn(
        ctx: *mut c_void,
        parent: RawNodeId,
        desc: *const RawNodeDesc,
    ) -> RawNodeId,
    pub set_text:
        unsafe extern "C" fn(ctx: *mut c_void, node: RawNodeId, ptr: *const u8, len: usize),
    pub bind_action: unsafe extern "C" fn(ctx: *mut c_void, node: RawNodeId, action: RawAction),
    pub finish: unsafe extern "C" fn(ctx: *mut c_void, root: RawNodeId),
}

impl HostRenderContext {
    #[inline]
    pub unsafe fn push(&self, parent: RawNodeId, desc: *const RawNodeDesc) -> RawNodeId {
        if desc.is_null() || !desc.is_aligned() {
            return RawNodeId(crate::desc::NO_NODE);
        }
        // SAFETY: Forwarded to the host callback which validates `ctx`;
        // null and unaligned `desc` pointers are rejected above.
        unsafe { (self.push_node)(self.ctx, parent, desc) }
    }

    #[inline]
    pub unsafe fn text(&self, node: RawNodeId, ptr: *const u8, len: usize) {
        if len > isize::MAX as usize || (ptr.is_null() && len > 0) {
            return;
        }
        // SAFETY: Forwarded to the host callback; invalid slice lengths and null non-empty pointers are rejected above.
        unsafe { (self.set_text)(self.ctx, node, ptr, len) }
    }

    #[inline]
    pub fn bind(&self, node: RawNodeId, action: RawAction) {
        // SAFETY: host 负责校验 `ctx`；action 为 POD 值。
        unsafe { (self.bind_action)(self.ctx, node, action) }
    }

    #[inline]
    pub fn done(&self, root: RawNodeId) {
        // SAFETY: host 负责校验 `ctx`。
        unsafe { (self.finish)(self.ctx, root) }
    }

    #[inline]
    #[must_use]
    pub fn is_connected(&self) -> bool {
        !self.ctx.is_null()
            && self.abi_version == ABI_VERSION
            && self.struct_size as usize >= core::mem::size_of::<Self>()
    }
}

impl Default for HostRenderContext {
    fn default() -> Self {
        Self {
            abi_version: ABI_VERSION,
            struct_size: core::mem::size_of::<Self>() as u32,
            state_generation: 0,
            ctx: core::ptr::null_mut(),
            push_node: no_push,
            set_text: no_set_text,
            bind_action: no_bind,
            finish: no_finish,
        }
    }
}

unsafe extern "C" fn no_push(
    _ctx: *mut c_void,
    _parent: RawNodeId,
    _desc: *const RawNodeDesc,
) -> RawNodeId {
    RawNodeId(crate::desc::NO_NODE)
}
unsafe extern "C" fn no_set_text(
    _ctx: *mut c_void,
    _node: RawNodeId,
    _ptr: *const u8,
    _len: usize,
) {
}
unsafe extern "C" fn no_bind(_ctx: *mut c_void, _node: RawNodeId, _action: RawAction) {}
unsafe extern "C" fn no_finish(_ctx: *mut c_void, _root: RawNodeId) {}

pub type GuestState = *mut c_void;

#[repr(C)]
#[derive(Copy, Clone)]
pub struct GuestPluginVTable {
    pub abi_version: u32,
    pub struct_size: u32,
    pub state_schema_hash: u64,

    pub on_load: unsafe extern "C" fn(host_alloc: *const HostAllocatorVTable),
    pub on_unload: unsafe extern "C" fn(),

    pub init_state: unsafe extern "C" fn() -> GuestState,
    pub drop_state: unsafe extern "C" fn(state: GuestState),

    pub adopt_state: unsafe extern "C" fn(state: GuestState),
    pub migrate_export: unsafe extern "C" fn(state: GuestState, out: *mut ByteBuffer),
    pub migrate_import: unsafe extern "C" fn(buf_ptr: *const u8, buf_len: usize) -> GuestState,

    pub reduce: unsafe extern "C" fn(state: GuestState, action: *const RawAction),
    pub build_view: unsafe extern "C" fn(state: GuestState, ctx: *mut HostRenderContext),
    pub snapshot: unsafe extern "C" fn(state: GuestState, out: *mut ByteBuffer),
}

impl GuestPluginVTable {
    #[inline]
    #[must_use]
    pub fn is_compatible(&self) -> bool {
        self.abi_version == ABI_VERSION
            && (self.struct_size as usize) >= core::mem::size_of::<Self>()
    }
}

// SAFETY: 该虚表仅由函数指针与整数构成。
unsafe impl Send for GuestPluginVTable {}
unsafe impl Sync for GuestPluginVTable {}

impl core::fmt::Debug for GuestPluginVTable {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("GuestPluginVTable")
            .field("abi_version", &self.abi_version)
            .field(
                "state_schema_hash",
                &format_args!("{:#018x}", self.state_schema_hash),
            )
            .finish_non_exhaustive()
    }
}

pub const GUEST_ENTRY_SYMBOL: &[u8] = b"unbound_guest_entry\0";

pub type GuestEntryFn = unsafe extern "C" fn() -> *const GuestPluginVTable;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AbiCompat {
    Ok,
    HostTooOld { host: u32, guest: u32 },
    GuestTooOld { host: u32, guest: u32 },
}

#[must_use]
pub fn check_abi(guest_version: u32) -> AbiCompat {
    if guest_version == ABI_VERSION {
        AbiCompat::Ok
    } else if guest_version > ABI_VERSION {
        AbiCompat::HostTooOld {
            host: ABI_VERSION,
            guest: guest_version,
        }
    } else {
        AbiCompat::GuestTooOld {
            host: ABI_VERSION,
            guest: guest_version,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StateHandoff {
    ZeroCopy,
    Migrate,
    Fresh,
}

#[must_use]
pub fn classify_handoff(old_hash: Option<u64>, new_hash: u64) -> StateHandoff {
    match old_hash {
        None => StateHandoff::Fresh,
        Some(h) if h == new_hash => StateHandoff::ZeroCopy,
        Some(_) => StateHandoff::Migrate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_version_checks() {
        assert_eq!(check_abi(ABI_VERSION), AbiCompat::Ok);
        assert!(matches!(
            check_abi(ABI_VERSION + 1),
            AbiCompat::HostTooOld { .. }
        ));
        assert!(matches!(
            check_abi(ABI_VERSION - 1),
            AbiCompat::GuestTooOld { .. }
        ));
    }

    #[test]
    fn handoff_classification() {
        assert_eq!(classify_handoff(None, 42), StateHandoff::Fresh);
        assert_eq!(classify_handoff(Some(42), 42), StateHandoff::ZeroCopy);
        assert_eq!(classify_handoff(Some(41), 42), StateHandoff::Migrate);
    }

    #[test]
    fn default_context_is_inert_but_callable() {
        let ctx = HostRenderContext::default();
        assert_eq!(ctx.abi_version, ABI_VERSION);
        assert!(!ctx.is_connected());
        unsafe {
            assert!(ctx.push(RawNodeId::ROOT, core::ptr::null()).is_none());
            ctx.text(RawNodeId::ROOT, core::ptr::null(), 0);
        }
        ctx.bind(RawNodeId::ROOT, RawAction::NONE);
        ctx.done(RawNodeId::ROOT);
    }

    #[test]
    fn entry_symbol_is_nul_terminated() {
        assert_eq!(*GUEST_ENTRY_SYMBOL.last().unwrap(), 0);
        assert_eq!(
            &GUEST_ENTRY_SYMBOL[..GUEST_ENTRY_SYMBOL.len() - 1],
            b"unbound_guest_entry"
        );
    }

    #[test]
    fn byte_buffer_validates_null_and_bounds() {
        let empty = ByteBuffer::default();
        assert!(empty.is_valid());

        let null_with_cap = ByteBuffer {
            ptr: core::ptr::null_mut(),
            capacity: 16,
            len: 0,
        };
        assert!(!null_with_cap.is_valid());

        let mut storage = [0u8; 8];
        let overflow_len = ByteBuffer {
            ptr: storage.as_mut_ptr(),
            capacity: 8,
            len: 9,
        };
        assert!(!overflow_len.is_valid());

        let valid = ByteBuffer {
            ptr: storage.as_mut_ptr(),
            capacity: 8,
            len: 4,
        };
        assert!(valid.is_valid());
    }

    #[test]
    fn host_render_context_guards_null_desc_and_null_nonzero_text() {
        unsafe extern "C" fn panic_push(
            _ctx: *mut c_void,
            _parent: RawNodeId,
            _desc: *const RawNodeDesc,
        ) -> RawNodeId {
            panic!("push_node must not be invoked with null desc");
        }
        unsafe extern "C" fn panic_text(
            _ctx: *mut c_void,
            _node: RawNodeId,
            _ptr: *const u8,
            _len: usize,
        ) {
            panic!("set_text must not be invoked with null ptr and len > 0");
        }

        let mut dummy = 0u8;
        let ctx = HostRenderContext {
            ctx: core::ptr::addr_of_mut!(dummy).cast(),
            push_node: panic_push,
            set_text: panic_text,
            ..HostRenderContext::default()
        };
        assert!(ctx.is_connected());
        unsafe {
            assert!(ctx.push(RawNodeId::ROOT, core::ptr::null()).is_none());
            ctx.text(RawNodeId::ROOT, core::ptr::null(), 16);
        }

        let truncated = HostRenderContext {
            struct_size: 4,
            ..ctx
        };
        assert!(!truncated.is_connected());
    }

    #[test]
    fn host_render_context_guards_unaligned_desc_and_oversized_text_len() {
        unsafe extern "C" fn panic_push(
            _ctx: *mut c_void,
            _parent: RawNodeId,
            _desc: *const RawNodeDesc,
        ) -> RawNodeId {
            panic!("push_node must not be invoked with unaligned desc");
        }
        unsafe extern "C" fn panic_text(
            _ctx: *mut c_void,
            _node: RawNodeId,
            _ptr: *const u8,
            _len: usize,
        ) {
            panic!("set_text must not be invoked with len > isize::MAX");
        }

        let mut dummy = [0u8; 16];
        let ctx = HostRenderContext {
            ctx: dummy.as_mut_ptr().cast(),
            push_node: panic_push,
            set_text: panic_text,
            ..HostRenderContext::default()
        };
        let unaligned_addr = (dummy.as_ptr() as usize) | 1;
        let unaligned_desc = unaligned_addr as *const RawNodeDesc;
        assert!(!unaligned_desc.is_aligned());

        unsafe {
            assert!(ctx.push(RawNodeId::ROOT, unaligned_desc).is_none());
            ctx.text(RawNodeId::ROOT, dummy.as_ptr(), (isize::MAX as usize) + 1);
            ctx.text(RawNodeId::ROOT, dummy.as_ptr(), usize::MAX);
        }
    }
}
