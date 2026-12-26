#![forbid(unsafe_op_in_unsafe_fn)]

use core::ffi::c_void;
use std::alloc::GlobalAlloc as _;
use std::path::{Path, PathBuf};

use libloading::{Library, Symbol};
use unbound_abi::action::RawAction;
use unbound_abi::desc::{RawNodeDesc, RawNodeId};
use unbound_abi::plugin::{
    ABI_VERSION, AbiCompat, ByteBuffer, GUEST_ENTRY_SYMBOL, GuestEntryFn, GuestPluginVTable,
    GuestState, HostAllocatorVTable, HostRenderContext, check_abi, classify_handoff,
};

pub use unbound_abi::plugin::{ABI_VERSION as GUEST_ABI_VERSION, StateHandoff};

#[derive(Debug)]
pub enum HostError {
    Load(libloading::Error),
    MissingEntry,
    Abi(AbiCompat),
    Io(std::io::Error),
    NoGuest,
}

impl core::fmt::Display for HostError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Load(error) => write!(f, "failed to load guest library: {error}"),
            Self::MissingEntry => write!(f, "guest does not export unbound_guest_entry"),
            Self::Abi(compat) => write!(f, "guest ABI mismatch: {compat:?}"),
            Self::Io(error) => write!(f, "shadow copy failed: {error}"),
            Self::NoGuest => write!(f, "no guest is mounted"),
        }
    }
}

impl std::error::Error for HostError {}

impl From<libloading::Error> for HostError {
    fn from(error: libloading::Error) -> Self {
        Self::Load(error)
    }
}

impl From<std::io::Error> for HostError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Clone, Debug)]
pub struct HostNode {
    pub id: RawNodeId,
    pub parent: RawNodeId,
    pub desc: RawNodeDesc,
    pub text: String,
    pub action: Option<RawAction>,
    pub children: Vec<RawNodeId>,
}

const MAX_ARENA_NODES: usize = 1_000_000;

const MAX_POOLED_NODES: usize = 4_096;

const MAX_POOLED_NODE_TEXT_CAP: usize = 4_096;

const MAX_POOLED_NODE_CHILDREN_CAP: usize = 64;

const MAX_NODE_TEXT_BYTES: usize = 16 * 1024 * 1024;

const MAX_STATE_EXPORT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Default, Debug)]
pub struct NodeArena {
    nodes: Vec<HostNode>,
    node_pool: Vec<HostNode>,
    roots: Vec<RawNodeId>,
    finished_root: Option<RawNodeId>,
}

