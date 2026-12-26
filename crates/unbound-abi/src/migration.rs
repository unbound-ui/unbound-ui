use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

pub const MAGIC: [u8; 4] = *b"UBMF";
pub const ENVELOPE_VERSION: u16 = 1;
const HEADER_LEN: usize = 8;
const RECORD_HEADER_LEN: usize = 6;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Field<'a> {
    pub id: u16,
    pub bytes: &'a [u8],
}

impl<'a> Field<'a> {
    #[must_use]
    pub const fn new(id: u16, bytes: &'a [u8]) -> Self {
        Self { id, bytes }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationError {
    Truncated,
    BadMagic,
    UnsupportedVersion(u16),
    DuplicateField(u16),
    TrailingBytes,
    TooManyFields,
    FieldTooLarge,
    MissingField(u16),
}

impl core::fmt::Display for MigrationError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Truncated => formatter.write_str("migration payload is truncated"),
            Self::BadMagic => formatter.write_str("migration payload has a bad magic"),
            Self::UnsupportedVersion(version) => {
                write!(formatter, "unsupported migration version {version}")
            }
            Self::DuplicateField(id) => write!(formatter, "duplicate field id {id}"),
            Self::TrailingBytes => formatter.write_str("trailing bytes after the last field"),
            Self::TooManyFields => formatter.write_str("too many fields"),
            Self::FieldTooLarge => formatter.write_str("field payload is too large"),
            Self::MissingField(id) => write!(formatter, "missing required field {id}"),
        }
    }
}

impl std::error::Error for MigrationError {}

