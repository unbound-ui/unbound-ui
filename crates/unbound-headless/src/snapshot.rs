#![forbid(unsafe_op_in_unsafe_fn)]

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock, PoisonError};

use serde::{Deserialize, Serialize};
use unbound_math::Rect;

use crate::frame::{Frame, NodeKind, NodeSnapshot, SourceLoc};

pub const MAX_SNAPSHOT_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_SNAPSHOT_NODES: usize = 1_000_000;
pub const MAX_NODE_CHILDREN: usize = 250_000;
pub const MAX_TOTAL_CHILDREN: usize = 4_000_000;
const MAX_INTERN_ENTRIES: usize = 4096;
const MAX_INTERN_LEN: usize = 4096;
const INTERN_OVERFLOW_SENTINEL: &str = "<intern-overflow>";

#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct FrameSnapshot {
    pub viewport: [f32; 4],
    pub nodes: Vec<SnapNode>,
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct SnapNode {
    pub id: u64,
    pub parent: Option<u64>,
    pub children: Vec<u64>,
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub path: String,
    pub rect: [f32; 4],
    pub clip: Option<[f32; 4]>,
    pub kind: u8,
    pub ink: [f32; 4],
    pub ellipsis: bool,
    pub occluded: bool,
    pub min_size: [f32; 2],
    pub overlays_siblings: bool,
    pub scrollable: bool,
    pub text_colors: Option<[u8; 6]>,
}

fn rect_to_array(rect: Rect) -> [f32; 4] {
    [rect.origin.x, rect.origin.y, rect.size.x, rect.size.y]
}

fn rect_from_array(array: [f32; 4]) -> Rect {
    Rect::new(array[0], array[1], array[2], array[3])
}

impl FrameSnapshot {
    #[must_use]
    pub fn capture(frame: &Frame) -> Self {
        Self {
            viewport: rect_to_array(frame.viewport),
            nodes: frame
                .nodes
                .iter()
                .map(|node| {
                    let (kind, ink, ellipsis, occluded, min_size) = match &node.kind {
                        NodeKind::Container => (0u8, Rect::ZERO, false, false, [0.0, 0.0]),
                        NodeKind::Text { ink, ellipsis } => {
                            (1u8, *ink, *ellipsis, false, [0.0, 0.0])
                        }
                        NodeKind::Interactive { min_size, occluded } => {
                            (2u8, Rect::ZERO, false, *occluded, [min_size.x, min_size.y])
                        }
                        NodeKind::Portal => (3u8, Rect::ZERO, false, false, [0.0, 0.0]),
                    };
                    SnapNode {
                        id: node.id,
                        parent: node.parent,
                        children: node.children.clone(),
                        file: node.loc.file.to_owned(),
                        line: node.loc.line,
                        column: node.loc.column,
                        path: node.path.clone(),
                        rect: rect_to_array(node.rect),
                        clip: node.clip.map(rect_to_array),
                        kind,
                        ink: rect_to_array(ink),
                        ellipsis,
                        occluded,
                        min_size,
                        overlays_siblings: node.overlays_siblings,
                        scrollable: node.scrollable,
                        text_colors: node.text_colors.map(|colors| {
                            [
                                colors.foreground[0],
                                colors.foreground[1],
                                colors.foreground[2],
                                colors.background[0],
                                colors.background[1],
                                colors.background[2],
                            ]
                        }),
                    }
                })
                .collect(),
        }
    }

