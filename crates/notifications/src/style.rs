use mecha_wayland::mechanix_widgets::BottomSheetStyle;
use mecha_wayland::prelude::*;

/// Options sheet. Figma: handle 16 from the top, title row 28 below it.
pub const SHEET: BottomSheetStyle = BottomSheetStyle {
    grip_padding_top: 16.0,
    grip_padding_bottom: 28.0,
    scrim_opacity: 0.84,
    ..BottomSheetStyle::standard()
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub variant: TextVariant,
    pub color: ColorRole,
}

impl TextStyle {
    const fn new(variant: TextVariant, color: ColorRole) -> Self {
        Self { variant, color }
    }
}

pub mod color {
    use super::ColorRole;

    /// Panel behind the list. Figma black.
    pub const SCREEN: ColorRole = ColorRole::SurfaceContainerLowest;
    /// Square behind the app glyph. Figma Carbon DT/200 `#232325`.
    pub const ICON_TILE: ColorRole = ColorRole::SurfaceContainerHigh;
    /// Unread row in the drawer. Figma surface `#232325`.
    pub const ROW_UNREAD: ColorRole = ColorRole::Surface;
    /// Expanded stack. Figma surface-container-low `#141415`.
    pub const STACK_EXPANDED: ColorRole = ColorRole::SurfaceContainerLow;
    /// Line between messages in an expanded stack. Figma outline `#373739`.
    pub const DIVIDER: ColorRole = ColorRole::Outline;
    /// "CLEAR ALL" text button label. Figma on-surface `#F5F5F5`.
    pub const CLEAR_ALL: ColorRole = ColorRole::OnSurface;
    /// "Options" swipe button. Figma "Button - tonal", secondary-container
    /// `#232325`.
    pub const OPTIONS: ColorRole = ColorRole::SecondaryContainer;
    /// "Clear" swipe button. Same tonal button as Options.
    pub const CLEAR: ColorRole = ColorRole::SecondaryContainer;
    /// Group "Clear". Figma has no fill, so it matches the expanded stack.
    pub const CHIP: ColorRole = ColorRole::SurfaceContainerLow;
    /// Stack count badge. Figma primary `#F9640D`.
    pub const COUNT_BADGE: ColorRole = ColorRole::Primary;
    pub const COUNT_BADGE_TEXT: ColorRole = ColorRole::OnError;
    /// Stack count badge. Figma `#CCCCCC` on `#2E2E2E`.
    pub const STACK_BADGE: ColorRole = ColorRole::InverseSurface;
    pub const STACK_BADGE_TEXT: ColorRole = ColorRole::InverseOnSurface;
    /// Heads-up "Decline" / "Accept".
    pub const DECLINE: ColorRole = ColorRole::Error;
    pub const ACCEPT: ColorRole = ColorRole::Success;
    /// Empty-state bell. Figma white.
    pub const EMPTY_ICON: ColorRole = ColorRole::OnSurface;
    /// Media play/pause circle. Figma surface-variant `#141415` (same as the card), outline
    /// `#373739` border, on-surface `#F5F5F5` glyph.
    pub const MEDIA_BUTTON: ColorRole = ColorRole::SurfaceContainerLow;
    pub const MEDIA_BUTTON_BORDER: ColorRole = ColorRole::Outline;
    pub const MEDIA_BUTTON_ICON: ColorRole = ColorRole::OnSurface;
    /// Card shadow. Figma `rgba(0,0,0,0.25)`, offset 2,0, blur 1.5.
    pub const SHADOW: ColorRole = ColorRole::Shadow;
    /// Action button. Figma filled `#373739` secondary-fixed-dim, outlined
    /// with an `#373739` outline border and no fill.
    pub const ACTION_FILL: ColorRole = ColorRole::SecondaryFixedDim;
    pub const ACTION_BORDER: ColorRole = ColorRole::Outline;
    /// Line under the reply field, and its caret. Figma primary `#F9640D`.
    pub const REPLY_LINE: ColorRole = ColorRole::Primary;
}

pub mod text {
    use super::TextStyle;
    use super::{ColorRole, TextVariant};

