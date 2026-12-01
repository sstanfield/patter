//! Cells: the 16-byte unit of the grid.

/// A color as stored in a cell: the terminal default, a palette index, or RGB.
///
/// Packed in a `u32`: the top byte is the tag, the rest the payload.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Color(u32);

/// The decoded form of a [`Color`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorKind {
    /// The default foreground or background (depending on where it is used).
    Default,
    /// One of the 256 palette entries.
    Indexed(u8),
    /// A direct color.
    Rgb(u8, u8, u8),
}

const TAG_INDEXED: u32 = 1 << 24;
const TAG_RGB: u32 = 2 << 24;

impl Color {
    /// The default color.
    pub const DEFAULT: Color = Color(0);

    /// Palette entry `i`.
    pub const fn indexed(i: u8) -> Color {
        Color(TAG_INDEXED | i as u32)
    }

    /// A direct color.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color(TAG_RGB | (r as u32) << 16 | (g as u32) << 8 | b as u32)
    }

    /// Decodes the color.
    pub const fn kind(self) -> ColorKind {
        match self.0 & 0xFF00_0000 {
            TAG_INDEXED => ColorKind::Indexed(self.0 as u8),
            TAG_RGB => ColorKind::Rgb((self.0 >> 16) as u8, (self.0 >> 8) as u8, self.0 as u8),
            _ => ColorKind::Default,
        }
    }

    /// True for [`Color::DEFAULT`].
    pub const fn is_default(self) -> bool {
        self.0 == 0
    }
}

impl core::fmt::Debug for Color {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.kind() {
            ColorKind::Default => write!(f, "default"),
            ColorKind::Indexed(i) => write!(f, "{i}"),
            ColorKind::Rgb(r, g, b) => write!(f, "#{r:02x}{g:02x}{b:02x}"),
        }
    }
}

/// Underline styles (SGR 4 and its `4:n` sub-parameters, SGR 21).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum UnderlineStyle {
    /// No underline.
    None = 0,
    /// `4`, `4:1`.
    Single = 1,
    /// `21`, `4:2`.
    Double = 2,
    /// `4:3`.
    Curly = 3,
    /// `4:4`.
    Dotted = 4,
    /// `4:5`.
    Dashed = 5,
}

/// Cell attribute bit flags.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Attrs(pub u16);

impl Attrs {
    /// SGR 1.
    pub const BOLD: u16 = 1 << 0;
    /// SGR 2.
    pub const DIM: u16 = 1 << 1;
    /// SGR 3.
    pub const ITALIC: u16 = 1 << 2;
    /// Underline style, 3 bits (see [`UnderlineStyle`]).
    pub const UNDERLINE_MASK: u16 = 0b111 << 3;
    const UNDERLINE_SHIFT: u16 = 3;
    /// SGR 5 and 6.
    pub const BLINK: u16 = 1 << 6;
    /// SGR 7.
    pub const INVERSE: u16 = 1 << 7;
    /// SGR 8.
    pub const HIDDEN: u16 = 1 << 8;
    /// SGR 9.
    pub const STRIKE: u16 = 1 << 9;
    /// SGR 53.
    pub const OVERLINE: u16 = 1 << 10;
    /// The first cell of a wide character; the next cell is its spacer.
    pub const WIDE: u16 = 1 << 11;
    /// The second cell of a wide character.
    pub const WIDE_SPACER: u16 = 1 << 12;
    /// The empty last cell of a row that a wide character left when it did
    /// not fit and wrapped to the next row: layout, not text (reflow drops
    /// it, copy skips it).
    pub const WRAP_PAD: u16 = 1 << 13;

    /// The flags that SGR sets (everything except the layout bits).
    pub const SGR_MASK: u16 = !(Self::WIDE | Self::WIDE_SPACER | Self::WRAP_PAD);

    /// True if all bits of `flag` are set.
    #[inline]
    pub const fn has(self, flag: u16) -> bool {
        self.0 & flag == flag
    }