    #[must_use]
    pub fn restore(&self) -> Frame {
        let mut last_file: &'static str = "";
        Frame::from_nodes(
            rect_from_array(self.viewport),
            self.nodes
                .iter()
                .map(|node| {
                    let kind = match node.kind {
                        1 => NodeKind::Text {
                            ink: rect_from_array(node.ink),
                            ellipsis: node.ellipsis,
                        },
                        2 => NodeKind::Interactive {
                            min_size: unbound_math::Vec2::new(node.min_size[0], node.min_size[1]),
                            occluded: node.occluded,
                        },
                        3 => NodeKind::Portal,
                        _ => NodeKind::Container,
                    };
                    let file = intern_cached(&node.file, &mut last_file);
                    NodeSnapshot {
                        id: node.id,
                        parent: node.parent,
                        children: node.children.clone(),
                        loc: SourceLoc {
                            file,
                            line: node.line,
                            column: node.column,
                        },
                        path: node.path.clone(),
                        rect: rect_from_array(node.rect),
                        clip: node.clip.map(rect_from_array),
                        kind,
                        overlays_siblings: node.overlays_siblings,
                        scrollable: node.scrollable,
                        text_colors: node.text_colors.map(|colors| crate::frame::TextColors {
                            foreground: [colors[0], colors[1], colors[2]],
                            background: [colors[3], colors[4], colors[5]],
                        }),
                    }
                })
                .collect(),
        )
    }

    #[must_use]
    fn into_frame(self) -> Frame {
        let mut last_file: &'static str = "";
        Frame::from_nodes(
            rect_from_array(self.viewport),
            self.nodes
                .into_iter()
                .map(|node| {
                    let kind = match node.kind {
                        1 => NodeKind::Text {
                            ink: rect_from_array(node.ink),
                            ellipsis: node.ellipsis,
                        },
                        2 => NodeKind::Interactive {
                            min_size: unbound_math::Vec2::new(node.min_size[0], node.min_size[1]),
                            occluded: node.occluded,
                        },
                        3 => NodeKind::Portal,
                        _ => NodeKind::Container,
                    };
                    let file = intern_cached(&node.file, &mut last_file);
                    NodeSnapshot {
                        id: node.id,
                        parent: node.parent,
                        children: node.children,
                        loc: SourceLoc {
                            file,
                            line: node.line,
                            column: node.column,
                        },
                        path: node.path,
                        rect: rect_from_array(node.rect),
                        clip: node.clip.map(rect_from_array),
                        kind,
                        overlays_siblings: node.overlays_siblings,
                        scrollable: node.scrollable,
                        text_colors: node.text_colors.map(|colors| crate::frame::TextColors {
                            foreground: [colors[0], colors[1], colors[2]],
                            background: [colors[3], colors[4], colors[5]],
                        }),
                    }
                })
                .collect(),
        )
    }
}

#[inline]
fn intern_cached(file: &str, last_file: &mut &'static str) -> &'static str {
    if !last_file.is_empty() && file == *last_file {
        return last_file;
    }
    let interned = intern(file);
    *last_file = interned;
    interned
}

fn intern(file: &str) -> &'static str {
    if file.is_empty() {
        return "";
    }
    if file.len() > MAX_INTERN_LEN {
        return INTERN_OVERFLOW_SENTINEL;
    }
    static INTERNED: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let pool = INTERNED.get_or_init(|| Mutex::new(HashSet::new()));
    let mut guard = pool.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&existing) = guard.get(file) {
        return existing;
    }
    if guard.len() >= MAX_INTERN_ENTRIES {
        return INTERN_OVERFLOW_SENTINEL;
    }
    let leaked: &'static str = Box::leak(file.to_owned().into_boxed_str());
    guard.insert(leaked);
    leaked
}

pub fn capture(frame: &Frame) -> Result<Vec<u8>, postcard::Error> {
    postcard::to_allocvec(&FrameSnapshot::capture(frame))
}

pub fn restore(bytes: &[u8]) -> Result<Frame, postcard::Error> {
    if bytes.len() > MAX_SNAPSHOT_BYTES {
        return Err(postcard::Error::DeserializeBadEncoding);
    }
    let snapshot: FrameSnapshot = postcard::from_bytes(bytes)?;
    if snapshot.nodes.len() > MAX_SNAPSHOT_NODES {
        return Err(postcard::Error::DeserializeBadEncoding);
    }
    let mut total_children = 0usize;
    for node in &snapshot.nodes {
        let count = node.children.len();
        if count > MAX_NODE_CHILDREN {
            return Err(postcard::Error::DeserializeBadEncoding);
        }
        total_children = total_children
            .checked_add(count)
            .ok_or(postcard::Error::DeserializeBadEncoding)?;
        if total_children > MAX_TOTAL_CHILDREN {
            return Err(postcard::Error::DeserializeBadEncoding);
        }
    }
    Ok(snapshot.into_frame())
}