impl NodeArena {
    pub fn clear(&mut self) {
        for mut node in self.nodes.drain(..) {
            if self.node_pool.len() < MAX_POOLED_NODES {
                node.text.clear();
                if node.text.capacity() > MAX_POOLED_NODE_TEXT_CAP {
                    node.text.shrink_to(MAX_POOLED_NODE_TEXT_CAP);
                }
                node.children.clear();
                if node.children.capacity() > MAX_POOLED_NODE_CHILDREN_CAP {
                    node.children.shrink_to(MAX_POOLED_NODE_CHILDREN_CAP);
                }
                node.action = None;
                self.node_pool.push(node);
            }
        }
        self.roots.clear();
        self.finished_root = None;
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    #[must_use]
    pub fn nodes(&self) -> &[HostNode] {
        &self.nodes
    }

    #[must_use]
    pub fn roots(&self) -> &[RawNodeId] {
        &self.roots
    }

    #[must_use]
    pub fn finished_root(&self) -> Option<RawNodeId> {
        self.finished_root
    }

    #[inline]
    fn slot_of(&self, id: RawNodeId) -> Option<usize> {
        let slot = id.0.checked_sub(1)? as usize;
        (slot < self.nodes.len()).then_some(slot)
    }

    #[must_use]
    pub fn get(&self, id: RawNodeId) -> Option<&HostNode> {
        self.slot_of(id).map(|slot| &self.nodes[slot])
    }

    fn push(&mut self, parent: RawNodeId, desc: RawNodeDesc) -> RawNodeId {
        if self.nodes.len() >= MAX_ARENA_NODES {
            return RawNodeId::ROOT;
        }
        let id = RawNodeId(self.nodes.len() as u32 + 1);
        if parent.is_none() || parent == RawNodeId::ROOT {
            self.roots.push(id);
        } else if let Some(slot) = self.slot_of(parent) {
            self.nodes[slot].children.push(id);
        }
        let node = if let Some(mut recycled) = self.node_pool.pop() {
            recycled.id = id;
            recycled.parent = parent;
            recycled.desc = desc;
            recycled
        } else {
            HostNode {
                id,
                parent,
                desc,
                text: String::new(),
                action: None,
                children: Vec::new(),
            }
        };
        self.nodes.push(node);
        id
    }

    fn set_text(&mut self, id: RawNodeId, text: &str) {
        if let Some(slot) = self.slot_of(id) {
            self.nodes[slot].text.clear();
            self.nodes[slot].text.push_str(text);
        }
    }

    fn bind(&mut self, id: RawNodeId, action: RawAction) {
        if let Some(slot) = self.slot_of(id) {
            self.nodes[slot].action = Some(action);
        }
    }

    fn finish(&mut self, root: RawNodeId) {
        self.finished_root = Some(root);
    }
}

pub struct GuestHost {
    library: Option<Library>,
    vtable: Option<GuestPluginVTable>,
    state: GuestState,
    schema_hash: Option<u64>,
    alloc: &'static HostAllocatorVTable,
    arena: NodeArena,
    generation: u64,
    loads: u32,
    shadow_counter: u32,
    shadows: Vec<PathBuf>,
    library_shadow: Option<PathBuf>,
}

impl core::fmt::Debug for GuestHost {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("GuestHost")
            .field("mounted", &self.vtable.is_some())
            .field("schema_hash", &self.schema_hash)
            .field("generation", &self.generation)
            .field("loads", &self.loads)
            .field("nodes", &self.arena.len())
            .finish_non_exhaustive()
    }
}

impl Default for GuestHost {
    fn default() -> Self {
        Self::new()
    }
}

impl GuestHost {
    #[must_use]
    pub fn new() -> Self {
        Self {
            library: None,
            vtable: None,
            state: core::ptr::null_mut(),
            schema_hash: None,
            alloc: &SYSTEM_ALLOCATOR,
            arena: NodeArena::default(),
            generation: 0,
            loads: 0,
            shadow_counter: 0,
            shadows: Vec::new(),
            library_shadow: None,
        }
    }

    #[must_use]
    pub fn with_allocator(alloc: HostAllocatorVTable) -> Self {
        let mut host = Self::new();
        host.alloc = Box::leak(Box::new(alloc));
        host
    }

    pub fn load(&mut self, path: impl AsRef<Path>) -> Result<(), HostError> {
        let shadow = self.shadow_copy(path.as_ref())?;
        // SAFETY: 路径为 cargo 生成的有效动态库；只要使用虚表，库就保持存活。
        let library = match unsafe { Library::new(&shadow) } {
            Ok(lib) => lib,
            Err(err) => {
                self.discard_shadow(&shadow);
                return Err(err.into());
            }
        };
        let vtable = match unsafe { read_vtable(&library) } {
            Ok(vt) => vt,
            Err(err) => {
                drop(library);
                self.discard_shadow(&shadow);
                return Err(err);
            }
        };
        if let Err(err) = self.mount(library, vtable) {
            self.discard_shadow(&shadow);
            return Err(err);
        }
        self.library_shadow = Some(shadow);
        Ok(())
    }

    pub fn mount_vtable(&mut self, vtable: GuestPluginVTable) -> Result<(), HostError> {
        self.mount_linked(vtable)
    }

    fn mount(&mut self, library: Library, vtable: GuestPluginVTable) -> Result<(), HostError> {
        self.mount_linked(vtable)?;
        self.library = Some(library);
        Ok(())
    }

    fn mount_linked(&mut self, vtable: GuestPluginVTable) -> Result<(), HostError> {
        let compat = check_abi(vtable.abi_version);
        if compat != AbiCompat::Ok {
            return Err(HostError::Abi(compat));
        }
        self.unmount();
        unsafe {
            // SAFETY: ABI 版本已匹配，因此签名与己方一致。
            (vtable.on_load)(self.alloc);
            self.state = (vtable.init_state)();
        }
        self.schema_hash = Some(vtable.state_schema_hash);
        self.vtable = Some(vtable);
        self.loads = self.loads.saturating_add(1);
        Ok(())
    }