    /// Sets or clears `flag`.
    #[inline]
    pub fn set(&mut self, flag: u16, on: bool) {
        if on {
            self.0 |= flag;
        } else {
            self.0 &= !flag;
        }
    }

    /// The underline style.
    pub const fn underline(self) -> UnderlineStyle {
        match (self.0 & Self::UNDERLINE_MASK) >> Self::UNDERLINE_SHIFT {
            0 => UnderlineStyle::None,
            1 => UnderlineStyle::Single,
            2 => UnderlineStyle::Double,
            3 => UnderlineStyle::Curly,
            4 => UnderlineStyle::Dotted,
            _ => UnderlineStyle::Dashed,
        }
    }

    /// Sets the underline style.
    pub fn set_underline(&mut self, u: UnderlineStyle) {
        self.0 = (self.0 & !Self::UNDERLINE_MASK) | ((u as u16) << Self::UNDERLINE_SHIFT);
    }
}

impl core::fmt::Debug for Attrs {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Attrs({:#06x})", self.0)
    }
}

/// The content of a cell: nothing, a code point, or a handle to a
/// multi-code-point grapheme cluster stored in the row.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CellChar(u32);

const CLUSTER_BIT: u32 = 1 << 31;

impl CellChar {
    /// A cell that was never written or was erased (renders as a space).
    pub const EMPTY: CellChar = CellChar(0);

    /// A single code point.
    #[inline]
    pub const fn from_char(c: char) -> CellChar {
        CellChar(c as u32)
    }

    pub(crate) const fn cluster(handle: u32) -> CellChar {
        CellChar(CLUSTER_BIT | handle)
    }

    /// True if the cell is empty.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The code point, if the cell holds exactly one.
    #[inline]
    pub fn as_char(self) -> Option<char> {
        if self.0 == 0 || self.0 & CLUSTER_BIT != 0 { None } else { char::from_u32(self.0) }
    }

    /// The cluster handle, if the cell holds a multi-code-point cluster.
    pub(crate) const fn cluster_handle(self) -> Option<u32> {
        if self.0 & CLUSTER_BIT != 0 { Some(self.0 & !CLUSTER_BIT) } else { None }
    }
}

impl core::fmt::Debug for CellChar {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match (self.as_char(), self.cluster_handle()) {
            (Some(c), _) => write!(f, "{c:?}"),
            (_, Some(h)) => write!(f, "cluster#{h}"),
            _ => write!(f, "empty"),
        }
    }
}

/// One grid cell. 16 bytes.
///
/// Aligned to 16 so that copying or clearing a cell is a single 128-bit store
/// (clearing rows was a quarter of the time of `cat` before this).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(C, align(16))]
pub struct Cell {
    /// The content.
    pub ch: CellChar,
    /// Foreground.
    pub fg: Color,
    /// Background.
    pub bg: Color,
    /// Attributes.
    pub attrs: Attrs,
    /// Index + 1 into the row's side table of [`CellExtra`](crate::CellExtra)
    /// (underline color, hyperlink); 0 = none.
    pub extra: u16,
}

const _: () = assert!(core::mem::size_of::<Cell>() == 16);

impl Cell {
    /// An empty cell with default colors and attributes.
    pub const DEFAULT: Cell =
        Cell { ch: CellChar::EMPTY, fg: Color::DEFAULT, bg: Color::DEFAULT, attrs: Attrs(0), extra: 0 };

    /// An empty cell with background `bg` (what erase leaves behind).
    #[inline]
    pub const fn blank(bg: Color) -> Cell {
        Cell { ch: CellChar::EMPTY, fg: Color::DEFAULT, bg, attrs: Attrs(0), extra: 0 }
    }

    /// True for the first cell of a wide character.
    #[inline]
    pub const fn is_wide(&self) -> bool {
        self.attrs.has(Attrs::WIDE)
    }

    /// True for the second cell of a wide character.
    #[inline]
    pub const fn is_spacer(&self) -> bool {
        self.attrs.has(Attrs::WIDE_SPACER)
    }
}
