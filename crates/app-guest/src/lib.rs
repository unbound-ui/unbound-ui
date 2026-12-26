#![forbid(unsafe_op_in_unsafe_fn)]

use core::ffi::c_void;
use core::fmt::Write as _;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::alloc::{GlobalAlloc, Layout, System};

use serde::{Deserialize, Serialize};
use unbound_abi::action::{ActionKind, RawAction};
use unbound_abi::desc::{NO_NODE, RawNodeDesc, RawNodeId};
use unbound_abi::migration::{
    Field, FieldSpec, MigratedField, MigrationError, encode, encode_list, migrate, migrate_list,
};
use unbound_abi::plugin::{
    ABI_VERSION, ByteBuffer, GuestPluginVTable, GuestState, HostAllocatorVTable, HostRenderContext,
};
use unbound_abi::schema::StateSchema;

static HOST_ALLOC: AtomicPtr<HostAllocatorVTable> = AtomicPtr::new(core::ptr::null_mut());

struct ForwardingAllocator;

impl ForwardingAllocator {
    fn table() -> *mut HostAllocatorVTable {
        HOST_ALLOC.load(Ordering::Acquire)
    }
}

unsafe impl GlobalAlloc for ForwardingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let table = Self::table();
        if table.is_null() {
            // SAFETY: 系统分配器始终有效。
            return unsafe { System.alloc(layout) };
        }
        // SAFETY: host 在 `on_load` 中安装了虚表，并在整个挂载期间保持其存活。
        //
        unsafe { ((*table).alloc)(layout.size(), layout.align()) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let table = Self::table();
        if table.is_null() {
            // SAFETY: 虚表为空，说明该内存块由 `System` 分配。
            return unsafe { System.dealloc(ptr, layout) };
        }
        // SAFETY: 与 `alloc` 使用相同的分配来源。
        unsafe { ((*table).dealloc)(ptr, layout.size(), layout.align()) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let table = Self::table();
        if table.is_null() {
            return unsafe { System.realloc(ptr, layout, new_size) };
        }
        // SAFETY: 与 `alloc` 使用相同的分配来源。
        unsafe { ((*table).realloc)(ptr, layout.size(), layout.align(), new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: ForwardingAllocator = ForwardingAllocator;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub struct Row {
    pub label: String,
    pub done: bool,
    pub priority: u8,
    pub tags: Vec<String>,
}

unbound_abi::impl_schema_hash!(
    Row,
    0x524f_5745_4e43,
    "label",
    "String",
    0,
    "done",
    "bool",
    24,
    "priority",
    "u8",
    25,
    "tags",
    "Vec<String>",
    32,
);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub struct State {
    pub count: i64,
    pub title: String,
    pub rows: Vec<Row>,
}

const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(Row, label) == 0);
    assert!(
        offset_of!(Row, done) == 24,
        "Row::done follows a 24-byte String"
    );
    assert!(offset_of!(State, count) == 0);
    assert!(offset_of!(State, title) == 8);
    assert!(offset_of!(State, rows) == 32);
    assert!(offset_of!(Row, priority) == 25);
    assert!(offset_of!(Row, tags) == 32);
    assert!(core::mem::size_of::<Row>() == 56);
    assert!(core::mem::size_of::<State>() == 56);
};

unbound_abi::impl_schema_hash!(
    State,
    0x5542_4f55_4e45,
    nested: [Row],
    "count",
    "i64",
    0,
    "title",
    "String",
    8,
    "rows",
    "Vec<Row>",
    32,
);

impl State {
    fn seed() -> Self {
        Self {
            count: 0,
            title: "Hot reload demo".to_owned(),
            rows: Vec::new(),
        }
    }
}

const FIELD_COUNT: u16 = 1;
const FIELD_TITLE: u16 = 2;
const FIELD_ROWS: u16 = 3;
const EMPTY_COLLECTION: &[u8] = &[0];
const EMPTY_ROWS: &[u8] = &[0, 0, 0, 0];
const MAX_MIGRATION_BYTES: usize = 64 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;

const STATE_FIELDS: &[FieldSpec] = &[
    FieldSpec::required(FIELD_COUNT),
    FieldSpec::optional(FIELD_TITLE, EMPTY_COLLECTION),
    FieldSpec::optional(FIELD_ROWS, EMPTY_ROWS),
];

const ROW_LABEL: u16 = 1;
const ROW_DONE: u16 = 2;
const ROW_PRIORITY: u16 = 3;
const ROW_TAGS: u16 = 4;

const ROW_FIELDS: &[FieldSpec] = &[
    FieldSpec::required(ROW_LABEL),
    FieldSpec::required(ROW_DONE),
    FieldSpec::optional(ROW_PRIORITY, EMPTY_COLLECTION),
    FieldSpec::optional(ROW_TAGS, EMPTY_COLLECTION),
];

pub fn encode_rows(rows: &[Row]) -> Result<Vec<u8>, MigrationError> {
    let mut label_buf = Vec::new();
    let mut tags_buf = Vec::new();
    encode_list(rows, |row| {
        label_buf.clear();
        label_buf = postcard::to_extend(&row.label, core::mem::take(&mut label_buf))
            .map_err(|_| MigrationError::FieldTooLarge)?;
        let done = [u8::from(row.done)];
        let priority = [row.priority];
        tags_buf.clear();
        tags_buf = postcard::to_extend(&row.tags, core::mem::take(&mut tags_buf))
            .map_err(|_| MigrationError::FieldTooLarge)?;
        encode(&[
            Field::new(ROW_LABEL, &label_buf),
            Field::new(ROW_DONE, &done),
            Field::new(ROW_PRIORITY, &priority),
            Field::new(ROW_TAGS, &tags_buf),
        ])
    })
}

pub fn decode_rows(bytes: &[u8]) -> Result<Vec<Row>, MigrationError> {
    migrate_list(bytes, ROW_FIELDS, |fields| {
        Ok(Row {
            label: row_field(fields, ROW_LABEL)?,
            done: row_field(fields, ROW_DONE)?,
            priority: row_field(fields, ROW_PRIORITY)?,
            tags: row_field(fields, ROW_TAGS)?,
        })
    })
}

fn decode_exact<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, MigrationError> {
    let (value, rest) = postcard::take_from_bytes(bytes).map_err(|_| MigrationError::Truncated)?;
    if !rest.is_empty() {
        return Err(MigrationError::TrailingBytes);
    }
    Ok(value)
}

fn row_field<T: serde::de::DeserializeOwned>(
    fields: &[MigratedField<'_>],
    id: u16,
) -> Result<T, MigrationError> {
    let field = fields
        .iter()
        .find(|field| field.id == id)
        .ok_or(MigrationError::MissingField(id))?;
    decode_exact(&field.bytes)
}

unsafe extern "C" fn on_load(alloc: *const HostAllocatorVTable) {
    if alloc.is_null() {
        return;
    }
    HOST_ALLOC.store(alloc.cast_mut(), Ordering::Release);
}

unsafe extern "C" fn on_unload() {}

unsafe extern "C" fn init_state() -> GuestState {
    Box::into_raw(Box::new(State::seed())).cast::<c_void>()
}

unsafe extern "C" fn drop_state(state: GuestState) {
    if state.is_null() {
        return;
    }
    // SAFETY: `state` 来自本 crate 的 `Box::into_raw`（或布局相同的上一代 guest，
    // 这正是 ZeroCopy 的意义所在）。
    drop(unsafe { Box::from_raw(state.cast::<State>()) });
}

unsafe extern "C" fn adopt_state(_state: GuestState) {}

unsafe extern "C" fn migrate_export(state: GuestState, out: *mut ByteBuffer) {
    if state.is_null() || out.is_null() {
        return;
    }
    // SAFETY: 两个指针均由 host 提供且在本次调用期间存活。
    let state = unsafe { &*state.cast::<State>() };
    let out = unsafe { &mut *out };
    let mut count_buf = [0u8; 16];
    let (Ok(count), Ok(title), Ok(rows)) = (
        postcard::to_slice(&state.count, &mut count_buf),
        postcard::to_allocvec(&state.title),
        encode_rows(&state.rows),
    ) else {
        out.len = 0;
        return;
    };
    let envelope = unbound_abi::migration::encode(&[
        Field::new(FIELD_COUNT, count),
        Field::new(FIELD_TITLE, &title),
        Field::new(FIELD_ROWS, &rows),
    ]);
    let Ok(bytes) = envelope else {
        out.len = 0;
        return;
    };
    write_bytes(out, &bytes);
}

unsafe extern "C" fn migrate_import(ptr: *const u8, len: usize) -> GuestState {
    if ptr.is_null() {
        // SAFETY: `init_state` 仅执行分配。
        return unsafe { init_state() };
    }
    if len > MAX_MIGRATION_BYTES || len > isize::MAX as usize {
        return core::ptr::null_mut();
    }
    // SAFETY: host 传入的正是 `migrate_export` 填充的缓冲区，且上方已限制长度上限。
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    let Ok(fields) = migrate(bytes, STATE_FIELDS) else {
        return core::ptr::null_mut();
    };
    let decode = |id: u16| fields.iter().find(|field| field.id == id);
    let Some(count) = decode(FIELD_COUNT).and_then(|field| decode_exact::<i64>(&field.bytes).ok())
    else {
        return core::ptr::null_mut();
    };
    let Some(title) =
        decode(FIELD_TITLE).and_then(|field| decode_exact::<String>(&field.bytes).ok())
    else {
        return core::ptr::null_mut();
    };
    let Some(rows) = decode(FIELD_ROWS).and_then(|field| decode_rows(&field.bytes).ok()) else {
        return core::ptr::null_mut();
    };
    let state = State { count, title, rows };
    Box::into_raw(Box::new(state)).cast::<c_void>()
}

fn write_bytes(out: &mut ByteBuffer, bytes: &[u8]) {
    let Ok(needed) = u32::try_from(bytes.len()) else {
        out.len = 0;
        return;
    };
    if out.ptr.is_null() {
        out.len = if out.capacity == 0 { needed } else { 0 };
        return;
    }
    if out.capacity < needed {
        out.len = needed;
        return;
    }
    // SAFETY: 已确认 `out.ptr` 非空且 `out.capacity >= needed == bytes.len()`。
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), out.ptr, bytes.len());
    }
    out.len = needed;
}