    /// "Today. 19 Sep". Figma Geist Light 16/20, tracking 1, `#8D8D91`.
    pub const DATE_HEADER: TextStyle =
        TextStyle::new(TextVariant::TitleSmall, ColorRole::OnSecondaryFixed);
    /// Options sheet row, e.g. "Remind in 15min". Figma Geist 18/23, `#F5F5F5`.
    pub const MENU_ITEM: TextStyle = TextStyle::new(TextVariant::TitleMedium, ColorRole::OnSurface);
    /// Group label, e.g. "X/Twitter". Figma SemiBold 15, `#A2A2A2`.
    pub const GROUP_HEADER: TextStyle =
        TextStyle::new(TextVariant::LabelLarge, ColorRole::OnSecondaryContainer);
    /// Sender / summary. Figma Geist SemiBold 16/22, `#F5F5F5`.
    pub const CARD_TITLE: TextStyle = TextStyle::new(TextVariant::BodyLarge, ColorRole::OnSurface);
    /// "2m". Figma Geist Mono Medium 14/20, tracking −0.5, `#646468`.
    pub const CARD_TIME: TextStyle =
        TextStyle::new(TextVariant::LabelLarge, ColorRole::OnSurfaceVariant);
    /// Body, one line. Figma Geist Regular 16/22, `#A1A1A5`.
    pub const CARD_BODY: TextStyle =
        TextStyle::new(TextVariant::BodyLarge, ColorRole::OnSecondaryFixedVariant);
    /// Action bar label, e.g. "Reply". Figma Geist Mono Medium 14/20, `#F5F5F5`.
    pub const ACTION: TextStyle = TextStyle::new(TextVariant::LabelLarge, ColorRole::OnSurface);
    /// The same label on a filled button, which needs the brighter on-primary.
    pub const ACTION_FILLED: TextStyle =
        TextStyle::new(TextVariant::LabelLarge, ColorRole::OnPrimary);
    /// Typed reply. Figma Geist Regular 16/22, `#F5F5F5`.
    pub const REPLY: TextStyle = TextStyle::new(TextVariant::BodyLarge, ColorRole::OnSurface);
    /// Hint in the empty reply field. Figma on-surface-variant `#646468`.
    pub const REPLY_HINT: TextStyle =
        TextStyle::new(TextVariant::BodyLarge, ColorRole::OnSurfaceVariant);
    /// "Options" / "Clear". Figma Geist Mono Regular 14/20, tracking −0.5,
    /// on-secondary-container `#A1A1A5`.
    pub const SWIPE_BUTTON: TextStyle =
        TextStyle::new(TextVariant::LabelLarge, ColorRole::OnSecondaryContainer);
    /// Group "Clear". Figma Geist Mono Medium 14/20, `#E0E0E1`.
    pub const CHIP: TextStyle = TextStyle::new(TextVariant::LabelLarge, ColorRole::OnPrimaryFixed);
    /// Media card song title. Figma Geist Regular 20/26, `#F5F5F5`.
    pub const MEDIA_TITLE: TextStyle =
        TextStyle::new(TextVariant::TitleLarge, ColorRole::OnSurface);
    /// Media card artist. Figma Geist Regular 16/22, `#A1A1A5`.
    pub const MEDIA_ARTIST: TextStyle =
        TextStyle::new(TextVariant::BodyLarge, ColorRole::OnSecondaryContainer);
    /// Badge digit. Figma Geist Mono Regular 12/16, `#F5F5F5`.
    pub const BADGE: TextStyle = TextStyle::new(TextVariant::LabelMedium, ColorRole::OnError);
    /// "No new notifications.". Figma same as the date header, 16/20 `#8D8D91`.
    pub const EMPTY: TextStyle =
        TextStyle::new(TextVariant::TitleSmall, ColorRole::OnSecondaryFixed);
}

pub mod space {
    use super::Spacing;

    /// Space above the date row, below the tabs. Figma 8.
    pub const HEADER_TOP: Spacing = Spacing::Space100;
    /// Date row left/right padding. Figma 20.
    pub const HEADER_X: Spacing = Spacing::Space250;
    /// Date row to first card. Figma 12.
    pub const HEADER_TO_LIST: Spacing = Spacing::Space150;
    /// List left/right padding. Figma 8.
    pub const LIST_X: Spacing = Spacing::Space100;
    /// Between cards. Figma 12.
    pub const CARD_GAP: Spacing = Spacing::Space150;
    /// Card padding, all sides. Figma 12.
    pub const CARD_PAD: Spacing = Spacing::Space150;
    /// Icon to text column, text column to time. Figma 12.
    pub const ICON_TO_TEXT: Spacing = Spacing::Space150;
    /// "CLEAR ALL" padding. Figma 6 vertical, 12 horizontal.
    pub const CLEAR_ALL_Y: Spacing = Spacing::Space75;
    pub const CLEAR_ALL_X: Spacing = Spacing::Space150;
    /// Title row to body. Figma 8.
    pub const TITLE_TO_BODY: Spacing = Spacing::Space100;
    /// Expanded content to action bar. Figma 20.
    pub const CONTENT_TO_ACTIONS: Spacing = Spacing::Space250;
    /// Between action buttons. Figma 8.
    pub const ACTION_GAP: Spacing = Spacing::Space100;
    /// Inside an action button, left and right. Figma 12.
    pub const ACTION_PAD_X: Spacing = Spacing::Space150;
    /// Reply field to Send / Cancel. Figma 4.
    pub const REPLY_TO_ACTIONS: Spacing = Spacing::Space50;
    /// Card / Options / Clear while swiping. Figma 14.
    pub const SWIPE_GAP: Spacing = Spacing::Space175;
    /// Chip horizontal padding. Figma 21–24.
    pub const CHIP_X: Spacing = Spacing::Space250;
    /// Empty-state bell to its caption. Figma ~8.
    pub const EMPTY_ICON_TO_TEXT: Spacing = Spacing::Space100;
    /// Menu list top/bottom padding, and each item's top/bottom inset. Figma 2.
    pub const MENU_Y: Spacing = Spacing::Space25;
    /// Each menu item's left/right inset. Figma 4.
    pub const MENU_ITEM_X: Spacing = Spacing::Space50;
    /// Options sheet row left/right padding. Figma 24.
    pub const SHEET_X: Spacing = Spacing::Space300;
    /// Below the options sheet's last row. Figma 8.
    pub const SHEET_BOTTOM: Spacing = Spacing::Space100;
    /// Media card padding. Figma 20 horizontal, 24 vertical.
    pub const MEDIA_PAD_X: Spacing = Spacing::Space250;
    pub const MEDIA_PAD_Y: Spacing = Spacing::Space300;
    /// Between the media card's art, text and button. Figma 16.
    pub const MEDIA_GAP: Spacing = Spacing::Space200;
    /// Between media cards. Figma: same as notification cards.
    pub const MEDIA_LIST_GAP: Spacing = Spacing::Space150;
    /// Media title to artist. Figma ~4.
    pub const MEDIA_TITLE_TO_ARTIST: Spacing = Spacing::Space50;
}

