//! The Mega Drive / Genesis as a library.
//!
//! Every mode of the one binary (standalone, `--core`, the C API and libretro)
//! uses it through emuforge's own interface, and so do the lab and the tests.
//! The core has no window, sound device, gamepad, clock or file dialog: a mode
//! gives it input and shows what it makes. The same settings, game and input
//! give the same output on every machine.
//!
//! It is ported from jgenesis (`ATTRIBUTION.md`).
#![forbid(unsafe_code)]

mod bus;
mod cartridge;
mod console;
pub mod firmware;
mod input;
mod mega_cd;
mod memory;
mod psg;
mod s32x;
mod sound;
mod svp;
mod timing;
#[cfg(feature = "trace")]
pub mod trace;
mod vdp;
mod video;
mod waits;
mod ym2612;

pub use cartridge::cartridge_data;
#[cfg(feature = "firmware")]
pub use console::{CpuState, Stepped};
pub use console::{LoadError, MegaDrive, Region, Settings, Stopped};
pub use input::{ControllerKind, Pad};
pub use mega_cd::{Disc, DiscTrack, SECTOR};
pub use video::{Color, FrameSize, TimingMode};

/// An array that was never on the stack.
fn boxed<T: Copy + Default, const N: usize>() -> Box<[T; N]> {
    match vec![T::default(); N].into_boxed_slice().try_into() {
        Ok(array) => array,
        Err(_) => unreachable!("it was made with this length"),
    }
}
