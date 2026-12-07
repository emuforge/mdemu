//! Controllers, and the ports that they are read through.
//!
//! From jgenesis's `genesis-core`, with its controllers of three and six buttons.

use md_bits::GetBit;

/// What is in a port.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ControllerKind {
    /// Nothing.
    None,
    /// A controller with A, B, C and Start.
    ThreeButtons,
    /// One with X, Y, Z and Mode too.
    #[default]
    SixButtons,
}

forge_state::state_enum!(ControllerKind { None, ThreeButtons, SixButtons });

/// The buttons that are held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(missing_docs)] // They are what the controller calls them
pub struct Pad {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub a: bool,
    pub b: bool,
    pub c: bool,
    pub x: bool,
    pub y: bool,
    pub z: bool,
    pub start: bool,
    pub mode: bool,
}

forge_state::state_struct!(Pad { up, down, left, right, a, b, c, x, y, z, start, mode });

#[derive(Debug, Clone, Copy)]
struct Pins {
    // 0 = input (from controller), 1 = output (to controller)
    directions: u8,
    // Current pin states
    pins: u8,
    // If non-zero, 68K cycles remaining until TH is pulled high due to being set as input
    cycles_until_th_high: u32,
    // Used for external interrupts; not yet implemented except as an R/W bit
    ctrl_bit_7: bool,
}

macro_rules! impl_set_input_pin {
    ($name:ident, $bit:ident) => {
        fn $name(&mut self, pin: bool) {
            if !self.directions.bit(Self::$bit) {
                self.pins = (self.pins & !(1 << Self::$bit)) | (u8::from(pin) << Self::$bit);
            }
        }
    };
}

impl Pins {
    const TH: u8 = 6;
    const TR: u8 = 5;
    const TL: u8 = 4;
    const D3: u8 = 3;
    const D2: u8 = 2;
    const D1: u8 = 1;
    const D0: u8 = 0;

    fn new() -> Self {
        // TH must be initialized to 1 or some games will freeze at boot
        Self { directions: 0, pins: 0xFF, cycles_until_th_high: 0, ctrl_bit_7: false }
    }

    fn read_ctrl(self) -> u8 {
        (self.directions & !(1 << 7)) | (u8::from(self.ctrl_bit_7) << 7)
    }

    fn write_ctrl(&mut self, value: u8, last_data_write: u8, state: &mut Controller) {
        // DATA bit 7 always reads the last DATA write, so pretend it's always an output pin
        self.directions = value | (1 << 7);
        self.ctrl_bit_7 = value.bit(7);
        self.output(last_data_write, state);

        if !self.directions.bit(Self::TH) {
            // Gamepads don't drive the TH pin, so when TH is set to input, it should get pulled
            // high after a short delay.
            // Micro Machines depends on it getting pulled high within ~70 68K CPU cycles, while
            // Trouble Shooter depends on it _not_ getting pulled high until after ~15 68K CPU cycles.
            // TODO some devices do drive TH, e.g. lightguns
            if self.cycles_until_th_high == 0 {
                self.cycles_until_th_high = 30;
            }
        } else {
            // TH is set to output
            self.cycles_until_th_high = 0;
        }
    }

    fn th(self) -> bool {
        self.pins.bit(Self::TH)
    }

    impl_set_input_pin!(input_th, TH);
    impl_set_input_pin!(input_tr, TR);
    impl_set_input_pin!(input_tl, TL);
    impl_set_input_pin!(input_d3, D3);
    impl_set_input_pin!(input_d2, D2);
    impl_set_input_pin!(input_d1, D1);
    impl_set_input_pin!(input_d0, D0);

    fn input_data_nibble(&mut self, pins: u8) {
        let low_nibble = (self.pins & self.directions) | (pins & !self.directions);
        self.pins = (self.pins & !0x0F) | (low_nibble & 0x0F);
    }

    fn output(&mut self, pins: u8, state: &mut Controller) {
        self.pins = (self.pins & !self.directions) | (pins & self.directions);
        state.update_pins(self);
    }

    fn tick(&mut self, m68k_cycles: u32, state: &mut Controller) {
        if self.cycles_until_th_high == 0 {
            return;
        }

        self.cycles_until_th_high = self.cycles_until_th_high.saturating_sub(m68k_cycles);
        if self.cycles_until_th_high == 0 {
            self.pins |= 1 << Self::TH;
            state.update_pins(self);
        }
    }
}

forge_state::state_struct!(Pins { directions, pins, cycles_until_th_high, ctrl_bit_7 });

/// A controller, and for one with six buttons, which of them it is at.
#[derive(Debug, Clone, Copy)]
struct Controller {
    kind: ControllerKind,
    pad: Pad,
    th_flip_count: u8,
    flip_reset_counter: u32,
    last_th: bool,
}