    pub fn reload(&mut self, path: impl AsRef<Path>) -> Result<StateHandoff, HostError> {
        let shadow = self.shadow_copy(path.as_ref())?;
        // SAFETY: 见 `load`。
        let library = match unsafe { Library::new(&shadow) } {
            Ok(lib) => lib,
            Err(err) => {
                self.discard_shadow(&shadow);
                return Err(err.into());
            }
        };
        let fresh = match unsafe { read_vtable(&library) } {
            Ok(vt) => vt,
            Err(err) => {
                drop(library);
                self.discard_shadow(&shadow);
                return Err(err);
            }
        };
        let handoff = match self.reload_vtable(fresh) {
            Ok(h) => h,
            Err(err) => {
                drop(library);
                self.discard_shadow(&shadow);
                return Err(err);
            }
        };
        self.release_library_shadow();
        self.library = Some(library);
        self.library_shadow = Some(shadow);
        Ok(handoff)
    }

    pub fn reload_vtable(&mut self, fresh: GuestPluginVTable) -> Result<StateHandoff, HostError> {
        let compat = check_abi(fresh.abi_version);
        if compat != AbiCompat::Ok {
            return Err(HostError::Abi(compat));
        }
        let handoff = classify_handoff(self.schema_hash, fresh.state_schema_hash);

        let old = self.vtable;
        let old_state = core::mem::replace(&mut self.state, core::ptr::null_mut());
        unsafe {
            (fresh.on_load)(self.alloc);
            // SAFETY: `old` 与 `old_state` 配对，且此时旧库仍处于加载状态。
            //
            match (handoff, old) {
                (StateHandoff::ZeroCopy, Some(old)) => {
                    if old_state.is_null() {
                        (old.on_unload)();
                        self.state = (fresh.init_state)();
                    } else {
                        (fresh.adopt_state)(old_state);
                        (old.on_unload)();
                        self.state = old_state;
                    }
                }
                (StateHandoff::Migrate, Some(old)) => {
                    if old_state.is_null() {
                        (old.on_unload)();
                        self.state = (fresh.init_state)();
                    } else {
                        let buffer = export_state(old_state, old.migrate_export);
                        (old.drop_state)(old_state);
                        (old.on_unload)();
                        self.state = (fresh.migrate_import)(buffer.as_ptr(), buffer.len());
                        if self.state.is_null() {
                            self.state = (fresh.init_state)();
                        }
                    }
                }
                _ => {
                    if let Some(old) = old {
                        if !old_state.is_null() {
                            (old.drop_state)(old_state);
                        }
                        (old.on_unload)();
                    }
                    self.state = (fresh.init_state)();
                }
            }
        }
        self.library = None;
        self.vtable = Some(fresh);
        self.schema_hash = Some(fresh.state_schema_hash);
        self.loads = self.loads.saturating_add(1);
        self.arena.clear();
        Ok(handoff)
    }

    pub fn unmount(&mut self) {
        if let Some(vtable) = self.vtable.take() {
            unsafe {
                // SAFETY: 虚表存活且 `state` 由其生成。
                if !self.state.is_null() {
                    (vtable.drop_state)(self.state);
                }
                (vtable.on_unload)();
            }
            self.state = core::ptr::null_mut();
        }
        self.library = None;
        self.schema_hash = None;
        self.remove_shadows();
    }

    fn remove_shadows(&mut self) {
        for path in self.shadows.drain(..) {
            let _ = std::fs::remove_file(path);
        }
        self.library_shadow = None;
    }

    fn release_library_shadow(&mut self) {
        if let Some(path) = self.library_shadow.take() {
            let _ = std::fs::remove_file(&path);
            self.shadows.retain(|p| p != &path);
        }
    }

    fn discard_shadow(&mut self, shadow: &Path) {
        if let Some(pos) = self.shadows.iter().position(|p| p == shadow) {
            let path = self.shadows.swap_remove(pos);
            let _ = std::fs::remove_file(path);
        }
    }

