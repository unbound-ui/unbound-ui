//! `unbound-widgets::reorder` 通用排序核心模块单元测试。
//!
//! 覆盖全部验收标准与核心不变量：
//! - 确定性稳定键派生、`#2`/`#3` 消歧与 `user_sep:{n}` / `user_grp:{n}` 命名空间严格隔离；
//! - `ReorderLayoutOverlay`、`LinearOrderOverlay`、`PersistedReorderLayout` 完整 `serde` 往返；
//! - 无损调和四条不变量（新增不丢、孤立引用渲染跳过但导出保留、重复 ID 去重保首、孤儿分隔线折叠）；
//! - 水合安全清洗（2 层 / 1 层嵌套深度硬限降级提级、环形引用阻断、单容器 `> 128` 用户节点截断不丢业务项、控制字符剥离与空标题回退）；
//! - `4dp` 拖拽阈值状态机、`25%/50%/25%` 落点分区、`Esc` 取消回滚、`24dp` 边缘自动滚动与右键菜单文案钩子。

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{
    self, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
    SerializeTupleStruct, SerializeTupleVariant, Serializer,
};
use serde::{Deserialize, Serialize};
use unbound_icons::FluentIcon;
use unbound_math::{Rect, Vec2};

use super::{
    DEFAULT_GROUP_FALLBACK_TITLE, DragFinish, DragPhase, DragUpdate, DropPlacement,
    LinearDropPosition, LinearOrderNode, LinearOrderOverlay, LinearReconciledNode,
    MAX_USER_NODES_PER_CONTAINER, NAV_MAX_USER_GROUP_DEPTH, PersistedReorderLayout,
    REORDER_AUTO_SCROLL_EDGE_DP, REORDER_DRAG_THRESHOLD_DP, ReconciledNode,
    ReorderAutoScrollConfig, ReorderAxis, ReorderDragSession, ReorderDropTarget,
    ReorderLayoutOverlay, ReorderMenuAction, ReorderMenuLabels, ReorderMenuTargetKind,
    ReorderMoveDirection, ReorderNode, SETTINGS_MAX_USER_GROUP_DEPTH, SanitizeConfig, SourceItem,
    UserGroupKind, UserNodeIdAllocator, build_reorder_context_menu, compute_drop_placement,
    compute_drop_placement_in_rect, compute_edge_auto_scroll_delta,
    compute_edge_auto_scroll_velocity, derive_disambiguated_keys, derive_item_key,
    format_user_group_id, format_user_separator_id, is_user_group_id, is_user_node_id,
    is_user_separator_id, parse_user_group_seq, parse_user_separator_seq, reconcile_hierarchical,
    reconcile_linear, sanitize_linear_overlay, sanitize_reorder_overlay, sanitize_title,
};

// ---------------------------------------------------------------------------
// 轻量自包含 serde 内存往返测试器（无需额外引入外部 crate 依赖）
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum TestValue {
    Null,
    Bool(bool),
    Int(i64),
    Uint(u64),
    Float(f64),
    Str(String),
    Seq(Vec<TestValue>),
    Map(BTreeMap<String, TestValue>),
}

#[derive(Clone, Debug)]
struct TestSerdeError(String);

impl fmt::Display for TestSerdeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TestSerdeError {}

impl ser::Error for TestSerdeError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

impl de::Error for TestSerdeError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

struct ValueSerializer;

struct SeqBuilder {
    items: Vec<TestValue>,
}

struct MapBuilder {
    entries: BTreeMap<String, TestValue>,
    pending_key: Option<String>,
}

struct VariantSeqBuilder {
    variant: String,
    items: Vec<TestValue>,
}

struct VariantMapBuilder {
    variant: String,
    entries: BTreeMap<String, TestValue>,
}

impl Serializer for ValueSerializer {
    type Ok = TestValue;
    type Error = TestSerdeError;
    type SerializeSeq = SeqBuilder;
    type SerializeTuple = SeqBuilder;
    type SerializeTupleStruct = SeqBuilder;
    type SerializeTupleVariant = VariantSeqBuilder;
    type SerializeMap = MapBuilder;
    type SerializeStruct = MapBuilder;
    type SerializeStructVariant = VariantMapBuilder;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Bool(v))
    }

    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Int(i64::from(v)))
    }

    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Int(i64::from(v)))
    }

    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Int(i64::from(v)))
    }

    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Int(v))
    }

    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Uint(u64::from(v)))
    }

    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Uint(u64::from(v)))
    }

    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Uint(u64::from(v)))
    }

    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Uint(v))
    }

    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Float(f64::from(v)))
    }

    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Float(v))
    }

    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Str(v.to_string()))
    }

    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Str(v.to_owned()))
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Seq(
            v.iter().map(|b| TestValue::Uint(u64::from(*b))).collect(),
        ))
    }

    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Null)
    }

    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Null)
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Null)
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Str(variant.to_owned()))
    }

    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        let mut map = BTreeMap::new();
        map.insert(variant.to_owned(), value.serialize(Self)?);
        Ok(TestValue::Map(map))
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Ok(SeqBuilder {
            items: Vec::with_capacity(len.unwrap_or(0)),
        })
    }

    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Ok(SeqBuilder {
            items: Vec::with_capacity(len),
        })
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Ok(SeqBuilder {
            items: Vec::with_capacity(len),
        })
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Ok(VariantSeqBuilder {
            variant: variant.to_owned(),
            items: Vec::with_capacity(len),
        })
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Ok(MapBuilder {
            entries: BTreeMap::new(),
            pending_key: None,
        })
    }

    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Ok(MapBuilder {
            entries: BTreeMap::new(),
            pending_key: None,
        })
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Ok(VariantMapBuilder {
            variant: variant.to_owned(),
            entries: BTreeMap::new(),
        })
    }
}

impl SerializeSeq for SeqBuilder {
    type Ok = TestValue;
    type Error = TestSerdeError;

    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.items.push(value.serialize(ValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Seq(self.items))
    }
}

