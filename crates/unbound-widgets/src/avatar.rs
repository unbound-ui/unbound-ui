
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput};

pub const AVATAR_DEFAULT_SIZE: f32 = 40.0;

pub const AVATAR_FONT_SIZE_RATIO: f32 = 0.42;

pub const AVATAR_STROKE_WIDTH: f32 = 1.0;

pub const AVATAR_BADGE_STROKE_WIDTH: f32 = 2.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presence {
    #[default]
    Online,
    Away,
    Busy,
    Offline,
}

impl Presence {
    #[must_use]
    pub fn token(self) -> Token {
        match self {
            Self::Online => Token::SUCCESS,
            Self::Away => Token::WARNING,
            Self::Busy => Token::ERROR,
            Self::Offline => Token::OUTLINE_STRONG,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Online => "Online",
            Self::Away => "Away",
            Self::Busy => "Busy",
            Self::Offline => "Offline",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AvatarDesc {
    pub rect: Rect,
    pub name: String,
    pub presence: Option<Presence>,
    pub fill: Token,
    pub z: u16,
}

impl AvatarDesc {
    #[must_use]
    pub fn new(rect: Rect, name: impl Into<String>) -> Self {
        Self {
            rect,
            name: name.into(),
            presence: None,
            fill: Token::PRIMARY_SOFT,
            z: 540,
        }
    }

    #[must_use]
    pub fn presence(mut self, presence: Presence) -> Self {
        self.presence = Some(presence);
        self
    }

    #[must_use]
    pub fn radius(&self) -> f32 {
        (self.rect.size.x.min(self.rect.size.y) * 0.5).max(0.0)
    }

    #[must_use]
    pub fn font_size(&self) -> f32 {
        (self.radius() * 2.0 * AVATAR_FONT_SIZE_RATIO).max(1.0)
    }

    #[must_use]
    pub fn image_rect(&self) -> Rect {
        let size = self.radius() * 2.0;
        Rect::new(
            self.rect.origin.x + (self.rect.size.x - size) * 0.5,
            self.rect.origin.y + (self.rect.size.y - size) * 0.5,
            size,
            size,
        )
    }

    #[must_use]
    pub fn presence_rect(&self) -> Option<Rect> {
        self.presence?;
        let size = (self.radius() * 0.6).max(6.0);
        Some(Rect::new(
            self.image_rect().max().x - size,
            self.image_rect().max().y - size,
            size,
            size,
        ))
    }

    #[must_use]
    pub fn initials(&self) -> String {
        initials(&self.name)
    }
}

#[must_use]
pub fn initials(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return "?".to_owned();
    }
    let mut words = trimmed.split_whitespace();
    let first = words.next().unwrap_or("");
    let second = words.next();
    let mut out = String::with_capacity(4);
    if let Some(second) = second {
        if let Some(ch) = first.chars().next() {
            out.extend(ch.to_uppercase());
        }
        if let Some(ch) = second.chars().next() {
            out.extend(ch.to_uppercase());
        }
    } else {
        out.extend(first.chars().take(2).flat_map(char::to_uppercase));
    }
    out
}

#[must_use]
pub fn emit_avatar(
    node: u64,
    desc: &AvatarDesc,
    avatar_glyphs: &[GlyphQuad],
    control: ControlState,
) -> WidgetOutput {
    let radius = desc.radius();
    let mut primitives = Vec::with_capacity(3 + avatar_glyphs.len());
    let mut payloads = Vec::with_capacity(avatar_glyphs.len());
    primitives.push(outlined(
        desc.image_rect(),
        radius,
        desc.fill,
        Token::CARD_BORDER,
        AVATAR_STROKE_WIDTH,
        0.0,
        desc.z,
    )
    .with_corner_exempt());
    glyphs(
        avatar_glyphs,
        Token::PRIMARY,
        desc.z + 1,
        &mut primitives,
        &mut payloads,
    );
    if let Some(dot) = desc.presence_rect() {
        let ring = dot.inflate(AVATAR_BADGE_STROKE_WIDTH);
        primitives.push(surface(ring, ring.size.x * 0.5, Token::SURFACE, desc.z + 2).with_corner_exempt());
        primitives.push(surface(
            dot,
            dot.size.x * 0.5,
            desc.presence.map_or(Token::SUCCESS, Presence::token),
            desc.z + 3,
        )
        .with_corner_exempt());
    }

    let mut a11y = A11yNode::new(Role::Image, desc.name.clone(), desc.rect);
    if let Some(presence) = desc.presence {
        a11y.description = presence.label().to_owned();
    }
    a11y.disabled = control.disabled;

    WidgetOutput {
        primitives,
        payloads,
        hit: Some(
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_shape(Shape::Rounded { radii: [radius; 4], corner_n: 2.0 })
                .with_cursor(CursorKind::Default),
        ),
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AvatarGroupDesc {
    pub rect: Rect,
    pub avatars: Vec<AvatarDesc>,
    pub overlap: f32,
    pub max_visible: usize,
    pub z: u16,
}

impl AvatarGroupDesc {
    #[must_use]
    pub fn new(rect: Rect, avatars: Vec<AvatarDesc>) -> Self {
        Self {
            rect,
            avatars,
            overlap: 24.0,
            max_visible: 5,
            z: 540,
        }
    }

    #[must_use]
    pub fn avatar_size(&self) -> f32 {
        self.rect.size.y.max(1.0)
    }

    #[must_use]
    pub fn visible_count(&self) -> usize {
        self.avatars.len().min(self.max_visible)
    }

    #[must_use]
    pub fn overflow(&self) -> usize {
        self.avatars.len().saturating_sub(self.visible_count())
    }

    #[must_use]
    pub fn avatar_rect(&self, index: usize) -> Option<Rect> {
        if index >= self.visible_count() {
            return None;
        }
        let size = self.avatar_size();
        let step = self.overlap.max(1.0).min(size);
        Some(Rect::new(
            self.rect.origin.x + index as f32 * step,
            self.rect.origin.y,
            size,
            size,
        ))
    }

    #[must_use]
    pub fn overflow_rect(&self) -> Option<Rect> {
        if self.overflow() == 0 {
            return None;
        }
        let size = self.avatar_size();
        let step = self.overlap.max(1.0).min(size);
        Some(Rect::new(
            self.rect.origin.x + self.visible_count() as f32 * step,
            self.rect.origin.y,
            size,
            size,
        ))
    }

    #[must_use]
    pub fn painted_width(&self) -> f32 {
        let size = self.avatar_size();
        let count = self.visible_count() + usize::from(self.overflow() > 0);
        if count == 0 {
            return 0.0;
        }
        let step = self.overlap.max(1.0).min(size);
        (count - 1) as f32 * step + size
    }
}

#[must_use]
pub fn emit_avatar_group(
    group: &AvatarGroupDesc,
    member_glyphs: &[Vec<GlyphQuad>],
    overflow_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::new();
    let mut payloads = Vec::new();
    for (index, avatar) in group.avatars.iter().take(group.visible_count()).enumerate() {
        let Some(rect) = group.avatar_rect(index) else {
            continue;
        };
        let ring = rect.inflate(2.0);
        primitives.push(surface(ring, ring.size.x * 0.5, Token::SURFACE, group.z).with_corner_exempt());
        primitives.push(surface(rect, rect.size.x * 0.5, avatar.fill, group.z + 1).with_corner_exempt());
        if let Some(dot) = avatar.presence_rect() {
            primitives.push(surface(
                dot,
                dot.size.x * 0.5,
                avatar.presence.map_or(Token::SUCCESS, Presence::token),
                group.z + 2,
            )
            .with_corner_exempt());
        }
        if let Some(member) = member_glyphs.get(index) {
            glyphs(
                member,
                Token::PRIMARY,
                group.z + 3,
                &mut primitives,
                &mut payloads,
            );
        }
    }
    if let Some(rect) = group.overflow_rect() {
        primitives.push(surface(
            rect,
            rect.size.x * 0.5,
            Token::SURFACE_SUNKEN,
            group.z,
        )
        .with_corner_exempt());
        glyphs(
            overflow_glyphs,
            Token::TEXT_SECONDARY,
            group.z + 1,
            &mut primitives,
            &mut payloads,
        );
    }

    let names: Vec<&str> = group
        .avatars
        .iter()
        .take(group.visible_count())
        .map(|avatar| avatar.name.as_str())
        .collect();
    let mut a11y = A11yNode::new(Role::Group, names.join(", "), group.rect);
    a11y.description = if group.overflow() > 0 {
        format!("{} more", group.overflow())
    } else {
        String::new()
    };

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_use_two_words_or_two_characters() {
        assert_eq!(initials("Ada Lovelace"), "AL");
        assert_eq!(initials("grace"), "GR");
        assert_eq!(initials("张伟"), "张伟"); // lang-ok: two-character CJK name
        assert_eq!(initials("  "), "?");
    }

    #[test]
    fn the_circle_inscribes_the_square() {
        let avatar = AvatarDesc::new(Rect::new(0.0, 0.0, 40.0, 40.0), "Ada");
        assert_eq!(avatar.radius(), 20.0);
        assert_eq!(avatar.image_rect(), avatar.rect);
    }

    #[test]
    fn a_non_square_box_centres_the_circle() {
        let avatar = AvatarDesc::new(Rect::new(0.0, 0.0, 60.0, 40.0), "Ada");
        assert_eq!(avatar.radius(), 20.0);
        assert_eq!(avatar.image_rect().origin.x, 10.0);
    }

    #[test]
    fn the_presence_dot_sits_on_the_bottom_trailing_edge() {
        let avatar =
            AvatarDesc::new(Rect::new(0.0, 0.0, 40.0, 40.0), "Ada").presence(Presence::Busy);
        let dot = avatar.presence_rect().expect("dot");
        assert!(avatar.rect.contains_rect(&dot));
        assert!(dot.max().x >= avatar.rect.max().x - 12.0);
        assert_eq!(Presence::Busy.token(), Token::ERROR);
    }

    #[test]
    fn the_group_overlaps_and_reports_overflow() {
        let avatars: Vec<AvatarDesc> = (0..7)
            .map(|index| AvatarDesc::new(Rect::new(0.0, 0.0, 32.0, 32.0), format!("User {index}")))
            .collect();
        let group = AvatarGroupDesc::new(Rect::new(0.0, 0.0, 200.0, 32.0), avatars);
        assert_eq!(group.visible_count(), 5);
        assert_eq!(group.overflow(), 2);
        assert_eq!(group.avatar_rect(1).unwrap().origin.x, 24.0);
        assert_eq!(group.overflow_rect().unwrap().origin.x, 120.0);
        assert_eq!(group.painted_width(), 152.0);
    }

    #[test]
    fn the_avatar_emitter_labels_the_image() {
        let avatar =
            AvatarDesc::new(Rect::new(0.0, 0.0, 40.0, 40.0), "Ada").presence(Presence::Online);
        let output = emit_avatar(4, &avatar, &[], ControlState::default());
        let a11y = output.a11y.expect("image");
        assert_eq!(a11y.role, Role::Image);
        assert_eq!(a11y.label, "Ada");
        assert_eq!(a11y.description, "Online");
        assert!(output.hit.is_some());
    }

    #[test]
    fn the_group_emitter_paints_rings_and_the_counter() {
        let avatars = vec![
            AvatarDesc::new(Rect::new(0.0, 0.0, 32.0, 32.0), "Ada"),
            AvatarDesc::new(Rect::new(0.0, 0.0, 32.0, 32.0), "Grace"),
        ];
        let group = AvatarGroupDesc::new(Rect::new(0.0, 0.0, 100.0, 32.0), avatars);
        let output = emit_avatar_group(&group, &[], &[]);
        assert_eq!(output.a11y.expect("group").role, Role::Group);
        assert_eq!(output.primitives.len(), 4, "two rings and two circles");
    }
}