pub mod shape {
    use super::Shape;

    /// Card. Figma square corners.
    pub const CARD: Shape = Shape::None;
    /// App icon square. Figma square corners.
    pub const APP_ICON: Shape = Shape::None;
    /// Contact avatar. Figma 40 circle.
    pub const AVATAR: Shape = Shape::Full;
    /// Action buttons. Figma square corners.
    pub const ACTION: Shape = Shape::None;
    /// Chips and badges. Figma pill.
    pub const PILL: Shape = Shape::Full;
}

/// Component sizes, px. Not theme tokens: they belong to this screen.
pub mod size {
    /// Panel width. Figma 393.
    pub const PANEL_WIDTH: f32 = 393.0;
    /// Panel height. Figma 451.
    pub const PANEL_HEIGHT: f32 = 451.0;
    /// Card minimum height; content sets the real height (80 when
    /// collapsed in Figma). Figma min-h 48.
    pub const CARD_MIN_HEIGHT: f32 = 48.0;
    /// App icon square. Figma 40.
    pub const ICON: f32 = 40.0;
    /// Group header chevron. Figma 20.
    pub const CHEVRON: f32 = 20.0;
    /// One options sheet row. Figma 56.
    pub const SHEET_ROW_HEIGHT: f32 = 56.0;
    /// "CLEAR ALL" button height. Figma 48.
    pub const CLEAR_ALL_HEIGHT: f32 = 48.0;
    /// Count badge, over the icon's top-right corner. Figma 16–34 wide pill.
    pub const COUNT_BADGE: f32 = 16.0;
    /// App badge, bottom-right of the icon. Figma 20.
    pub const APP_BADGE: f32 = 20.0;
    /// "Clear all" chip. Figma 96 × 28.
    pub const CHIP_HEIGHT: f32 = 28.0;
    /// "Options" swipe button's widest. Figma 113 × 96; narrower cards shrink it.
    pub const OPTIONS_WIDTH: f32 = 113.0;
    /// Furthest an opened card rests to the left: Options and a same-width
    /// Clear, each after a `SWIPE_GAP`. Narrower cards use `swipe::OPEN`.
    pub const OPEN_OFFSET: f32 = 2.0 * (OPTIONS_WIDTH + super::space::SWIPE_GAP.dp());
    /// Icon action token. Figma 48.
    pub const ACTION_ICON: f32 = 48.0;
    /// Action button height. Figma 28, inside a 48 touch area.
    pub const ACTION_CHIP_HEIGHT: f32 = 28.0;
    /// Touch area around an action button. Figma 48.
    pub const ACTION_TOUCH: f32 = 48.0;
    /// Reply field, without the line under it. Figma 56 with it.
    pub const REPLY_FIELD: f32 = 55.0;
    pub const REPLY_LINE: f32 = 1.0;
    /// Outlined action button's hairline border.
    pub const ACTION_BORDER: f32 = 1.0;
    /// Media play/pause circle. Figma 56.
    pub const MEDIA_BUTTON: f32 = 56.0;
    /// Album art square. Figma 72, radius 4.
    pub const MEDIA_ART: f32 = 72.0;
    pub const MEDIA_ART_RADIUS: f32 = 4.0;
    /// Visible cards before the list peeks. Figma "3 + 1 peeking".
    pub const VISIBLE_CARDS: usize = 3;
}

/// Swipe thresholds, as a fraction of the card width.
pub mod swipe {
    /// A horizontal move past this many pixels makes the press a swipe.
    pub const SLOP: f32 = 12.0;
    /// Options + Clear start to show and stick. Figma 20 %.
    pub const REVEAL_MIN: f32 = 0.20;
    /// Where an opened card rests, capped at `size::OPEN_OFFSET`. Figma 254 of 524.
    pub const OPEN: f32 = 0.485;
    /// Upper end of the sticky reveal. Figma 60 %.
    pub const REVEAL_MAX: f32 = 0.60;
    /// Past this the card is dismissed. Figma 65 %.
    pub const DISMISS: f32 = 0.65;
    /// A vertical swipe past this many pixels expands (down) or collapses
    /// (up) the card. Figma gives no number.
    pub const EXPAND: f32 = 40.0;
}