impl SerializeTuple for SeqBuilder {
    type Ok = TestValue;
    type Error = TestSerdeError;

    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.items.push(value.serialize(ValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Seq(self.items))
    }
}

impl SerializeTupleStruct for SeqBuilder {
    type Ok = TestValue;
    type Error = TestSerdeError;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.items.push(value.serialize(ValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Seq(self.items))
    }
}

impl SerializeTupleVariant for VariantSeqBuilder {
    type Ok = TestValue;
    type Error = TestSerdeError;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.items.push(value.serialize(ValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        let mut map = BTreeMap::new();
        map.insert(self.variant, TestValue::Seq(self.items));
        Ok(TestValue::Map(map))
    }
}

impl SerializeMap for MapBuilder {
    type Ok = TestValue;
    type Error = TestSerdeError;

    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), Self::Error> {
        match key.serialize(ValueSerializer)? {
            TestValue::Str(s) => {
                self.pending_key = Some(s);
                Ok(())
            }
            _ => Err(TestSerdeError("map key must be string".to_owned())),
        }
    }

    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        let key = self
            .pending_key
            .take()
            .ok_or_else(|| TestSerdeError("missing map key".to_owned()))?;
        self.entries.insert(key, value.serialize(ValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Map(self.entries))
    }
}

impl SerializeStruct for MapBuilder {
    type Ok = TestValue;
    type Error = TestSerdeError;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.entries
            .insert(key.to_owned(), value.serialize(ValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(TestValue::Map(self.entries))
    }
}

impl SerializeStructVariant for VariantMapBuilder {
    type Ok = TestValue;
    type Error = TestSerdeError;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.entries
            .insert(key.to_owned(), value.serialize(ValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        let mut outer = BTreeMap::new();
        outer.insert(self.variant, TestValue::Map(self.entries));
        Ok(TestValue::Map(outer))
    }
}

struct ValueDeserializer(TestValue);

impl<'de> Deserializer<'de> for ValueDeserializer {
    type Error = TestSerdeError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.0 {
            TestValue::Null => visitor.visit_unit(),
            TestValue::Bool(v) => visitor.visit_bool(v),
            TestValue::Int(v) => visitor.visit_i64(v),
            TestValue::Uint(v) => visitor.visit_u64(v),
            TestValue::Float(v) => visitor.visit_f64(v),
            TestValue::Str(s) => visitor.visit_string(s),
            TestValue::Seq(items) => visitor.visit_seq(ValueSeqAccess {
                iter: items.into_iter(),
            }),
            TestValue::Map(entries) => visitor.visit_map(ValueMapAccess {
                iter: entries.into_iter(),
                pending_value: None,
            }),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.0 {
            TestValue::Null => visitor.visit_none(),
            other => visitor.visit_some(ValueDeserializer(other)),
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        match self.0 {
            TestValue::Str(s) => visitor.visit_enum(de::value::StringDeserializer::new(s)),
            TestValue::Map(entries) => {
                let mut iter = entries.into_iter();
                let (variant, value) = iter
                    .next()
                    .ok_or_else(|| TestSerdeError("empty enum map".to_owned()))?;
                visitor.visit_enum(ValueEnumAccess { variant, value })
            }
            _ => Err(TestSerdeError("expected enum string or map".to_owned())),
        }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf
        unit unit_struct newtype_struct seq tuple tuple_struct map struct identifier ignored_any
    }
}

struct ValueSeqAccess {
    iter: std::vec::IntoIter<TestValue>,
}

impl<'de> SeqAccess<'de> for ValueSeqAccess {
    type Error = TestSerdeError;

    fn next_element_seed<T: de::DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Self::Error> {
        match self.iter.next() {
            Some(v) => seed.deserialize(ValueDeserializer(v)).map(Some),
            None => Ok(None),
        }
    }
}

struct ValueMapAccess {
    iter: std::collections::btree_map::IntoIter<String, TestValue>,
    pending_value: Option<TestValue>,
}

impl<'de> MapAccess<'de> for ValueMapAccess {
    type Error = TestSerdeError;

    fn next_key_seed<K: de::DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Self::Error> {
        match self.iter.next() {
            Some((k, v)) => {
                self.pending_value = Some(v);
                seed.deserialize(ValueDeserializer(TestValue::Str(k)))
                    .map(Some)
            }
            None => Ok(None),
        }
    }

    fn next_value_seed<V: de::DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, Self::Error> {
        let v = self
            .pending_value
            .take()
            .ok_or_else(|| TestSerdeError("missing map value".to_owned()))?;
        seed.deserialize(ValueDeserializer(v))
    }
}

struct ValueEnumAccess {
    variant: String,
    value: TestValue,
}

impl<'de> de::EnumAccess<'de> for ValueEnumAccess {
    type Error = TestSerdeError;
    type Variant = ValueVariantAccess;

    fn variant_seed<V: de::DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Self::Variant), Self::Error> {
        let variant = seed.deserialize(ValueDeserializer(TestValue::Str(self.variant)))?;
        Ok((variant, ValueVariantAccess(self.value)))
    }
}

struct ValueVariantAccess(TestValue);

impl<'de> de::VariantAccess<'de> for ValueVariantAccess {
    type Error = TestSerdeError;