unsafe extern "C" fn reduce(state: GuestState, action: *const RawAction) {
    if state.is_null() || action.is_null() {
        return;
    }
    // SAFETY: host 在调用期间保证两个指针均有效。
    let state = unsafe { &mut *state.cast::<State>() };
    let action = unsafe { &*action };
    match action.kind() {
        ActionKind::Press => {
            if state.rows.len() >= MAX_ROWS {
                return;
            }
            state.count = state.count.saturating_add(1);
            state.rows.push(Row {
                label: format!("item {}", state.count),
                done: false,
                priority: 0,
                tags: Vec::new(),
            });
        }
        ActionKind::Undo => {
            if state.rows.pop().is_some() {
                state.count = state.count.saturating_sub(1);
            }
        }
        ActionKind::Custom => {
            let Ok(index) = usize::try_from(action.payload[0]) else {
                return;
            };
            if let Some(row) = state.rows.get_mut(index) {
                row.done = !row.done;
            }
        }
        ActionKind::SetTheme => {
            state.count = 0;
            state.rows.clear();
        }
        _ => {}
    }
}

unsafe extern "C" fn build_view(state: GuestState, ctx: *mut HostRenderContext) {
    if state.is_null() || ctx.is_null() {
        return;
    }
    // SAFETY: 先通过原始指针读取头部的 `abi_version` 与 `struct_size`，
    // 防止旧 host 传入更小结构体时直接解引用完整 `HostRenderContext` 引发越界读取。
    let abi_version = unsafe { core::ptr::addr_of!((*ctx).abi_version).read() };
    let struct_size = unsafe { core::ptr::addr_of!((*ctx).struct_size).read() };
    if abi_version != ABI_VERSION
        || (struct_size as usize) < core::mem::size_of::<HostRenderContext>()
    {
        return;
    }
    // SAFETY: 上方已确认 ABI 版本与结构体大小满足当前定义，且 `state`/`ctx` 均非空。
    let ctx = unsafe { &*ctx };
    if !ctx.is_connected() {
        return;
    }
    let state = unsafe { &*state.cast::<State>() };

    let root_desc = RawNodeDesc::text().size(720.0, 480.0).row();
    let root = unsafe { ctx.push(RawNodeId(NO_NODE), &root_desc) };
    if root.0 == NO_NODE {
        return;
    }

    let mut scratch = String::with_capacity(state.title.len().saturating_add(32));
    let _ = write!(&mut scratch, "{} — {} items", state.title, state.rows.len());
    let title_desc = RawNodeDesc::text().size(720.0, 32.0);
    let title_node = unsafe { ctx.push(root, &title_desc) };
    if title_node.0 != NO_NODE {
        unsafe { ctx.text(title_node, scratch.as_ptr(), scratch.len()) };
    }

    for (index, row) in state.rows.iter().enumerate() {
        let Ok(row_index) = u64::try_from(index) else {
            continue;
        };
        let desc = RawNodeDesc::text().size(720.0, 24.0);
        let node = unsafe { ctx.push(root, &desc) };
        if node.0 == NO_NODE {
            continue;
        }
        let marker = if row.done { "[x] " } else { "[ ] " };
        scratch.clear();
        scratch.reserve(marker.len().saturating_add(row.label.len()));
        scratch.push_str(marker);
        scratch.push_str(&row.label);
        unsafe { ctx.text(node, scratch.as_ptr(), scratch.len()) };
        ctx.bind(
            node,
            RawAction {
                kind: ActionKind::Custom as u32,
                target: node.0,
                payload: [row_index, 0, 0],
                timestamp_us: 0,
            },
        );
    }
    ctx.done(root);
}

