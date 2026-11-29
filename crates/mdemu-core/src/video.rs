//! What a picture is made of.

/// A colour. `a` is not how solid it is: it says which dots a 32X can draw behind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Color {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Not shown.
    pub a: u8,
}

forge_state::state_struct!(Color { r, g, b, a });

impl Color {
    pub(crate) const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

/// How many dots a picture has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSize {
    /// From left to right.
    pub width: u32,
    /// From top to bottom.
    pub height: u32,
}

/// How fast the console is, and how many lines it draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingMode {
    /// About 60 pictures a second, as in America and Japan.
    Ntsc,
    /// About 50, as in Europe.
    Pal,
}