    fn unit_variant(self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn newtype_variant_seed<T: de::DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<T::Value, Self::Error> {
        seed.deserialize(ValueDeserializer(self.0))
    }

    fn tuple_variant<V: Visitor<'de>>(
        self,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        ValueDeserializer(self.0).deserialize_seq(visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        ValueDeserializer(self.0).deserialize_map(visitor)
    }
}

fn roundtrip_serde<T>(value: &T) -> T
where
    T: Serialize + for<'de> Deserialize<'de>,
{
    let serialized = value
        .serialize(ValueSerializer)
        .expect("test serialize should succeed");
    T::deserialize(ValueDeserializer(serialized)).expect("test deserialize should succeed")
}

// ---------------------------------------------------------------------------
// 1. 确定性键派生与用户节点命名空间隔离
// ---------------------------------------------------------------------------

#[test]
fn deterministic_key_derivation_and_namespace_isolation() {
    assert_eq!(derive_item_key(None, "home"), "item:home");
    assert_eq!(derive_item_key(Some(""), "home"), "item:home");
    assert_eq!(derive_item_key(Some("custom.home"), "home"), "custom.home");
    // 业务显式键误触用户保留前缀时自动隔离，确保与 user_sep:/user_grp: 零碰撞。
    let isolated_sep = derive_item_key(Some("user_sep:1"), "sep");
    let isolated_grp = derive_item_key(Some("user_grp:2"), "grp");
    assert_eq!(isolated_sep, "item:user_sep:1");
    assert_eq!(isolated_grp, "item:user_grp:2");
    assert!(!is_user_node_id(&isolated_sep));
    assert!(!is_user_node_id(&isolated_grp));

    // 重名标题按出现顺序追加 #2 / #3 消歧，且避开已占用的显式后缀键。
    let keys = derive_disambiguated_keys([
        (None, "Name"),
        (None, "Size"),
        (None, "Name"),
        (Some("Name#3"), "Ignored"),
        (None, "Name"),
        (Some("user_grp:9"), "Collision"),
    ]);
    assert_eq!(
        keys,
        vec![
            "Name",
            "Size",
            "Name#2",
            "Name#3",
            "Name#4",
            "item:user_grp:9",
        ]
    );
}

#[test]
fn user_node_namespace_parsing_and_monotonic_allocator() {
    assert!(is_user_separator_id("user_sep:1"));
    assert!(is_user_separator_id("user_sep:42"));
    assert!(!is_user_separator_id("user_sep:0"));
    assert!(!is_user_separator_id("user_sep:01"));
    assert!(!is_user_separator_id("user_sep:abc"));
    assert!(!is_user_separator_id("user_grp:1"));
    assert_eq!(parse_user_separator_seq("user_sep:17"), Some(17));

    assert!(is_user_group_id("user_grp:1"));
    assert!(is_user_group_id("user_grp:99"));
    assert!(!is_user_group_id("user_grp:0"));
    assert!(!is_user_group_id("user_grp:007"));
    assert!(!is_user_group_id("item:user_grp:1"));
    assert_eq!(parse_user_group_seq("user_grp:8"), Some(8));

    assert_eq!(format_user_separator_id(0), "user_sep:1");
    assert_eq!(format_user_group_id(0), "user_grp:1");

    let mut alloc = UserNodeIdAllocator::new();
    alloc.observe_id("user_sep:5");
    alloc.observe_id("user_grp:3");
    alloc.observe_id("user_sep:2");
    assert_eq!(alloc.alloc_separator_id(), "user_sep:6");
    assert_eq!(alloc.alloc_separator_id(), "user_sep:7");
    assert_eq!(alloc.alloc_group_id(), "user_grp:4");
}

// ---------------------------------------------------------------------------
// 2. 双层覆盖层序列化/反序列化往返与原地编排
// ---------------------------------------------------------------------------

#[test]
fn hierarchical_and_linear_overlays_serde_roundtrip() {
    let hierarchical = ReorderLayoutOverlay {
        nodes: vec![
            ReorderNode::ItemRef("item:home".to_owned()),
            ReorderNode::UserSeparator {
                id: "user_sep:1".to_owned(),
            },
            ReorderNode::UserGroup {
                id: "user_grp:1".to_owned(),
                title: "Workspace".to_owned(),
                kind: UserGroupKind::Collapsible,
                collapsed: true,
                children: vec![
                    ReorderNode::ItemRef("item:files".to_owned()),
                    ReorderNode::UserGroup {
                        id: "user_grp:2".to_owned(),
                        title: "Sub Section".to_owned(),
                        kind: UserGroupKind::SectionHeader,
                        collapsed: false,
                        children: vec![ReorderNode::ItemRef("item:recent".to_owned())],
                    },
                ],
            },
        ],
    };
    assert_eq!(roundtrip_serde(&hierarchical), hierarchical);

    let linear = LinearOrderOverlay {
        nodes: vec![
            LinearOrderNode::ItemRef("Name".to_owned()),
            LinearOrderNode::UserSeparator {
                id: "user_sep:1".to_owned(),
            },
            LinearOrderNode::ItemRef("Modified".to_owned()),
        ],
    };
    assert_eq!(roundtrip_serde(&linear), linear);

    let persisted_h = PersistedReorderLayout::Hierarchical(hierarchical);
    let persisted_l = PersistedReorderLayout::Linear(linear);
    assert_eq!(roundtrip_serde(&persisted_h), persisted_h);
    assert_eq!(roundtrip_serde(&persisted_l), persisted_l);
}

#[test]
fn overlay_ungroup_preserves_all_items_and_move_blocks_cycles_and_overflow_depth() {
    let mut overlay = ReorderLayoutOverlay::from_item_ids(["item:a", "item:b", "item:c"]);
    let grp1 = overlay
        .create_group(
            "Tools",
            DEFAULT_GROUP_FALLBACK_TITLE,
            UserGroupKind::Collapsible,
            Some("item:b"),
            NAV_MAX_USER_GROUP_DEPTH,
        )
        .expect("should create group around item:b");
    assert_eq!(grp1, "user_grp:1");
    assert_eq!(overlay.find_parent_group_id("item:b"), Some("user_grp:1"));

    // 将 item:c 拖入 grp1，再创建子分组（达到 NavigationView 2 层上限）。
    assert!(overlay.move_node(
        "item:c",
        &ReorderDropTarget::new(&grp1, DropPlacement::IntoGroup),
        NAV_MAX_USER_GROUP_DEPTH,
    ));
    let grp2 = overlay
        .create_group(
            "Nested",
            DEFAULT_GROUP_FALLBACK_TITLE,
            UserGroupKind::Collapsible,
            Some("item:c"),
            NAV_MAX_USER_GROUP_DEPTH,
        )
        .expect("depth 2 should be allowed for NavigationView");
    assert_eq!(grp2, "user_grp:2");

    // 尝试在深度 2 内部再建第 3 层分组必须被拒绝。
    assert!(
        overlay
            .create_group(
                "Too Deep",
                DEFAULT_GROUP_FALLBACK_TITLE,
                UserGroupKind::Collapsible,
                Some("item:c"),
                NAV_MAX_USER_GROUP_DEPTH,
            )
            .is_none()
    );

    // 严禁将父分组 grp1 拖入其自身后代 grp2（零环形引用）。
    assert!(!overlay.move_node(
        &grp1,
        &ReorderDropTarget::new(&grp2, DropPlacement::IntoGroup),
        NAV_MAX_USER_GROUP_DEPTH,
    ));

    // 解散 grp2 与 grp1 后，所有业务项按原序无损保留在顶层。
    assert!(overlay.ungroup(&grp2));
    assert!(overlay.ungroup(&grp1));
    assert_eq!(
        overlay.nodes,
        vec![
            ReorderNode::ItemRef("item:a".to_owned()),
            ReorderNode::ItemRef("item:b".to_owned()),
            ReorderNode::ItemRef("item:c".to_owned()),
        ]
    );
}

#[test]
fn keyboard_reorder_step_and_linear_move() {
    let mut overlay = ReorderLayoutOverlay::from_item_ids(["a", "b", "c", "d"]);
    assert!(!overlay.reorder_step("a", ReorderMoveDirection::Up));
    assert!(overlay.reorder_step("c", ReorderMoveDirection::Up));
    assert_eq!(
        overlay
            .nodes
            .iter()
            .map(ReorderNode::id)
            .collect::<Vec<_>>(),
        vec!["a", "c", "b", "d"]
    );
    assert!(overlay.reorder_step("d", ReorderMoveDirection::Top));
    assert_eq!(
        overlay
            .nodes
            .iter()
            .map(ReorderNode::id)
            .collect::<Vec<_>>(),
        vec!["d", "a", "c", "b"]
    );
    assert!(overlay.reorder_step("d", ReorderMoveDirection::Bottom));
    assert_eq!(
        overlay
            .nodes
            .iter()
            .map(ReorderNode::id)
            .collect::<Vec<_>>(),
        vec!["a", "c", "b", "d"]
    );

    let mut linear = LinearOrderOverlay::from_item_ids(["col1", "col2", "col3"]);
    assert!(linear.move_node("col3", "col1", LinearDropPosition::Before));
    assert_eq!(
        linear
            .nodes
            .iter()
            .map(LinearOrderNode::id)
            .collect::<Vec<_>>(),
        vec!["col3", "col1", "col2"]
    );
    let sep = linear
        .insert_separator_adjacent("col1", true)
        .expect("separator inserted after col1");
    assert_eq!(sep, "user_sep:1");
    assert!(linear.remove_user_separator(&sep));
}

// ---------------------------------------------------------------------------
// 3. 无损调和四条不变量
// ---------------------------------------------------------------------------

#[test]
fn reconcile_hierarchical_enforces_all_four_invariants() {
    // 旧快照包含：
    // - 头部孤儿分隔线 user_sep:1；
    // - 正常业务项 item:b；
    // - 重复业务项 item:b（不变量 3：去重保留首次）；
    // - 已卸载插件项 item:uninstalled（不变量 2：渲染跳过但导出保留）；
    // - 连续两条分隔线 user_sep:2、user_sep:3（不变量 4：折叠连续孤儿分隔线）；
    // - 用户分组 user_grp:1 内含首尾孤儿分隔线与 item:a；
    // - 尾部孤儿分隔线 user_sep:6。
    let overlay = ReorderLayoutOverlay {
        nodes: vec![
            ReorderNode::UserSeparator {
                id: "user_sep:1".to_owned(),
            },
            ReorderNode::ItemRef("item:b".to_owned()),
            ReorderNode::ItemRef("item:b".to_owned()),
            ReorderNode::ItemRef("item:uninstalled".to_owned()),
            ReorderNode::UserSeparator {
                id: "user_sep:2".to_owned(),
            },
            ReorderNode::UserSeparator {
                id: "user_sep:3".to_owned(),
            },
            ReorderNode::UserGroup {
                id: "user_grp:1".to_owned(),
                title: "Pinned".to_owned(),
                kind: UserGroupKind::Collapsible,
                collapsed: false,
                children: vec![
                    ReorderNode::UserSeparator {
                        id: "user_sep:4".to_owned(),
                    },
                    ReorderNode::ItemRef("item:a".to_owned()),
                    ReorderNode::UserSeparator {
                        id: "user_sep:5".to_owned(),
                    },
                ],
            },
            ReorderNode::UserSeparator {
                id: "user_sep:6".to_owned(),
            },
        ],
    };

    // 当前源码声明：item:a、item:b，以及两项新增业务项（item:new_in_group 归属 user_grp:1，item:new_root 归属顶层）。
    let sources = vec![
        SourceItem::new("item:a"),
        SourceItem::new("item:b"),
        SourceItem::with_parent("item:new_in_group", "user_grp:1"),
        SourceItem::new("item:new_root"),
    ];

    let result = reconcile_hierarchical(&sources, &overlay, &SanitizeConfig::navigation());

    // 渲染投影：
    // - 首尾及连续孤儿分隔线已折叠（仅保留 user_sep:2）；
    // - 已卸载项 item:uninstalled 静默跳过；
    // - 重复项 item:b 仅保留首次；
    // - 新增项 item:new_in_group 自动进入原父级 user_grp:1，item:new_root 自动追加至顶层末尾。
    assert_eq!(
        result.projected,
        vec![
            ReconciledNode::Item("item:b".to_owned()),
            ReconciledNode::UserSeparator {
                id: "user_sep:2".to_owned(),
            },
            ReconciledNode::UserGroup {
                id: "user_grp:1".to_owned(),
                title: "Pinned".to_owned(),
                kind: UserGroupKind::Collapsible,
                collapsed: false,
                children: vec![
                    ReconciledNode::Item("item:a".to_owned()),
                    ReconciledNode::UserSeparator {
                        id: "user_sep:5".to_owned(),
                    },
                    ReconciledNode::Item("item:new_in_group".to_owned()),
                ],
            },
            ReconciledNode::UserSeparator {
                id: "user_sep:6".to_owned(),
            },
            ReconciledNode::Item("item:new_root".to_owned()),
        ]
    );

    // 导出快照：完整保留已卸载插件的孤立引用 item:uninstalled，以便重装后自动归位！
    assert!(
        result
            .export_overlay
            .nodes
            .iter()
            .any(|n| matches!(n, ReorderNode::ItemRef(id) if id == "item:uninstalled"))
    );
    // 重装插件后再次调和，item:uninstalled 立刻回到 item:b 之后的原始位置。
    let reinstalled_sources = vec![
        SourceItem::new("item:a"),
        SourceItem::new("item:b"),
        SourceItem::new("item:uninstalled"),
        SourceItem::with_parent("item:new_in_group", "user_grp:1"),
        SourceItem::new("item:new_root"),
    ];
    let after_reinstall = reconcile_hierarchical(
        &reinstalled_sources,
        &result.export_overlay,
        &SanitizeConfig::navigation(),
    );
    assert_eq!(
        after_reinstall.projected.first(),
        Some(&ReconciledNode::Item("item:b".to_owned()))
    );
    assert_eq!(
        after_reinstall.projected.get(1),
        Some(&ReconciledNode::Item("item:uninstalled".to_owned()))
    );
}

#[test]
fn reconcile_linear_enforces_all_four_invariants() {
    let overlay = LinearOrderOverlay {
        nodes: vec![
            LinearOrderNode::UserSeparator {
                id: "user_sep:1".to_owned(),
            },
            LinearOrderNode::ItemRef("col_b".to_owned()),
            LinearOrderNode::ItemRef("col_b".to_owned()),
            LinearOrderNode::ItemRef("col_removed".to_owned()),
            LinearOrderNode::UserSeparator {
                id: "user_sep:2".to_owned(),
            },
            LinearOrderNode::UserSeparator {
                id: "user_sep:3".to_owned(),
            },
            LinearOrderNode::ItemRef("col_a".to_owned()),
            LinearOrderNode::UserSeparator {
                id: "user_sep:4".to_owned(),
            },
        ],
    };

    let result = reconcile_linear(
        &["col_a", "col_b", "col_c"],
        &overlay,
        MAX_USER_NODES_PER_CONTAINER,
    );
    assert_eq!(
        result.projected,
        vec![
            LinearReconciledNode::Item("col_b".to_owned()),
            LinearReconciledNode::UserSeparator {
                id: "user_sep:2".to_owned(),
            },
            LinearReconciledNode::Item("col_a".to_owned()),
            LinearReconciledNode::UserSeparator {
                id: "user_sep:4".to_owned(),
            },
            LinearReconciledNode::Item("col_c".to_owned()),
        ]
    );
    // 导出快照保留孤立引用 col_removed。
    assert!(
        result
            .export_overlay
            .nodes
            .iter()
            .any(|n| matches!(n, LinearOrderNode::ItemRef(id) if id == "col_removed"))
    );
}

#[test]
fn reconcile_collapses_leading_trailing_and_consecutive_orphan_separators() {
    let overlay = ReorderLayoutOverlay {
        nodes: vec![
            ReorderNode::UserSeparator {
                id: "user_sep:1".to_owned(),
            },
            ReorderNode::ItemRef("item:a".to_owned()),
            ReorderNode::UserSeparator {
                id: "user_sep:2".to_owned(),
            },
            ReorderNode::UserSeparator {
                id: "user_sep:3".to_owned(),
            },
            ReorderNode::ItemRef("item:b".to_owned()),
            ReorderNode::UserSeparator {
                id: "user_sep:4".to_owned(),
            },
            ReorderNode::ItemRef("item:uninstalled_tail".to_owned()),
        ],
    };
    let result = reconcile_hierarchical(
        &[SourceItem::new("item:a"), SourceItem::new("item:b")],
        &overlay,
        &SanitizeConfig::navigation(),
    );
    // 头部 user_sep:1、连续 user_sep:3 以及因末尾插件卸载而孤立的 user_sep:4 均被自动折叠。
    assert_eq!(
        result.projected,
        vec![
            ReconciledNode::Item("item:a".to_owned()),
            ReconciledNode::UserSeparator {
                id: "user_sep:2".to_owned(),
            },
            ReconciledNode::Item("item:b".to_owned()),
        ]
    );

    let linear_overlay = LinearOrderOverlay {
        nodes: vec![
            LinearOrderNode::UserSeparator {
                id: "user_sep:1".to_owned(),
            },
            LinearOrderNode::ItemRef("k1".to_owned()),
            LinearOrderNode::UserSeparator {
                id: "user_sep:2".to_owned(),
            },
            LinearOrderNode::ItemRef("k_gone".to_owned()),
        ],
    };
    let linear_result = reconcile_linear(&["k1"], &linear_overlay, MAX_USER_NODES_PER_CONTAINER);
    assert_eq!(
        linear_result.projected,
        vec![LinearReconciledNode::Item("k1".to_owned())]
    );
}

// ---------------------------------------------------------------------------
// 4. 水合安全清洗（深度硬限、防环、<= 128 截断、控制字符与空标题）
// ---------------------------------------------------------------------------

#[test]
fn sanitize_enforces_depth_limits_for_navigation_and_settings_without_losing_items() {
    // 构造 3 层嵌套分组：grp1 -> grp2 -> grp3 -> item:deep
    let deep = ReorderLayoutOverlay {
        nodes: vec![ReorderNode::UserGroup {
            id: "user_grp:1".to_owned(),
            title: "Level 1".to_owned(),
            kind: UserGroupKind::Collapsible,
            collapsed: false,
            children: vec![
                ReorderNode::ItemRef("item:l1".to_owned()),
                ReorderNode::UserGroup {
                    id: "user_grp:2".to_owned(),
                    title: "Level 2".to_owned(),
                    kind: UserGroupKind::Collapsible,
                    collapsed: false,
                    children: vec![
                        ReorderNode::ItemRef("item:l2".to_owned()),
                        ReorderNode::UserGroup {
                            id: "user_grp:3".to_owned(),
                            title: "Level 3".to_owned(),
                            kind: UserGroupKind::Collapsible,
                            collapsed: false,
                            children: vec![ReorderNode::ItemRef("item:l3".to_owned())],
                        },
                    ],
                },
            ],
        }],
    };

    // NavigationView（2 层硬限）：保留 grp1 与 grp2，将 grp3 平铺提级至 grp2 内，不丢 item:l3。
    let nav_clean = sanitize_reorder_overlay(&deep, &SanitizeConfig::navigation());
    assert_eq!(
        nav_clean
            .nodes
            .iter()
            .map(ReorderNode::max_group_depth)
            .max()
            .unwrap_or(0),
        NAV_MAX_USER_GROUP_DEPTH
    );
    let ReorderNode::UserGroup { children: l1_c, .. } = &nav_clean.nodes[0] else {
        panic!("expected root user group");
    };
    let ReorderNode::UserGroup { children: l2_c, .. } = &l1_c[1] else {
        panic!("expected level 2 user group");
    };
    assert_eq!(
        l2_c,
        &vec![
            ReorderNode::ItemRef("item:l2".to_owned()),
            ReorderNode::ItemRef("item:l3".to_owned()),
        ]
    );

    // Settings 侧边栏（1 层硬限）：保留 grp1，将 grp2 与 grp3 全部平铺提级至 grp1 内，所有业务项零丢失。
    let settings_clean = sanitize_reorder_overlay(&deep, &SanitizeConfig::settings_sidebar());
    assert_eq!(
        settings_clean
            .nodes
            .iter()
            .map(ReorderNode::max_group_depth)
            .max()
            .unwrap_or(0),
        SETTINGS_MAX_USER_GROUP_DEPTH
    );
    let ReorderNode::UserGroup { children, .. } = &settings_clean.nodes[0] else {
        panic!("expected single-level user group");
    };
    assert_eq!(
        children,
        &vec![
            ReorderNode::ItemRef("item:l1".to_owned()),
            ReorderNode::ItemRef("item:l2".to_owned()),
            ReorderNode::ItemRef("item:l3".to_owned()),
        ]
    );
}

#[test]
fn sanitize_breaks_cycles_caps_128_user_nodes_and_cleans_titles() {
    // 1. 环形引用阻断：user_grp:1 内嵌同 ID user_grp:1。
    let cyclic = ReorderLayoutOverlay {
        nodes: vec![ReorderNode::UserGroup {
            id: "user_grp:1".to_owned(),
            title: "\u{0000}\t  \n\r".to_owned(),
            kind: UserGroupKind::Collapsible,
            collapsed: false,
            children: vec![
                ReorderNode::ItemRef("item:outer".to_owned()),
                ReorderNode::UserGroup {
                    id: "user_grp:1".to_owned(),
                    title: "Cycle\u{0007}Title".to_owned(),
                    kind: UserGroupKind::Collapsible,
                    collapsed: false,
                    children: vec![ReorderNode::ItemRef("item:inner".to_owned())],
                },
            ],
        }],
    };
    let clean_cyclic = sanitize_reorder_overlay(
        &cyclic,
        &SanitizeConfig::navigation().with_fallback_group_title("Untitled Group"),
    );
    let ReorderNode::UserGroup {
        id,
        title,
        children,
        ..
    } = &clean_cyclic.nodes[0]
    else {
        panic!("expected outer group");
    };
    assert_eq!(id, "user_grp:1");
    assert_eq!(title, "Untitled Group");
    // 环形子分组被阻断拆平，内部业务项 item:inner 无损提级保留。
    assert_eq!(
        children,
        &vec![
            ReorderNode::ItemRef("item:outer".to_owned()),
            ReorderNode::ItemRef("item:inner".to_owned()),
        ]
    );

    // 2. 控制字符剥离与空标题回退。
    assert_eq!(
        sanitize_title("  \u{001b}My\u{0000} Group\n  ", "Default"),
        "My Group"
    );
    assert_eq!(sanitize_title("   \t\r\n  ", "Default"), "Default");
    assert_eq!(sanitize_title("", "\u{0000}"), DEFAULT_GROUP_FALLBACK_TITLE);

    // 3. 单容器 > 128 用户节点截断且绝不丢失被截断分组中的业务项。
    let mut nodes = Vec::new();
    for i in 1..=140usize {
        nodes.push(ReorderNode::UserGroup {
            id: format_user_group_id(i as u64),
            title: format!("Group {i}"),
            kind: UserGroupKind::Collapsible,
            collapsed: false,
            children: vec![ReorderNode::ItemRef(format!("item:{i}"))],
        });
    }
    let bloated = ReorderLayoutOverlay { nodes };
    let capped = sanitize_reorder_overlay(&bloated, &SanitizeConfig::navigation());

    let user_group_count = capped.nodes.iter().filter(|n| n.is_user_group()).count();
    assert_eq!(user_group_count, MAX_USER_NODES_PER_CONTAINER);

    // 统计全部存活业务项，140 个业务项一个不能少！
    let mut total_items = 0usize;
    for node in &capped.nodes {
        match node {
            ReorderNode::ItemRef(_) => total_items += 1,
            ReorderNode::UserGroup { children, .. } => {
                total_items += children.iter().filter(|c| c.is_item()).count();
            }
            ReorderNode::UserSeparator { .. } => {}
        }
    }
    assert_eq!(total_items, 140);

    // 一维覆盖层同样遵守 128 用户分隔线上限。
    let mut linear_nodes = Vec::new();
    for i in 1..=140usize {
        linear_nodes.push(LinearOrderNode::UserSeparator {
            id: format_user_separator_id(i as u64),
        });
        linear_nodes.push(LinearOrderNode::ItemRef(format!("row:{i}")));
    }
    let linear_capped = sanitize_linear_overlay(
        &LinearOrderOverlay {
            nodes: linear_nodes,
        },
        MAX_USER_NODES_PER_CONTAINER,
    );
    let sep_count = linear_capped
        .nodes
        .iter()
        .filter(|n| matches!(n, LinearOrderNode::UserSeparator { .. }))
        .count();
    let row_count = linear_capped
        .nodes
        .iter()
        .filter(|n| matches!(n, LinearOrderNode::ItemRef(_)))
        .count();
    assert_eq!(sep_count, MAX_USER_NODES_PER_CONTAINER);
    assert_eq!(row_count, 140);
}

// ---------------------------------------------------------------------------
// 5. 4dp 拖拽状态机、25%/50%/25% 落点分区、Esc 取消与 24dp 边缘自动滚动
// ---------------------------------------------------------------------------

#[test]
fn drag_session_4dp_threshold_click_arbitration_and_esc_cancel() {
    let mut session = ReorderDragSession::new(ReorderAxis::Vertical);
    assert_eq!(session.phase(), DragPhase::Idle);
    assert!((session.threshold_dp() - REORDER_DRAG_THRESHOLD_DP).abs() < f32::EPSILON);

    // 位移 < 6dp（5.9dp）保持 Pending，松手仲裁为 Click。
    session.begin_press_at("item:home", Vec2::new(100.0, 200.0), 1000);
    assert!(session.is_pending());
    assert_eq!(
        session.update_pointer_at(Vec2::new(100.0, 205.9), 1020),
        DragUpdate::Pending
    );
    assert!(!session.is_dragging());
    assert_eq!(
        session.finish_pointer_up_at(1030),
        DragFinish::Click {
            item_id: "item:home".to_owned()
        }
    );
    assert_eq!(session.phase(), DragPhase::Idle);

    // 位移 >= 6dp（正好 6.0dp）切入 Dragging Preview 态，按 Esc 调用 cancel 立即回滚。
    session.begin_press_at("item:home", Vec2::new(100.0, 200.0), 2000);
    assert_eq!(
        session.update_pointer_at(Vec2::new(100.0, 206.0), 2020),
        DragUpdate::StartedDragging
    );
    assert!(session.is_dragging());
    session.set_drop_target(Some(ReorderDropTarget::new(
        "user_grp:1",
        DropPlacement::IntoGroup,
    )));
    assert_eq!(
        session.drop_target(),
        Some(&ReorderDropTarget::new(
            "user_grp:1",
            DropPlacement::IntoGroup
        ))
    );
    assert!(session.cancel());
    assert_eq!(session.phase(), DragPhase::Idle);
    assert!(session.source_id().is_none());
    assert!(session.drop_target().is_none());
    assert!(!session.cancel());

    // 意图时长 < 120ms 快速松手被防误触守卫拦截（AccidentalQuickRelease）。
    session.begin_press_at("item:home", Vec2::new(10.0, 10.0), 3000);
    assert_eq!(
        session.update_pointer_at(Vec2::new(10.0, 40.0), 3020),
        DragUpdate::StartedDragging
    );
    let target = ReorderDropTarget::new("item:files", DropPlacement::After);
    session.set_drop_target(Some(target.clone()));
    assert_eq!(
        session.finish_pointer_up_at(3080),
        DragFinish::Drop {
            source_id: "item:home".to_owned(),
            target: None,
        }
    );
    assert_eq!(
        session.last_cancel_reason(),
        Some(unbound_workspace::DragGuardCancelReason::AccidentalQuickRelease)
    );

    // 拖回原点（<= 14.0dp）松手被原点取消区拦截（ReturnedToOrigin）。
    session.begin_press_at("item:home", Vec2::new(10.0, 10.0), 4000);
    assert_eq!(
        session.update_pointer_at(Vec2::new(10.0, 50.0), 4020),
        DragUpdate::StartedDragging
    );
    assert_eq!(
        session.update_pointer_at(Vec2::new(10.0, 18.0), 4200),
        DragUpdate::Dragging
    );
    session.set_drop_target(Some(target.clone()));
    assert_eq!(
        session.finish_pointer_up_at(4220),
        DragFinish::Drop {
            source_id: "item:home".to_owned(),
            target: None,
        }
    );
    assert_eq!(
        session.last_cancel_reason(),
        Some(unbound_workspace::DragGuardCancelReason::ReturnedToOrigin)
    );

    // 正常拖拽（>= 120ms 且远离原点）松手返回 Drop。
    session.begin_press_at("item:home", Vec2::new(10.0, 10.0), 5000);
    assert_eq!(
        session.update_pointer_at(Vec2::new(10.0, 16.0), 5010),
        DragUpdate::StartedDragging
    );
    assert_eq!(
        session.update_pointer_at(Vec2::new(13.0, 50.0), 5150),
        DragUpdate::Dragging
    );
    session.set_drop_target(Some(target.clone()));
    assert_eq!(
        session.finish_pointer_up_at(5160),
        DragFinish::Drop {
            source_id: "item:home".to_owned(),
            target: Some(target),
        }
    );
}

#[test]
fn drop_placement_25_50_25_and_linear_50_50() {
    // 高度 100dp，起点 y = 100.0：
    // [100, 125) -> Before；[125, 175] -> IntoGroup；(175, 200] -> After。
    assert_eq!(
        compute_drop_placement(100.0, 100.0, 100.0, true),
        DropPlacement::Before
    );
    assert_eq!(
        compute_drop_placement(124.9, 100.0, 100.0, true),
        DropPlacement::Before
    );
    assert_eq!(
        compute_drop_placement(125.0, 100.0, 100.0, true),
        DropPlacement::IntoGroup
    );
    assert_eq!(
        compute_drop_placement(150.0, 100.0, 100.0, true),
        DropPlacement::IntoGroup
    );
    assert_eq!(
        compute_drop_placement(175.0, 100.0, 100.0, true),
        DropPlacement::IntoGroup
    );
    assert_eq!(
        compute_drop_placement(175.1, 100.0, 100.0, true),
        DropPlacement::After
    );

    // 不可成组目标按 50% / 50% 划分。
    assert_eq!(
        compute_drop_placement(149.9, 100.0, 100.0, false),
        DropPlacement::Before
    );
    assert_eq!(
        compute_drop_placement(150.0, 100.0, 100.0, false),
        DropPlacement::After
    );

    // 水平主轴矩形投影。
    let rect = Rect::new(200.0, 0.0, 80.0, 32.0);
    assert_eq!(
        compute_drop_placement_in_rect(
            Vec2::new(210.0, 16.0),
            rect,
            ReorderAxis::Horizontal,
            false
        ),
        DropPlacement::Before
    );
    assert_eq!(
        compute_drop_placement_in_rect(
            Vec2::new(260.0, 16.0),
            rect,
            ReorderAxis::Horizontal,
            false
        ),
        DropPlacement::After
    );
}

#[test]
fn edge_auto_scroll_24dp_hot_zones() {
    let cfg = ReorderAutoScrollConfig::default();
    assert!((cfg.edge_zone_dp - REORDER_AUTO_SCROLL_EDGE_DP).abs() < f32::EPSILON);

    // 视口 [100, 500]（高 400dp），顶部热点区 [100, 124)，底部热点区 (476, 500]。
    let v_top_edge = compute_edge_auto_scroll_velocity(100.0, 100.0, 400.0, cfg);
    let v_top_mid = compute_edge_auto_scroll_velocity(112.0, 100.0, 400.0, cfg);
    let v_safe = compute_edge_auto_scroll_velocity(124.0, 100.0, 400.0, cfg);
    let v_center = compute_edge_auto_scroll_velocity(300.0, 100.0, 400.0, cfg);
    let v_bottom_safe = compute_edge_auto_scroll_velocity(476.0, 100.0, 400.0, cfg);
    let v_bottom_mid = compute_edge_auto_scroll_velocity(488.0, 100.0, 400.0, cfg);
    let v_bottom_edge = compute_edge_auto_scroll_velocity(500.0, 100.0, 400.0, cfg);

    assert!((v_top_edge + cfg.max_speed_dp_per_sec).abs() < 1e-3);
    assert!((v_top_mid + cfg.max_speed_dp_per_sec * 0.5).abs() < 1e-3);
    assert!((v_safe).abs() < f32::EPSILON);
    assert!((v_center).abs() < f32::EPSILON);
    assert!((v_bottom_safe).abs() < f32::EPSILON);
    assert!((v_bottom_mid - cfg.max_speed_dp_per_sec * 0.5).abs() < 1e-3);
    assert!((v_bottom_edge - cfg.max_speed_dp_per_sec).abs() < 1e-3);

    // 帧增量计算与非有限输入保护。
    let delta = compute_edge_auto_scroll_delta(500.0, 100.0, 400.0, 0.016, cfg);
    assert!((delta - cfg.max_speed_dp_per_sec * 0.016).abs() < 1e-3);
    assert_eq!(
        compute_edge_auto_scroll_velocity(f32::NAN, 100.0, 400.0, cfg),
        0.0
    );
}

// ---------------------------------------------------------------------------
// 6. 上下文敏感右键菜单动作模型与 i18n 文案钩子
// ---------------------------------------------------------------------------

#[test]
fn context_menu_actions_and_injectable_labels() {
    let labels = ReorderMenuLabels {
        reset_to_default: "Reset Order".to_owned(),
        ..ReorderMenuLabels::default()
    };

    let item_out_of_group = build_reorder_context_menu(
        ReorderMenuTargetKind::Item { in_group: false },
        true,
        &labels,
    );
    assert_eq!(
        item_out_of_group
            .iter()
            .map(|e| e.action)
            .collect::<Vec<_>>(),
        vec![
            ReorderMenuAction::InsertSeparatorAbove,
            ReorderMenuAction::InsertSeparatorBelow,
            ReorderMenuAction::MoveIntoNewGroup,
            ReorderMenuAction::ResetToDefault,
        ]
    );
    assert_eq!(
        item_out_of_group.last().map(|e| e.label.as_str()),
        Some("Reset Order")
    );
    assert_eq!(
        item_out_of_group.last().map(|e| e.icon),
        Some(FluentIcon::Undo)
    );

    let item_in_group = build_reorder_context_menu(
        ReorderMenuTargetKind::Item { in_group: true },
        true,
        &labels,
    );
    assert!(
        item_in_group
            .iter()
            .any(|e| e.action == ReorderMenuAction::RemoveFromGroup)
    );

    let group_menu = build_reorder_context_menu(ReorderMenuTargetKind::UserGroup, true, &labels);
    assert_eq!(
        group_menu.iter().map(|e| e.action).collect::<Vec<_>>(),
        vec![
            ReorderMenuAction::RenameGroup,
            ReorderMenuAction::Ungroup,
            ReorderMenuAction::InsertSeparatorAbove,
            ReorderMenuAction::InsertSeparatorBelow,
            ReorderMenuAction::ResetToDefault,
        ]
    );

    let sep_menu = build_reorder_context_menu(ReorderMenuTargetKind::UserSeparator, true, &labels);
    assert_eq!(
        sep_menu.iter().map(|e| e.action).collect::<Vec<_>>(),
        vec![
            ReorderMenuAction::DeleteSeparator,
            ReorderMenuAction::ResetToDefault,
        ]
    );

    let empty_no_groups =
        build_reorder_context_menu(ReorderMenuTargetKind::EmptyArea, false, &labels);
    assert_eq!(
        empty_no_groups.iter().map(|e| e.action).collect::<Vec<_>>(),
        vec![
            ReorderMenuAction::AddSeparator,
            ReorderMenuAction::ResetToDefault,
        ]
    );
}