pub fn encode(fields: &[Field<'_>]) -> Result<Vec<u8>, MigrationError> {
    let count = u16::try_from(fields.len()).map_err(|_| MigrationError::TooManyFields)?;
    let total = fields.iter().try_fold(HEADER_LEN, |total, field| {
        let len = u32::try_from(field.bytes.len()).map_err(|_| MigrationError::FieldTooLarge)?;
        total
            .checked_add(RECORD_HEADER_LEN)
            .and_then(|acc| acc.checked_add(len as usize))
            .ok_or(MigrationError::TooManyFields)
    })?;
    if total > isize::MAX as usize {
        return Err(MigrationError::FieldTooLarge);
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&ENVELOPE_VERSION.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    for field in fields {
        let len = u32::try_from(field.bytes.len()).map_err(|_| MigrationError::FieldTooLarge)?;
        out.extend_from_slice(&field.id.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(field.bytes);
    }
    Ok(out)
}

pub fn decode(bytes: &[u8]) -> Result<Vec<Field<'_>>, MigrationError> {
    let mut fields = Vec::new();
    let mut seen_large = HashSet::new();
    decode_into(bytes, &mut fields, &mut seen_large)?;
    Ok(fields)
}

fn decode_into<'a>(
    bytes: &'a [u8],
    fields: &mut Vec<Field<'a>>,
    seen_large: &mut HashSet<u16>,
) -> Result<(), MigrationError> {
    fields.clear();
    seen_large.clear();
    if bytes.len() < HEADER_LEN {
        return Err(MigrationError::Truncated);
    }
    if bytes[..4] != MAGIC {
        return Err(MigrationError::BadMagic);
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if version != ENVELOPE_VERSION {
        return Err(MigrationError::UnsupportedVersion(version));
    }
    let count = usize::from(u16::from_le_bytes([bytes[6], bytes[7]]));
    let max_possible = (bytes.len() - HEADER_LEN) / RECORD_HEADER_LEN;
    if count > max_possible {
        return Err(MigrationError::Truncated);
    }
    let mut offset = HEADER_LEN;
    if fields.capacity() < count {
        fields.reserve(count - fields.capacity());
    }
    let use_hash = count > 32;
    if use_hash && seen_large.capacity() < count {
        seen_large.reserve(count - seen_large.capacity());
    }
    for _ in 0..count {
        if bytes.len() - offset < RECORD_HEADER_LEN {
            return Err(MigrationError::Truncated);
        }
        let id = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
        let len = u32::from_le_bytes([
            bytes[offset + 2],
            bytes[offset + 3],
            bytes[offset + 4],
            bytes[offset + 5],
        ]) as usize;
        offset += RECORD_HEADER_LEN;
        let end = offset.checked_add(len).ok_or(MigrationError::Truncated)?;
        if end > bytes.len() {
            return Err(MigrationError::Truncated);
        }
        if use_hash {
            if !seen_large.insert(id) {
                return Err(MigrationError::DuplicateField(id));
            }
        } else if fields.iter().any(|field: &Field<'_>| field.id == id) {
            return Err(MigrationError::DuplicateField(id));
        }
        fields.push(Field::new(id, &bytes[offset..end]));
        offset = end;
    }
    if offset != bytes.len() {
        return Err(MigrationError::TrailingBytes);
    }
    Ok(())
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FieldSpec {
    pub id: u16,
    pub default: Option<&'static [u8]>,
}

impl FieldSpec {
    #[must_use]
    pub const fn required(id: u16) -> Self {
        Self { id, default: None }
    }

    #[must_use]
    pub const fn optional(id: u16, default: &'static [u8]) -> Self {
        Self {
            id,
            default: Some(default),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigratedField<'a> {
    pub id: u16,
    pub bytes: Cow<'a, [u8]>,
    pub from_default: bool,
}

pub fn migrate<'a>(
    bytes: &'a [u8],
    schema: &[FieldSpec],
) -> Result<Vec<MigratedField<'a>>, MigrationError> {
    let mut incoming = Vec::new();
    let mut seen_large = HashSet::new();
    let mut index_large = HashMap::new();
    let mut out = Vec::with_capacity(schema.len());
    migrate_into(
        bytes,
        schema,
        &mut incoming,
        &mut seen_large,
        &mut index_large,
        &mut out,
    )?;
    Ok(out)
}

fn migrate_into<'a>(
    bytes: &'a [u8],
    schema: &[FieldSpec],
    incoming: &mut Vec<Field<'a>>,
    seen_large: &mut HashSet<u16>,
    index_large: &mut HashMap<u16, &'a [u8]>,
    out: &mut Vec<MigratedField<'a>>,
) -> Result<(), MigrationError> {
    decode_into(bytes, incoming, seen_large)?;
    out.clear();
    if out.capacity() < schema.len() {
        out.reserve(schema.len() - out.capacity());
    }
    index_large.clear();
    let use_index = incoming.len() > 32;
    if use_index {
        if index_large.capacity() < incoming.len() {
            index_large.reserve(incoming.len() - index_large.capacity());
        }
        for field in incoming.iter() {
            index_large.insert(field.id, field.bytes);
        }
    }
    for spec in schema {
        let found = if use_index {
            index_large.get(&spec.id).copied()
        } else {
            incoming
                .iter()
                .find(|field| field.id == spec.id)
                .map(|field| field.bytes)
        };
        match found {
            Some(field_bytes) => out.push(MigratedField {
                id: spec.id,
                bytes: Cow::Borrowed(field_bytes),
                from_default: false,
            }),
            None => match spec.default {
                Some(default) => out.push(MigratedField {
                    id: spec.id,
                    bytes: Cow::Borrowed(default),
                    from_default: true,
                }),
                None => return Err(MigrationError::MissingField(spec.id)),
            },
        }
    }
    Ok(())
}

const LIST_HEADER_LEN: usize = 4;
const ITEM_LENGTH_LEN: usize = 4;

pub fn encode_list<T, F>(items: &[T], mut encode_item: F) -> Result<Vec<u8>, MigrationError>
where
    F: FnMut(&T) -> Result<Vec<u8>, MigrationError>,
{
    let count = u32::try_from(items.len()).map_err(|_| MigrationError::TooManyFields)?;
    let mut out = Vec::with_capacity(
        items
            .len()
            .min(4096)
            .saturating_mul(8)
            .saturating_add(LIST_HEADER_LEN),
    );
    out.extend_from_slice(&count.to_le_bytes());
    for item in items {
        let envelope = encode_item(item)?;
        let len = u32::try_from(envelope.len()).map_err(|_| MigrationError::FieldTooLarge)?;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&envelope);
    }
    Ok(out)
}

pub fn migrate_list<T, F>(
    bytes: &[u8],
    item_schema: &[FieldSpec],
    mut decode_item: F,
) -> Result<Vec<T>, MigrationError>
where
    F: FnMut(&[MigratedField<'_>]) -> Result<T, MigrationError>,
{
    if bytes.len() < LIST_HEADER_LEN {
        return Err(MigrationError::Truncated);
    }
    let count = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let max_possible = (bytes.len() - LIST_HEADER_LEN) / (ITEM_LENGTH_LEN + HEADER_LEN);
    if count > max_possible {
        return Err(MigrationError::Truncated);
    }
    let mut offset = LIST_HEADER_LEN;
    let mut items = Vec::with_capacity(count.min(4096));
    let mut incoming_scratch = Vec::new();
    let mut seen_scratch = HashSet::new();
    let mut index_scratch = HashMap::new();
    let mut migrated_scratch = Vec::with_capacity(item_schema.len());
    for _ in 0..count {
        if bytes.len() - offset < ITEM_LENGTH_LEN {
            return Err(MigrationError::Truncated);
        }
        let len = u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        offset += ITEM_LENGTH_LEN;
        let end = offset.checked_add(len).ok_or(MigrationError::Truncated)?;
        if end > bytes.len() {
            return Err(MigrationError::Truncated);
        }
        migrate_into(
            &bytes[offset..end],
            item_schema,
            &mut incoming_scratch,
            &mut seen_scratch,
            &mut index_scratch,
            &mut migrated_scratch,
        )?;
        items.push(decode_item(&migrated_scratch)?);
        offset = end;
    }
    if offset != bytes.len() {
        return Err(MigrationError::TrailingBytes);
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_round_trip_in_order() {
        let bytes = encode(&[Field::new(2, b"title"), Field::new(1, b"\x05")]).unwrap();
        let decoded = decode(&bytes).unwrap();
        assert_eq!(
            decoded,
            vec![Field::new(2, b"title"), Field::new(1, b"\x05")]
        );
    }

    #[test]
    fn a_new_field_takes_its_default() {
        let old = encode(&[Field::new(1, b"count")]).unwrap();
        let schema = [
            FieldSpec::required(1),
            FieldSpec::optional(2, b"default title"),
        ];
        let migrated = migrate(&old, &schema).unwrap();
        assert_eq!(migrated.len(), 2);
        assert_eq!(migrated[0].bytes.as_ref(), b"count");
        assert!(!migrated[0].from_default);
        assert_eq!(migrated[1].bytes.as_ref(), b"default title");
        assert!(migrated[1].from_default);
    }

    #[test]
    fn a_removed_field_is_dropped_and_order_follows_the_new_schema() {
        let old = encode(&[
            Field::new(1, b"one"),
            Field::new(9, b"gone"),
            Field::new(2, b"two"),
        ])
        .unwrap();
        let schema = [FieldSpec::required(2), FieldSpec::required(1)];
        let migrated = migrate(&old, &schema).unwrap();
        let ids: Vec<u16> = migrated.iter().map(|field| field.id).collect();
        assert_eq!(ids, vec![2, 1]);
        assert_eq!(migrated[0].bytes.as_ref(), b"two");
    }

    #[test]
    fn a_missing_required_field_is_an_error() {
        let old = encode(&[Field::new(1, b"count")]).unwrap();
        let error = migrate(&old, &[FieldSpec::required(2)]).unwrap_err();
        assert_eq!(error, MigrationError::MissingField(2));
        assert_eq!(error.to_string(), "missing required field 2");
    }

    #[test]
    fn structural_corruption_is_rejected() {
        assert_eq!(decode(&[]), Err(MigrationError::Truncated));
        assert_eq!(
            decode(b"NOPE\x01\x00\x00\x00"),
            Err(MigrationError::BadMagic)
        );

        let mut future = encode(&[]).unwrap();
        future[4] = 99;
        assert_eq!(decode(&future), Err(MigrationError::UnsupportedVersion(99)));

        let mut truncated = encode(&[Field::new(1, b"hello")]).unwrap();
        truncated.pop();
        assert_eq!(decode(&truncated), Err(MigrationError::Truncated));

        let mut trailing = encode(&[]).unwrap();
        trailing.push(0);
        assert_eq!(decode(&trailing), Err(MigrationError::TrailingBytes));
    }

    #[test]
    fn duplicate_field_ids_are_rejected() {
        let bytes = encode(&[Field::new(1, b"a"), Field::new(1, b"b")]).unwrap();
        assert_eq!(decode(&bytes), Err(MigrationError::DuplicateField(1)));
    }

    #[test]
    fn an_empty_schema_accepts_an_empty_envelope() {
        let bytes = encode(&[]).unwrap();
        assert!(decode(&bytes).unwrap().is_empty());
        assert!(migrate(&bytes, &[]).unwrap().is_empty());
    }

    #[test]
    fn a_field_length_cannot_exceed_the_header() {
        let mut bytes = encode(&[]).unwrap();
        bytes[6] = 1;
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode(&bytes), Err(MigrationError::Truncated));
    }

    #[derive(Debug, PartialEq)]
    struct Item {
        name: String,
        done: bool,
        priority: u8,
    }

    const ITEM_NAME: u16 = 1;
    const ITEM_DONE: u16 = 2;
    const ITEM_PRIORITY: u16 = 3;

    const ITEM_V1: &[FieldSpec] = &[
        FieldSpec::required(ITEM_NAME),
        FieldSpec::required(ITEM_DONE),
    ];
    const ITEM_V2: &[FieldSpec] = &[
        FieldSpec::required(ITEM_NAME),
        FieldSpec::required(ITEM_DONE),
        FieldSpec::optional(ITEM_PRIORITY, &[0]),
    ];

    fn encode_item(item: &Item, schema: &[FieldSpec]) -> Result<Vec<u8>, MigrationError> {
        let name = postcard::to_allocvec(&item.name).unwrap();
        let done = postcard::to_allocvec(&item.done).unwrap();
        let priority = postcard::to_allocvec(&item.priority).unwrap();
        let mut fields = vec![Field::new(ITEM_NAME, &name), Field::new(ITEM_DONE, &done)];
        if schema.iter().any(|spec| spec.id == ITEM_PRIORITY) {
            fields.push(Field::new(ITEM_PRIORITY, &priority));
        }
        encode(&fields)
    }

    fn decode_item(fields: &[MigratedField<'_>]) -> Result<Item, MigrationError> {
        let read = |id: u16| fields.iter().find(|field| field.id == id).unwrap();
        Ok(Item {
            name: postcard::from_bytes(&read(ITEM_NAME).bytes).unwrap(),
            done: postcard::from_bytes(&read(ITEM_DONE).bytes).unwrap(),
            priority: postcard::from_bytes(&read(ITEM_PRIORITY).bytes).unwrap(),
        })
    }

    fn sample_items(count: usize, priority: u8) -> Vec<Item> {
        (0..count)
            .map(|index| Item {
                name: format!("row {index}"),
                done: index % 3 == 0,
                priority,
            })
            .collect()
    }

    #[test]
    fn a_list_round_trips_each_item_as_its_own_envelope() {
        let items = sample_items(100, 0);
        let bytes = encode_list(&items, |item| encode_item(item, ITEM_V2)).unwrap();
        let decoded = migrate_list(&bytes, ITEM_V2, decode_item).unwrap();
        assert_eq!(decoded, items);
    }

    #[test]
    fn every_item_of_a_v1_list_gains_the_v2_default_independently() {
        let items = sample_items(100, 0);
        let bytes = encode_list(&items, |item| encode_item(item, ITEM_V1)).unwrap();
        let decoded = migrate_list(&bytes, ITEM_V2, decode_item).unwrap();
        assert_eq!(decoded.len(), 100);
        for (old, new) in items.iter().zip(&decoded) {
            assert_eq!(new.name, old.name);
            assert_eq!(new.done, old.done);
            assert_eq!(new.priority, 0, "the new field takes its default");
        }
    }

    #[test]
    fn a_truncated_list_is_rejected_without_allocating_the_claimed_count() {
        let items = sample_items(3, 1);
        let mut bytes = encode_list(&items, |item| encode_item(item, ITEM_V2)).unwrap();
        bytes.truncate(bytes.len() - 1);
        assert_eq!(
            migrate_list::<Item, _>(&bytes, ITEM_V2, decode_item),
            Err(MigrationError::Truncated)
        );

        let mut lie = vec![0xFF, 0xFF, 0xFF, 0xFF];
        lie.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(
            migrate_list::<Item, _>(&lie, ITEM_V2, decode_item),
            Err(MigrationError::Truncated)
        );
    }

    #[test]
    fn trailing_bytes_after_a_list_are_rejected() {
        let items = sample_items(1, 0);
        let mut bytes = encode_list(&items, |item| encode_item(item, ITEM_V2)).unwrap();
        bytes.push(0);
        assert_eq!(
            migrate_list::<Item, _>(&bytes, ITEM_V2, decode_item),
            Err(MigrationError::TrailingBytes)
        );
    }

    #[test]
    fn oversized_claimed_field_count_is_rejected_immediately() {
        let mut lie = Vec::new();
        lie.extend_from_slice(&MAGIC);
        lie.extend_from_slice(&ENVELOPE_VERSION.to_le_bytes());
        lie.extend_from_slice(&u16::MAX.to_le_bytes());
        assert_eq!(decode(&lie), Err(MigrationError::Truncated));
    }

    #[test]
    fn large_field_set_deduplicates_and_round_trips() {
        let storage: Vec<[u8; 2]> = (0u16..64).map(u16::to_le_bytes).collect();
        let fields: Vec<Field<'_>> = storage
            .iter()
            .enumerate()
            .map(|(i, b)| Field::new(i as u16, b.as_slice()))
            .collect();
        let encoded = encode(&fields).unwrap();
        assert_eq!(decode(&encoded).unwrap(), fields);

        let mut dup_fields = fields;
        dup_fields.push(Field::new(42, b"dup"));
        let dup_encoded = encode(&dup_fields).unwrap();
        assert_eq!(
            decode(&dup_encoded),
            Err(MigrationError::DuplicateField(42))
        );
    }

    #[test]
    fn large_schema_migration_uses_index_and_handles_defaults_and_missing() {
        let storage: Vec<[u8; 2]> = (0u16..48).map(u16::to_le_bytes).collect();
        let fields: Vec<Field<'_>> = storage
            .iter()
            .enumerate()
            .map(|(i, b)| Field::new(i as u16, b.as_slice()))
            .collect();
        let encoded = encode(&fields).unwrap();

        let mut schema: Vec<FieldSpec> = (1u16..48).rev().map(FieldSpec::required).collect();
        schema.push(FieldSpec::optional(99, b"def"));
        let migrated = migrate(&encoded, &schema).unwrap();
        assert_eq!(migrated.len(), 48);
        assert_eq!(migrated[0].id, 47);
        assert_eq!(migrated[0].bytes.as_ref(), &47u16.to_le_bytes());
        assert!(!migrated[0].from_default);
        assert_eq!(migrated[47].id, 99);
        assert_eq!(migrated[47].bytes.as_ref(), b"def");
        assert!(migrated[47].from_default);

        schema.push(FieldSpec::required(100));
        assert_eq!(
            migrate(&encoded, &schema),
            Err(MigrationError::MissingField(100))
        );
    }
}