#[derive(Clone, Debug)]
pub struct TimeTravel {
    bytes: rkyv::util::AlignedVec,
}

fn invalid_snapshot_error(msg: &'static str) -> rkyv::rancor::Error {
    <rkyv::rancor::Error as rkyv::rancor::Source>::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        msg,
    ))
}

impl TimeTravel {
    pub fn capture(frame: &Frame) -> Result<Self, rkyv::rancor::Error> {
        let snapshot = FrameSnapshot::capture(frame);
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&snapshot)?;
        Ok(Self { bytes })
    }

    pub fn access(&self) -> Result<&rkyv::Archived<FrameSnapshot>, rkyv::rancor::Error> {
        rkyv::access::<rkyv::Archived<FrameSnapshot>, rkyv::rancor::Error>(&self.bytes)
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn size(&self) -> usize {
        self.bytes.len()
    }

    pub fn restore(&self) -> Result<Frame, rkyv::rancor::Error> {
        let archived = self.access()?;
        validate_archived_limits(archived)?;
        let viewport = rect_from_archived(&archived.viewport);
        let mut last_file: &'static str = "";
        let mut nodes = Vec::with_capacity(archived.nodes.len());
        for node in archived.nodes.iter() {
            let kind = match node.kind {
                1 => NodeKind::Text {
                    ink: rect_from_archived(&node.ink),
                    ellipsis: node.ellipsis,
                },
                2 => NodeKind::Interactive {
                    min_size: unbound_math::Vec2::new(
                        node.min_size[0].to_native(),
                        node.min_size[1].to_native(),
                    ),
                    occluded: node.occluded,
                },
                3 => NodeKind::Portal,
                _ => NodeKind::Container,
            };
            let file = intern_cached(node.file.as_str(), &mut last_file);
            nodes.push(NodeSnapshot {
                id: node.id.to_native(),
                parent: node.parent.as_ref().map(|p| p.to_native()),
                children: node.children.iter().map(|c| c.to_native()).collect(),
                loc: SourceLoc {
                    file,
                    line: node.line.to_native(),
                    column: node.column.to_native(),
                },
                path: node.path.as_str().to_owned(),
                rect: rect_from_archived(&node.rect),
                clip: node.clip.as_ref().map(rect_from_archived),
                kind,
                overlays_siblings: node.overlays_siblings,
                scrollable: node.scrollable,
                text_colors: node
                    .text_colors
                    .as_ref()
                    .map(|colors| crate::frame::TextColors {
                        foreground: [colors[0], colors[1], colors[2]],
                        background: [colors[3], colors[4], colors[5]],
                    }),
            });
        }
        Ok(Frame::from_nodes(viewport, nodes))
    }
}

fn rect_from_archived(array: &[rkyv::Archived<f32>; 4]) -> Rect {
    Rect::new(
        array[0].to_native(),
        array[1].to_native(),
        array[2].to_native(),
        array[3].to_native(),
    )
}

fn validate_archived_limits(
    archived: &rkyv::Archived<FrameSnapshot>,
) -> Result<(), rkyv::rancor::Error> {
    if archived.nodes.len() > MAX_SNAPSHOT_NODES {
        return Err(invalid_snapshot_error(
            "snapshot exceeds maximum allowed node count",
        ));
    }
    let mut total_children = 0usize;
    for node in archived.nodes.iter() {
        let count = node.children.len();
        if count > MAX_NODE_CHILDREN {
            return Err(invalid_snapshot_error(
                "snapshot exceeds per-node children limit",
            ));
        }
        total_children = total_children
            .checked_add(count)
            .ok_or_else(|| invalid_snapshot_error("snapshot total children count overflow"))?;
        if total_children > MAX_TOTAL_CHILDREN {
            return Err(invalid_snapshot_error(
                "snapshot exceeds total children limit",
            ));
        }
    }
    Ok(())
}