    #[must_use]
    pub fn is_mounted(&self) -> bool {
        self.vtable.is_some()
    }

    #[must_use]
    pub fn schema_hash(&self) -> Option<u64> {
        self.schema_hash
    }

    #[must_use]
    pub fn loads(&self) -> u32 {
        self.loads
    }

    #[must_use]
    pub fn arena(&self) -> &NodeArena {
        &self.arena
    }

    pub fn reduce(&mut self, action: &RawAction) -> Result<(), HostError> {
        let Some(vtable) = self.vtable else {
            return Err(HostError::NoGuest);
        };
        if self.state.is_null() {
            return Err(HostError::NoGuest);
        }
        unsafe {
            // SAFETY: 虚表存活且状态非空并归属于它。
            (vtable.reduce)(self.state, action);
        }
        Ok(())
    }

    pub fn build(&mut self) -> Result<(), HostError> {
        let Some(vtable) = self.vtable else {
            return Err(HostError::NoGuest);
        };
        if self.state.is_null() {
            return Err(HostError::NoGuest);
        }
        self.arena.clear();
        self.generation = self.generation.wrapping_add(1);
        let mut context = HostRenderContext {
            abi_version: ABI_VERSION,
            struct_size: core::mem::size_of::<HostRenderContext>() as u32,
            state_generation: self.generation,
            ctx: core::ptr::addr_of_mut!(self.arena).cast::<c_void>(),
            push_node: host_push_node,
            set_text: host_set_text,
            bind_action: host_bind_action,
            finish: host_finish,
        };
        unsafe {
            // SAFETY: 回调仅访问我们刚刚传入的 arena 指针，且 `self.arena` 的借用
            // 不会逃逸出此代码块。
            (vtable.build_view)(self.state, &mut context);
        }
        Ok(())
    }

    pub fn snapshot(&mut self) -> Result<Vec<u8>, HostError> {
        let Some(vtable) = self.vtable else {
            return Err(HostError::NoGuest);
        };
        if self.state.is_null() {
            return Err(HostError::NoGuest);
        }
        Ok(export_state(self.state, vtable.snapshot))
    }