forge_state::state_struct!(Controller { kind, pad, th_flip_count, flip_reset_counter, last_th });

impl Controller {
    // Produces roughly the expected timeout value in Joystick Test Program (PD), about 1.58ms
    const FLIP_COUNTER_CYCLES: u32 = 12150;

    fn new(kind: ControllerKind) -> Self {
        Self { kind, pad: Pad::default(), th_flip_count: 0, flip_reset_counter: 0, last_th: true }
    }

    fn update_pins(&mut self, pins: &mut Pins) {
        match self.kind {
            ControllerKind::None => {
                // All 1s signals to games that nothing is connected to the controller port
                pins.input_th(true);
                pins.input_tr(true);
                pins.input_tl(true);
                pins.input_data_nibble(0b1111);
            }
            ControllerKind::ThreeButtons => self.update_three(pins),
            ControllerKind::SixButtons => self.update_six(pins),
        }
    }

    fn update_three(&self, pins: &mut Pins) {
        let pad = self.pad;
        if pins.th() {
            // B, C, and directional inputs
            pins.input_tr(!pad.c);
            pins.input_tl(!pad.b);
            pins.input_d3(!pad.right);
            pins.input_d2(!pad.left);
            pins.input_d1(!pad.down);
            pins.input_d0(!pad.up);
        } else {
            // A and start (and up/down)
            pins.input_tr(!pad.start);
            pins.input_tl(!pad.a);
            pins.input_d3(false);
            pins.input_d2(false);
            pins.input_d1(!pad.down);
            pins.input_d0(!pad.up);
        }
    }

    fn update_six(&mut self, pins: &mut Pins) {
        let pad = self.pad;

        // 6-button controller cycles through 5 different modes whenever TH flips from 0 to 1,
        // resetting after ~1.5ms have passed without such a flip
        let th = pins.th();
        if !self.last_th && th {
            self.th_flip_count = (self.th_flip_count + 1) % 5;
            self.flip_reset_counter = Self::FLIP_COUNTER_CYCLES;
        }
        self.last_th = th;

        // TR and TL are always set the same way as 3-button
        if th {
            pins.input_tr(!pad.c);
            pins.input_tl(!pad.b);
        } else {
            pins.input_tr(!pad.start);
            pins.input_tl(!pad.a);
        }

        match (self.th_flip_count, th) {
            (0..=2 | 4, true) => {
                // 3-button: B, C, and directional inputs
                pins.input_d3(!pad.right);
                pins.input_d2(!pad.left);
                pins.input_d1(!pad.down);
                pins.input_d0(!pad.up);
            }
            (0 | 1 | 4, false) => {
                // 3-button: A and Start (and up/down)
                pins.input_d3(false);
                pins.input_d2(false);
                pins.input_d1(!pad.down);
                pins.input_d0(!pad.up);
            }
            (2, false) => {
                // 6-button: A, Start, and all 0s in the lower bits
                pins.input_data_nibble(0b0000);
            }
            (3, true) => {
                // 6-button: New buttons (and B and C)
                pins.input_d3(!pad.mode);
                pins.input_d2(!pad.x);
                pins.input_d1(!pad.y);
                pins.input_d0(!pad.z);
            }
            (3, false) => {
                // 6-button: A, Start, and all 1s in the lower bits
                pins.input_data_nibble(0b1111);
            }
            _ => panic!("th_flip_count should always be <= 4, was {}", self.th_flip_count),
        }
    }

    fn tick(&mut self, m68k_cycles: u32, pins: &mut Pins) {
        if self.kind != ControllerKind::SixButtons || self.flip_reset_counter == 0 {
            return;
        }

        self.flip_reset_counter = self.flip_reset_counter.saturating_sub(m68k_cycles);
        if self.flip_reset_counter == 0 {
            self.th_flip_count = 0;
            self.update_pins(pins);
        }
    }
}

/// A port, which can have a controller. The third is for devices at the back.
#[derive(Debug, Clone, Copy)]
struct Port {
    controller: Controller,
    pins: Pins,
    last_data_write: u8,
    // Serial transfer is not emulated, but these registers are R/W when nothing is connected
    tx_data: u8,
}

forge_state::state_struct!(Port { controller, pins, last_data_write, tx_data });

impl Port {
    fn new(kind: ControllerKind) -> Self {
        let (mut controller, mut pins) = (Controller::new(kind), Pins::new());
        // As the base does, nothing is connected at first, and the third port is never read
        if kind != ControllerKind::None {
            Controller::new(ControllerKind::None).update_pins(&mut pins);
        }
        controller.update_pins(&mut pins);
        Self { controller, pins, last_data_write: 0xFF, tx_data: 0xFF }
    }
}

/// The three ports.
#[derive(Clone, Debug)]
pub struct Ports([Port; 3]);