pub fn open(bytes: &[u8]) -> Result<TimeTravel, rkyv::rancor::Error> {
    if bytes.len() > MAX_SNAPSHOT_BYTES {
        return Err(invalid_snapshot_error(
            "snapshot exceeds maximum allowed byte size",
        ));
    }
    let mut owned = rkyv::util::AlignedVec::with_capacity(bytes.len());
    owned.extend_from_slice(bytes);
    let archived = rkyv::access::<rkyv::Archived<FrameSnapshot>, rkyv::rancor::Error>(&owned)?;
    validate_archived_limits(archived)?;
    Ok(TimeTravel { bytes: owned })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::FrameBuilder;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    fn sample() -> Frame {
        let mut b = FrameBuilder::new(rect(0.0, 0.0, 800.0, 600.0));
        b.open(NodeKind::Container, rect(0.0, 0.0, 800.0, 600.0), "Root");
        b.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect(10.0, 10.0, 80.0, 30.0),
            "Button",
        );
        b.close();
        b.open(
            NodeKind::Text {
                ink: rect(0.0, 0.0, 12.5, 8.0),
                ellipsis: true,
            },
            rect(0.0, 0.0, 12.5, 8.0),
            "Label",
        );
        b.close();
        b.open(NodeKind::Portal, rect(5.0, 5.0, 100.0, 50.0), "Menu");
        b.close();
        b.close();
        b.build()
    }

    #[test]
    fn a_frame_round_trips_through_postcard() {
        let frame = sample();
        let bytes = capture(&frame).unwrap();
        let restored = restore(&bytes).unwrap();
        assert_eq!(restored.viewport, frame.viewport);
        assert_eq!(restored.nodes.len(), frame.nodes.len());
        for (a, b) in restored.nodes.iter().zip(&frame.nodes) {
            assert_eq!(a.id, b.id);
            assert_eq!(a.parent, b.parent);
            assert_eq!(a.children, b.children);
            assert_eq!(a.rect, b.rect);
            assert_eq!(a.clip, b.clip);
            assert_eq!(a.kind, b.kind);
            assert_eq!(a.path, b.path);
            assert_eq!(a.loc.line, b.loc.line);
        }
    }

    #[test]
    fn a_time_travel_snapshot_round_trips_through_rkyv() {
        let frame = sample();
        let snapshot = TimeTravel::capture(&frame).unwrap();
        let restored = snapshot.restore().unwrap();
        assert_eq!(restored.viewport, frame.viewport);
        assert_eq!(restored.nodes.len(), frame.nodes.len());
        for (a, b) in restored.nodes.iter().zip(&frame.nodes) {
            assert_eq!(a.id, b.id);
            assert_eq!(a.rect, b.rect);
            assert_eq!(a.path, b.path);
        }
    }

    #[test]
    fn the_archive_can_be_read_in_place() {
        let frame = sample();
        let snapshot = TimeTravel::capture(&frame).unwrap();
        let archived = snapshot.access().unwrap();
        assert_eq!(archived.viewport[0], 0.0);
        assert_eq!(archived.viewport[2], 800.0);
        assert_eq!(archived.nodes.len(), frame.nodes.len());
        assert!(archived.nodes[0].path.as_str().contains("Root"));
    }

    #[test]
    fn a_snapshot_survives_a_trip_through_a_buffer() {
        let frame = sample();
        let snapshot = TimeTravel::capture(&frame).unwrap();
        let reopened = open(snapshot.bytes()).unwrap();
        let restored = reopened.restore().unwrap();
        assert_eq!(restored.nodes.len(), frame.nodes.len());
        assert_eq!(restored.nodes[0].path, frame.nodes[0].path);
    }

    #[test]
    fn a_corrupt_buffer_is_rejected_instead_of_read() {
        let frame = sample();
        let snapshot = TimeTravel::capture(&frame).unwrap();
        let mut bytes = snapshot.bytes().to_vec();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        assert!(open(&bytes).is_err());
    }

    #[test]
    fn the_archive_is_compact() {
        let frame = sample();
        let snapshot = TimeTravel::capture(&frame).unwrap();
        assert!(
            snapshot.size() < 64 * 1024,
            "archive is {} bytes",
            snapshot.size()
        );
    }

    #[test]
    fn a_snapshot_carrying_a_zero_id_is_restored_instead_of_panicking() {
        let frame = sample();
        let mut snapshot = FrameSnapshot::capture(&frame);
        snapshot.nodes[0].id = 0;
        let bytes = postcard::to_allocvec(&snapshot).unwrap();
        let restored = restore(&bytes).expect("a malformed id must not abort");
        assert_eq!(restored.nodes.len(), snapshot.nodes.len());
        assert!(restored.get(0).is_some());
    }

    #[test]
    fn a_snapshot_carrying_an_absurd_id_is_restored_instead_of_panicking() {
        let frame = sample();
        let mut snapshot = FrameSnapshot::capture(&frame);
        snapshot.nodes[0].id = u64::MAX;
        let bytes = postcard::to_allocvec(&snapshot).unwrap();
        let restored = restore(&bytes).expect("a malformed id must not abort");
        assert_eq!(restored.nodes.len(), snapshot.nodes.len());
        assert!(restored.get(u64::MAX).is_some());
    }

    #[test]
    fn an_archive_carrying_a_zero_id_is_restored_instead_of_panicking() {
        let frame = sample();
        let mut snapshot = FrameSnapshot::capture(&frame);
        snapshot.nodes[0].id = 0;
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&snapshot).unwrap();
        let reopened = open(&bytes).expect("the archive itself is well formed");
        let restored = reopened.restore().expect("a malformed id must not abort");
        assert_eq!(restored.nodes.len(), snapshot.nodes.len());
        assert!(restored.get(0).is_some());
    }

    #[test]
    fn intern_deduplicates_paths_and_caps_overlong_strings() {
        let first = intern("crates/unbound-headless/src/snapshot.rs");
        let second = intern("crates/unbound-headless/src/snapshot.rs");
        assert!(core::ptr::eq(first.as_ptr(), second.as_ptr()));
        assert_eq!(intern(""), "");

        let huge = "a".repeat(MAX_INTERN_LEN + 1);
        assert_eq!(intern(&huge), INTERN_OVERFLOW_SENTINEL);
    }

    #[test]
    fn open_accepts_unaligned_slice_copy() {
        let frame = sample();
        let snapshot = TimeTravel::capture(&frame).unwrap();
        let mut padded = Vec::with_capacity(snapshot.bytes().len() + 1);
        padded.push(0xAA);
        padded.extend_from_slice(snapshot.bytes());
        let reopened = open(&padded[1..]).expect("unaligned valid archive must open safely");
        assert_eq!(reopened.restore().unwrap().nodes.len(), frame.nodes.len());
    }

    #[test]
    fn direct_archive_restore_preserves_all_node_fields() {
        let mut b = FrameBuilder::new(rect(0.0, 0.0, 640.0, 480.0));
        b.open(NodeKind::Container, rect(0.0, 0.0, 640.0, 480.0), "Root");
        b.set_clip(rect(0.0, 0.0, 640.0, 480.0));
        b.set_scrollable(true);
        b.open(
            NodeKind::Text {
                ink: rect(4.0, 4.0, 40.0, 12.0),
                ellipsis: true,
            },
            rect(4.0, 4.0, 40.0, 12.0),
            "Title",
        );
        b.set_text_colors([240, 240, 240], [16, 16, 16]);
        b.close();
        b.close();
        let frame = b.build();

        let archive = TimeTravel::capture(&frame).unwrap();
        let restored = archive.restore().unwrap();
        assert_eq!(restored.viewport, frame.viewport);
        assert_eq!(restored.nodes.len(), frame.nodes.len());
        assert_eq!(restored.nodes[1].text_colors, frame.nodes[1].text_colors);
        assert_eq!(restored.nodes[1].clip, frame.nodes[1].clip);
        assert!(restored.nodes[1].scrollable);
    }
}