    fn shadow_copy(&mut self, path: &Path) -> Result<PathBuf, HostError> {
        if !path.exists() {
            return Ok(path.to_path_buf());
        }
        self.shadow_counter = self.shadow_counter.wrapping_add(1);
        let file_name = path.file_name().map_or_else(
            || "guest.dll".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let shadow = std::env::temp_dir().join(format!(
            "unbound-shadow-{}-{}-{file_name}",
            std::process::id(),
            self.shadow_counter
        ));
        std::fs::copy(path, &shadow)?;
        self.shadows.push(shadow.clone());
        Ok(shadow)
    }
}

impl Drop for GuestHost {
    fn drop(&mut self) {
        self.unmount();
    }
}

unsafe fn read_vtable(library: &Library) -> Result<GuestPluginVTable, HostError> {
    let name = &GUEST_ENTRY_SYMBOL[..GUEST_ENTRY_SYMBOL.len() - 1];
    let entry: Symbol<'_, GuestEntryFn> =
        unsafe { library.get(name) }.map_err(|_| HostError::MissingEntry)?;
    let pointer = unsafe { entry() };
    if pointer.is_null() {
        return Err(HostError::MissingEntry);
    }
    let header = unsafe { *(pointer.cast::<VTableHeader>()) };
    let compat = check_abi(header.abi_version);
    if compat != AbiCompat::Ok {
        return Err(HostError::Abi(compat));
    }
    let expected = core::mem::size_of::<GuestPluginVTable>();
    if (header.struct_size as usize) < expected {
        return Err(HostError::Abi(AbiCompat::GuestTooOld {
            host: ABI_VERSION,
            guest: header.abi_version,
        }));
    }
    Ok(unsafe { *pointer })
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct VTableHeader {
    abi_version: u32,
    struct_size: u32,
}

fn export_state(
    state: GuestState,
    export: unsafe extern "C" fn(GuestState, *mut ByteBuffer),
) -> Vec<u8> {
    let mut buffer: Vec<u8> = Vec::new();
    if state.is_null() {
        return buffer;
    }
    let needed: u32 = unsafe {
        let mut view = ByteBuffer {
            ptr: core::ptr::null_mut(),
            capacity: 0,
            len: 0,
        };
        export(state, &mut view);
        view.len
    };
    let needed_usize = needed as usize;
    if needed_usize == 0 || needed_usize > MAX_STATE_EXPORT_BYTES {
        return buffer;
    }
    if buffer.try_reserve_exact(needed_usize).is_err() {
        return buffer;
    }
    buffer.resize(needed_usize, 0);
    unsafe {
        let mut view = ByteBuffer {
            ptr: buffer.as_mut_ptr(),
            capacity: needed,
            len: 0,
        };
        export(state, &mut view);
        let written = (view.len as usize).min(needed_usize);
        buffer.truncate(written);
    }
    buffer
}

unsafe extern "C" fn host_push_node(
    ctx: *mut c_void,
    parent: RawNodeId,
    desc: *const RawNodeDesc,
) -> RawNodeId {
    if ctx.is_null() || desc.is_null() {
        return RawNodeId::ROOT;
    }
    let arena = unsafe { &mut *ctx.cast::<NodeArena>() };
    let desc = unsafe { *desc };
    arena.push(parent, desc)
}

unsafe extern "C" fn host_set_text(ctx: *mut c_void, node: RawNodeId, ptr: *const u8, len: usize) {
    if ctx.is_null() || len > MAX_NODE_TEXT_BYTES || (ptr.is_null() && len > 0) {
        return;
    }
    let arena = unsafe { &mut *ctx.cast::<NodeArena>() };
    let bytes = if len == 0 {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(ptr, len) }
    };
    if let Ok(text) = core::str::from_utf8(bytes) {
        arena.set_text(node, text);
    }
}

unsafe extern "C" fn host_bind_action(ctx: *mut c_void, node: RawNodeId, action: RawAction) {
    if ctx.is_null() {
        return;
    }
    let arena = unsafe { &mut *ctx.cast::<NodeArena>() };
    arena.bind(node, action);
}

unsafe extern "C" fn host_finish(ctx: *mut c_void, root: RawNodeId) {
    if ctx.is_null() {
        return;
    }
    let arena = unsafe { &mut *ctx.cast::<NodeArena>() };
    arena.finish(root);
}

#[must_use]
pub fn system_allocator() -> HostAllocatorVTable {
    SYSTEM_ALLOCATOR
}

const SYSTEM: std::alloc::System = std::alloc::System;

unsafe extern "C" fn sys_alloc(size: usize, align: usize) -> *mut u8 {
    let Ok(layout) = core::alloc::Layout::from_size_align(size.max(1), align.max(1)) else {
        return core::ptr::null_mut();
    };
    unsafe { SYSTEM.alloc(layout) }
}

unsafe extern "C" fn sys_dealloc(ptr: *mut u8, size: usize, align: usize) {
    if ptr.is_null() {
        return;
    }
    let Ok(layout) = core::alloc::Layout::from_size_align(size.max(1), align.max(1)) else {
        return;
    };
    unsafe { SYSTEM.dealloc(ptr, layout) }
}

unsafe extern "C" fn sys_realloc(
    ptr: *mut u8,
    old_size: usize,
    align: usize,
    new_size: usize,
) -> *mut u8 {
    let clamped_align = align.max(1);
    let Ok(layout) = core::alloc::Layout::from_size_align(old_size.max(1), clamped_align) else {
        return core::ptr::null_mut();
    };
    let clamped_new = new_size.max(1);
    if core::alloc::Layout::from_size_align(clamped_new, clamped_align).is_err() {
        return core::ptr::null_mut();
    }
    if ptr.is_null() {
        return unsafe { sys_alloc(new_size, align) };
    }
    unsafe { SYSTEM.realloc(ptr, layout, clamped_new) }
}

static SYSTEM_ALLOCATOR: HostAllocatorVTable = HostAllocatorVTable {
    alloc: sys_alloc,
    dealloc: sys_dealloc,
    realloc: sys_realloc,
};

#[cfg(test)]
mod tests;