unsafe extern "C" fn snapshot(state: GuestState, out: *mut ByteBuffer) {
    // SAFETY: 契约同 `migrate_export`。
    unsafe { migrate_export(state, out) };
}

static VTABLE: GuestPluginVTable = GuestPluginVTable {
    abi_version: ABI_VERSION,
    struct_size: core::mem::size_of::<GuestPluginVTable>() as u32,
    state_schema_hash: <State as StateSchema>::SCHEMA_HASH,
    on_load,
    on_unload,
    init_state,
    drop_state,
    adopt_state,
    migrate_export,
    migrate_import,
    reduce,
    build_view,
    snapshot,
};

#[unsafe(no_mangle)]
pub extern "C" fn unbound_guest_entry() -> *const GuestPluginVTable {
    &VTABLE
}

#[must_use]
pub fn vtable() -> GuestPluginVTable {
    VTABLE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_bytes_handles_sizing_malformed_and_valid_buffers() {
        let payload = b"hello-abi";

        let mut probe = ByteBuffer {
            ptr: core::ptr::null_mut(),
            capacity: 0,
            len: 0,
        };
        write_bytes(&mut probe, payload);
        assert_eq!(probe.len as usize, payload.len());

        let mut malformed = ByteBuffer {
            ptr: core::ptr::null_mut(),
            capacity: 64,
            len: 5,
        };
        write_bytes(&mut malformed, payload);
        assert_eq!(malformed.len, 0);

        let mut small_storage = [0xAAu8; 4];
        let mut small = ByteBuffer {
            ptr: small_storage.as_mut_ptr(),
            capacity: 4,
            len: 0,
        };
        write_bytes(&mut small, payload);
        assert_eq!(small.len as usize, payload.len());
        assert_eq!(small_storage, [0xAAu8; 4]);

        let mut storage = [0u8; 16];
        let mut ok = ByteBuffer {
            ptr: storage.as_mut_ptr(),
            capacity: 16,
            len: 0,
        };
        write_bytes(&mut ok, payload);
        assert_eq!(ok.len as usize, payload.len());
        assert_eq!(&storage[..payload.len()], payload);
    }

    #[test]
    fn encode_rows_matches_postcard_and_rejects_trailing_bytes() {
        let rows = vec![
            Row {
                label: "alpha".to_owned(),
                done: false,
                priority: 0,
                tags: Vec::new(),
            },
            Row {
                label: "beta-123".to_owned(),
                done: true,
                priority: u8::MAX,
                tags: vec!["one".to_owned(), "two".to_owned()],
            },
        ];
        let encoded = encode_rows(&rows).expect("rows encode cleanly");
        let decoded = decode_rows(&encoded).expect("rows decode cleanly");
        assert_eq!(decoded, rows);

        let mut bad_label = postcard::to_allocvec(&"bad").expect("encode label");
        bad_label.push(0xFF);
        let done = [0u8];
        let bad_row_envelope = encode(&[
            Field::new(ROW_LABEL, &bad_label),
            Field::new(ROW_DONE, &done),
        ])
        .expect("encode bad row");
        let bad_list =
            encode_list(&[bad_row_envelope], |raw| Ok(raw.clone())).expect("encode list");
        assert_eq!(decode_rows(&bad_list), Err(MigrationError::TrailingBytes));
    }

    #[test]
    fn migrate_import_rejects_oversized_and_trailing_byte_payloads() {
        let dummy = [0u8; 4];
        let oversized = unsafe { migrate_import(dummy.as_ptr(), MAX_MIGRATION_BYTES + 1) };
        assert!(oversized.is_null());
        let max_len = unsafe { migrate_import(dummy.as_ptr(), usize::MAX) };
        assert!(max_len.is_null());

        let mut bad_count = postcard::to_allocvec(&42i64).expect("encode count");
        bad_count.push(0x01);
        let title = postcard::to_allocvec(&"demo").expect("encode title");
        let envelope = encode(&[
            Field::new(FIELD_COUNT, &bad_count),
            Field::new(FIELD_TITLE, &title),
            Field::new(FIELD_ROWS, EMPTY_ROWS),
        ])
        .expect("encode envelope");
        let imported = unsafe { migrate_import(envelope.as_ptr(), envelope.len()) };
        assert!(imported.is_null());
    }

    #[test]
    fn reduce_saturates_count_and_ignores_oob_custom_index() {
        let state = Box::into_raw(Box::new(State {
            count: i64::MAX,
            title: "sat".to_owned(),
            rows: Vec::new(),
        }))
        .cast::<c_void>();

        let press = RawAction {
            kind: ActionKind::Press as u32,
            target: 0,
            payload: [0; 3],
            timestamp_us: 0,
        };
        unsafe { reduce(state, &press) };
        let st = unsafe { &mut *state.cast::<State>() };
        assert_eq!(st.count, i64::MAX);
        assert_eq!(st.rows.len(), 1);

        st.count = i64::MIN;
        let undo = RawAction {
            kind: ActionKind::Undo as u32,
            target: 0,
            payload: [0; 3],
            timestamp_us: 0,
        };
        unsafe { reduce(state, &undo) };
        assert_eq!(st.count, i64::MIN);
        assert!(st.rows.is_empty());

        st.rows.push(Row {
            label: "first".to_owned(),
            done: false,
            priority: 0,
            tags: Vec::new(),
        });
        let bad_custom = RawAction {
            kind: ActionKind::Custom as u32,
            target: 0,
            payload: [u64::MAX, 0, 0],
            timestamp_us: 0,
        };
        unsafe { reduce(state, &bad_custom) };
        assert!(!st.rows[0].done);

        unsafe { drop_state(state) };
    }

    #[test]
    fn build_view_rejects_disconnected_or_incompatible_context() {
        use core::sync::atomic::AtomicUsize;

        static CALLS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn count_push(
            _ctx: *mut c_void,
            _parent: RawNodeId,
            _desc: *const RawNodeDesc,
        ) -> RawNodeId {
            CALLS.fetch_add(1, Ordering::Relaxed);
            RawNodeId(NO_NODE)
        }
        unsafe extern "C" fn count_text(
            _ctx: *mut c_void,
            _node: RawNodeId,
            _ptr: *const u8,
            _len: usize,
        ) {
            CALLS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe extern "C" fn count_bind(_ctx: *mut c_void, _node: RawNodeId, _action: RawAction) {
            CALLS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe extern "C" fn count_finish(_ctx: *mut c_void, _root: RawNodeId) {
            CALLS.fetch_add(1, Ordering::Relaxed);
        }

        let state = unsafe { init_state() };
        let mut dummy = 0u8;

        CALLS.store(0, Ordering::Relaxed);
        let mut bad_abi = HostRenderContext {
            abi_version: ABI_VERSION + 1,
            struct_size: core::mem::size_of::<HostRenderContext>() as u32,
            state_generation: 0,
            ctx: core::ptr::addr_of_mut!(dummy).cast::<c_void>(),
            push_node: count_push,
            set_text: count_text,
            bind_action: count_bind,
            finish: count_finish,
        };
        unsafe { build_view(state, &mut bad_abi) };
        assert_eq!(CALLS.load(Ordering::Relaxed), 0);

        let mut small_ctx = HostRenderContext {
            abi_version: ABI_VERSION,
            struct_size: 8,
            ..bad_abi
        };
        unsafe { build_view(state, &mut small_ctx) };
        assert_eq!(CALLS.load(Ordering::Relaxed), 0);

        let mut reject_root = HostRenderContext {
            abi_version: ABI_VERSION,
            struct_size: core::mem::size_of::<HostRenderContext>() as u32,
            ..bad_abi
        };
        unsafe { build_view(state, &mut reject_root) };
        assert_eq!(CALLS.load(Ordering::Relaxed), 1);

        unsafe { drop_state(state) };
    }

    #[test]
    fn on_load_ignores_null_allocator_vtable() {
        let before = HOST_ALLOC.load(Ordering::Acquire);
        unsafe { on_load(core::ptr::null()) };
        let after = HOST_ALLOC.load(Ordering::Acquire);
        assert_eq!(before, after);
    }
}