impl forge_state::Stateful for Ports {
    fn state(&mut self, io: &mut forge_state::StateIo) {
        self.0.state(io);
        if io.loading() && self.0.iter().any(|port| port.controller.th_flip_count > 4) {
            io.fail("a controller is at buttons that it does not have");
        }
    }
}

impl Ports {
    pub fn new(kinds: [ControllerKind; 2]) -> Self {
        Self([Port::new(kinds[0]), Port::new(kinds[1]), Port::new(ControllerKind::None)])
    }

    pub fn set_kinds(&mut self, kinds: [ControllerKind; 2]) {
        for (port, kind) in self.0.iter_mut().zip(kinds) {
            if port.controller.kind != kind {
                port.controller = Controller { pad: port.controller.pad, ..Controller::new(kind) };
                port.controller.update_pins(&mut port.pins);
            }
        }
    }

    pub fn set_pads(&mut self, pads: [Pad; 2]) {
        for (port, pad) in self.0.iter_mut().zip(pads) {
            if port.controller.pad != pad {
                port.controller.pad = pad;
                port.controller.update_pins(&mut port.pins);
            }
        }
    }

    /// Reads one of the registers from $A10003 to $A1001F. The address is odd.
    pub fn read(&self, address: u32) -> u8 {
        let [one, two, back] = &self.0;
        match address & 0x1F {
            0x03 => one.pins.pins,
            0x05 => two.pins.pins,
            0x07 => back.pins.pins,
            0x09 => one.pins.read_ctrl(),
            0x0B => two.pins.read_ctrl(),
            0x0D => back.pins.read_ctrl(),
            0x0F => one.tx_data,
            0x15 => two.tx_data,
            0x1B => back.tx_data,
            // The other registers read as 0 when nothing was sent
            _ => 0,
        }
    }

    /// Writes one of them.
    pub fn write(&mut self, address: u32, value: u8) {
        let [one, two, back] = &mut self.0;
        let (port, control) = match address & 0x1F {
            0x03 => (one, false),
            0x05 => (two, false),
            0x07 => (back, false),
            0x09 => (one, true),
            0x0B => (two, true),
            0x0D => (back, true),
            0x0F => return one.tx_data = value,
            0x15 => return two.tx_data = value,
            0x1B => return back.tx_data = value,
            _ => return,
        };
        if control {
            port.pins.write_ctrl(value, port.last_data_write, &mut port.controller);
        } else {
            port.last_data_write = value;
            port.pins.output(value, &mut port.controller);
        }
    }

    #[inline]
    /// Whether time changes something.
    pub fn is_counting(&self) -> bool {
        self.0[..2].iter().any(|port| {
            port.controller.flip_reset_counter != 0 || port.pins.cycles_until_th_high != 0
        })
    }

    pub fn tick(&mut self, m68k_cycles: u32) {
        for port in &mut self.0[..2] {
            port.controller.tick(m68k_cycles, &mut port.pins);
            port.pins.tick(m68k_cycles, &mut port.controller);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a game reads as it turns TH on and off, from on.
    fn read(ports: &mut Ports, times: usize) -> Vec<u8> {
        ports.write(0x09, 0x40);
        let mut values = Vec::new();
        for n in 0..times {
            ports.write(0x03, if n % 2 == 0 { 0x40 } else { 0x00 });
            values.push(ports.read(0x03) & 0x3F);
        }
        values
    }

    #[test]
    fn three_buttons_are_read_in_two_halves() {
        let mut ports = Ports::new([ControllerKind::ThreeButtons, ControllerKind::None]);
        ports.set_pads([
            Pad { up: true, b: true, start: true, x: true, ..Pad::default() },
            Pad::default(),
        ]);
        assert_eq!(read(&mut ports, 4), [0x2E, 0x12, 0x2E, 0x12]);
    }

    #[test]
    fn six_buttons_are_found_and_read_at_the_third_and_fourth_time() {
        let mut ports = Ports::new([ControllerKind::SixButtons, ControllerKind::None]);
        ports.set_pads([Pad { x: true, mode: true, ..Pad::default() }, Pad::default()]);
        let values = read(&mut ports, 8);
        assert_eq!(values[5] & 0x0F, 0, "four zeros say that there are six");
        assert_eq!(values[6] & 0x0F, 0b0011, "Mode and X are held, and Y and Z are not");
        assert_eq!(values[7] & 0x0F, 0x0F);
        // After a while without changes, it starts again.
        ports.write(0x03, 0x40);
        ports.tick(Controller::FLIP_COUNTER_CYCLES);
        assert_eq!(read(&mut ports, 6)[5] & 0x0F, 0);
    }

    #[test]
    fn nothing_in_a_port_reads_as_no_buttons() {
        assert_eq!(read(&mut Ports::new([ControllerKind::None; 2]), 4), [0x3F; 4]);
    }
}
