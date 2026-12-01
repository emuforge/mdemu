//! Drawing a line: planes, the window and how they are put together.

use crate::vdp;
use crate::vdp::colors::{ColorModifier, ColorTables};
use crate::vdp::registers::{
    DebugRegister, HorizontalDisplaySize, InterlacingMode, Plane, Registers, ScrollSize,
    VerticalDisplaySize, VerticalScrollMode,
};
use crate::vdp::{TilePixel, TimingModeExt, Vdp, Vram, Vsram, colors};
use crate::video::{Color, TimingMode};
use md_bits::GetBit;
use std::array;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BgPlane {
    A,
    B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RasterLine {
    pub line: u16,
    pub in_v_border: bool,
}

impl RasterLine {
    pub fn from_scanline(
        scanline: u16,
        registers: &Registers,
        timing_mode: TimingMode,
        interlaced: bool,
        interlaced_odd: bool,
    ) -> Self {
        let v_display_size = registers.vertical_display_size;
        let active_scanlines = v_display_size.active_scanlines();
        let scanlines_per_frame = timing_mode.scanlines_per_frame(interlaced, interlaced_odd);
        let top_border = v_display_size.top_border(timing_mode);

        if scanline < active_scanlines {
            // Active display
            Self { line: scanline, in_v_border: false }
        } else if scanline >= scanlines_per_frame - top_border {
            // Top border; bottom line is raster line 511
            let line = 512 - (scanlines_per_frame - scanline);
            Self { line, in_v_border: true }
        } else {
            // Bottom border and VBlank
            Self { line: scanline, in_v_border: true }
        }
    }

    pub fn to_interlaced_even(self) -> Self {
        Self { line: (2 * self.line) & 0x1FF, in_v_border: self.in_v_border }
    }

    pub fn to_interlaced_odd(self) -> Self {
        Self { line: (2 * self.line + 1) & 0x1FF, in_v_border: self.in_v_border }
    }

    pub fn to_frame_buffer_row(self) -> Option<u32> {
        // The border is not drawn, so the row is the line
        (!self.in_v_border).then_some(self.line.into())
    }

    pub fn previous_line(self, v_display_size: VerticalDisplaySize) -> Self {
        if self.line == 0 {
            Self { line: 511, in_v_border: true }
        } else {
            let line = self.line - 1;
            Self { line, in_v_border: line >= v_display_size.active_scanlines() }
        }
    }
}

impl Vdp {
    pub(super) fn render_scanline(&mut self, scanline: u16, starting_pixel: u16) {
        if starting_pixel
            >= self.latched_registers.horizontal_display_size.active_display_pixels() - 16
        {
            // Don't re-render for mid-scanline writes that occur very near the end of active display;
            // this can cause visual glitches due to some underlying issues in how timing is handled
            // between the 68000 and VDP
            return;
        }

        let raster_line = RasterLine::from_scanline(
            scanline,
            &self.latched_registers,
            self.timing_mode,
            self.state.interlaced_frame,
            self.state.interlaced_odd,
        );
        let frame_buffer_row = raster_line.to_frame_buffer_row();

        // TODO interlacing mode should be latched at start of VBlank
        match self.latched_registers.interlacing_mode {
            InterlacingMode::Progressive => {
                self.do_render_scanline(
                    scanline,
                    raster_line,
                    starting_pixel,
                    frame_buffer_row,
                    false,
                );
            }
            InterlacingMode::Interlaced => {
                let odd_frame = self.state.interlaced_odd();
                let frame_buffer_row = frame_buffer_row.map(|row| 2 * row + u32::from(odd_frame));

                self.do_render_scanline(
                    scanline,
                    raster_line,
                    starting_pixel,
                    frame_buffer_row,
                    false,
                );

                if let Some(frame_buffer_row) = frame_buffer_row {
                    self.copy_frame_buffer_row(frame_buffer_row, frame_buffer_row ^ 1);
                }
            }
            InterlacingMode::InterlacedDouble => {
                self.do_render_scanline(
                    scanline,
                    raster_line.to_interlaced_even(),
                    starting_pixel,
                    frame_buffer_row.map(|row| 2 * row),
                    false,
                );
                self.do_render_scanline(
                    scanline,
                    raster_line.to_interlaced_odd(),
                    starting_pixel,
                    frame_buffer_row.map(|row| 2 * row + 1),
                    true,
                );
            }
        }

        if starting_pixel == 0 {
            self.apply_cram_dots_previous_line(raster_line);
        }
    }

    fn do_render_scanline(
        &mut self,
        scanline: u16,
        raster_line: RasterLine,
        starting_pixel: u16,
        frame_buffer_row: Option<u32>,
        interlaced_odd_line: bool,
    ) {
        if !self.registers.display_enabled {
            let Some(frame_buffer_row) = frame_buffer_row else { return };

            let bg_color = self.backdrop_color();
            self.fill_frame_buffer_row(frame_buffer_row, starting_pixel, bg_color);

            // Clear sprite pixel buffer in case display is enabled during active display
            if interlaced_odd_line {
                self.interlaced_sprite_buffers.pixels.fill(TilePixel::default());
            } else {
                self.sprite_buffers.pixels.fill(TilePixel::default());
            }

            return;
        }

        // Only perform sprite pixel and/or right border rendering if rendering from the start of the line
        if starting_pixel == 0 {
            // Sprite pixel rendering + tile fetching is not performed inside the non-forgotten vertical border except
            // on the line immediately following the end of active display
            if !raster_line.in_v_border
                || self.state.v_border_forgotten
                || raster_line.line
                    == self.latched_registers.vertical_display_size.active_scanlines()
            {
                self.render_sprite_pixels(raster_line, interlaced_odd_line);
            }
        }

        let Some(frame_buffer_row) = frame_buffer_row else { return };

        if raster_line.in_v_border && !self.state.v_border_forgotten && raster_line.line != 511 {
            self.render_vertical_border_line(scanline, frame_buffer_row, starting_pixel);
            return;
        }

        let active_display_pixels =
            self.latched_registers.horizontal_display_size.active_display_pixels();
        let (fb_start_col, fb_end_col) = (starting_pixel as i16, active_display_pixels as i16);

        self.render_bgs_to_buffer(raster_line.line, fb_start_col, fb_end_col);
        self.render_window_to_buffer(raster_line.line, fb_start_col, fb_end_col);

        self.merge_layers(
            raster_line,
            frame_buffer_row,
            fb_start_col as u32,
            fb_end_col as u32,
            interlaced_odd_line,
        );
    }

    fn fill_frame_buffer_row(&mut self, row: u32, starting_pixel: u16, color: u16) {
        let screen_width = self.screen_width();

        for pixel in u32::from(starting_pixel)..screen_width {
            set_in_frame_buffer(
                &mut self.frame_buffer,
                row,
                pixel,
                color,
                ColorModifier::None,
                screen_width,
                self.color_tables,
            );
        }
    }

    fn copy_frame_buffer_row(&mut self, from_row: u32, to_row: u32) {
        debug_assert_ne!(from_row, to_row);

        let screen_width = self.screen_width();
        let from_addr = (from_row * screen_width) as usize;
        let to_addr = (to_row * screen_width) as usize;

        if to_addr > from_addr {
            let (a, b) = self.frame_buffer.split_at_mut(to_addr);
            b[..screen_width as usize]
                .copy_from_slice(&a[from_addr..from_addr + screen_width as usize]);
        } else {
            let (a, b) = self.frame_buffer.split_at_mut(from_addr);
            a[to_addr..to_addr + screen_width as usize]
                .copy_from_slice(&b[..screen_width as usize]);
        }
    }

    #[allow(clippy::identity_op)]
    fn render_bgs_to_buffer(&mut self, raster_line: u16, fb_start_col: i16, fb_end_col: i16) {
        let cell_height_shift = self.latched_registers.interlacing_mode.cell_height_shift();
        let v_scroll_size = self.latched_registers.vertical_scroll_size;
        let h_scroll_size = self.latched_registers.horizontal_scroll_size;

        let (h_scroll_size_pixels, v_scroll_size_pixels) = match (h_scroll_size, v_scroll_size) {
            // An invalid H scroll size always produces 32x1 scroll planes
            (ScrollSize::Invalid, _) => (32 * 8, 1 * 8),
            // An invalid V scroll size with valid H scroll size functions as a size of 32
            (_, ScrollSize::Invalid) => (h_scroll_size.to_pixels(), 32 * 8),
            _ => (h_scroll_size.to_pixels(), v_scroll_size.to_pixels()),
        };
        let h_scroll_size_cells = h_scroll_size_pixels / 8;

        let scroll_line_bit_mask = match self.latched_registers.interlacing_mode {
            InterlacingMode::Progressive | InterlacingMode::Interlaced => v_scroll_size_pixels - 1,
            InterlacingMode::InterlacedDouble => (v_scroll_size_pixels << 1) - 1,
        };

        let (h_scroll_a, h_scroll_b) = self.latched_h_scroll;

        let active_display_pixels =
            self.latched_registers.horizontal_display_size.active_display_pixels();
        let active_display_cells = active_display_pixels / 8;

        for plane in [BgPlane::A, BgPlane::B] {
            let (pixel_buffer, nametable_base_addr, h_scroll) = match plane {
                BgPlane::A => (
                    &mut self.bg_buffers.plane_a_pixels,
                    self.latched_registers.scroll_a_base_nt_addr,
                    h_scroll_a,
                ),
                BgPlane::B => (
                    &mut self.bg_buffers.plane_b_pixels,
                    self.latched_registers.scroll_b_base_nt_addr,
                    h_scroll_b,
                ),
            };

            // The VDP renders in columns of 16 pixels
            // If H scroll is not a multiple of 16, consider the remainder "fine H scroll"
            let coarse_h_scroll = h_scroll & !15;
            let fine_h_scroll = (h_scroll & 15) as i16;

            // The VDP always renders one column partially or fully to the left of active display,
            // column -1.
            // If fine H scrolling is used, the leftmost 1 to 15 pixels in active display come from
            // this column
            let start_h_column = if fine_h_scroll != 0 { -1 } else { 0 };
            let end_h_column = (active_display_cells / 2) as i16;

            for h_column in start_h_column..end_h_column {
                let v_scroll = read_v_scroll(
                    &self.vsram,
                    plane,
                    h_column,
                    &self.latched_registers,
                    self.latched_full_screen_v_scroll,
                );

                let scrolled_scanline = raster_line.wrapping_add(v_scroll) & scroll_line_bit_mask;
                let scrolled_v_cell = scrolled_scanline >> cell_height_shift;

                let column_scrolled_pixel = ((16 * h_column) as u16).wrapping_sub(coarse_h_scroll);
                let column_scrolled_h_cell = column_scrolled_pixel / 8;

                // Each 16-pixel column consists of two 8-pixel cells
                for h_cell_offset in 0..2 {
                    let cell_fb_col = 16 * h_column + 8 * h_cell_offset + fine_h_scroll;
                    if cell_fb_col + 8 <= fb_start_col || cell_fb_col >= fb_end_col {
                        continue;
                    }

                    let scrolled_h_cell = column_scrolled_h_cell.wrapping_add(h_cell_offset as u16)
                        & (h_scroll_size_cells - 1);

                    let nametable_word = read_name_table_word(
                        &self.vram,
                        nametable_base_addr,
                        h_scroll_size.into(),
                        scrolled_v_cell,
                        scrolled_h_cell,
                    );

                    if plane == BgPlane::B {
                        self.state.last_scroll_b_palettes[0] = self.state.last_scroll_b_palettes[1];
                        self.state.last_scroll_b_palettes[1] = nametable_word.palette;
                    }

                    let colors = read_pattern_generator_row(
                        &self.vram,
                        PatternGeneratorRowArgs {
                            vertical_flip: nametable_word.vertical_flip,
                            horizontal_flip: nametable_word.horizontal_flip,
                            pattern_generator: nametable_word.pattern_generator,
                            row: scrolled_scanline,
                            cell_height_shift,
                        },
                    );

                    draw_cell(
                        pixel_buffer,
                        cell_fb_col,
                        fb_start_col..fb_end_col,
                        colors.map(|color| TilePixel {
                            color,
                            palette: nametable_word.palette,
                            priority: nametable_word.priority,
                        }),
                    );
                }
            }
        }
    }

    fn render_window_to_buffer(&mut self, raster_line: u16, fb_start_col: i16, fb_end_col: i16) {
        let active_display_pixels =
            self.latched_registers.horizontal_display_size.active_display_pixels();
        let (window_start, window_end) = if self.latched_registers.is_line_in_v_window(raster_line)
        {
            (0, active_display_pixels)
        } else {
            self.latched_registers.window_h_range(active_display_pixels)
        };

        if window_start >= window_end {
            // Window is empty on this line
            return;
        }

        let window_start_cell = window_start / 8;
        let window_end_cell = window_end / 8;
        for h_cell in window_start_cell..window_end_cell {
            let pixel = 8 * h_cell;
            let cell_fb_col = pixel as i16;
            if cell_fb_col + 8 <= fb_start_col || cell_fb_col >= fb_end_col {
                continue;
            }

            let cell_height_shift = self.latched_registers.interlacing_mode.cell_height_shift();
            let v_cell = raster_line >> cell_height_shift;

            let nametable_word = read_name_table_word(
                &self.vram,
                self.latched_registers.masked_window_nametable_addr(),
                self.latched_registers.horizontal_display_size.window_width_cells(),
                v_cell,
                h_cell,
            );

            let colors = read_pattern_generator_row(
                &self.vram,
                PatternGeneratorRowArgs {
                    vertical_flip: nametable_word.vertical_flip,
                    horizontal_flip: nametable_word.horizontal_flip,
                    pattern_generator: nametable_word.pattern_generator,
                    row: raster_line,
                    cell_height_shift,
                },
            );

            // Window replaces Plane A when enabled
            draw_cell(
                &mut self.bg_buffers.plane_a_pixels,
                cell_fb_col,
                fb_start_col..fb_end_col,
                colors.map(|color| TilePixel {
                    color,
                    palette: nametable_word.palette,
                    priority: nametable_word.priority,
                }),
            );
        }
    }

    fn merge_layers(
        &mut self,
        raster_line: RasterLine,
        frame_buffer_row: u32,
        fb_start_col: u32,
        fb_end_col: u32,
        interlaced_odd_line: bool,
    ) {
        let sprite_buffers = if interlaced_odd_line {
            &self.interlaced_sprite_buffers
        } else {
            &self.sprite_buffers
        };

        let bg_cram_idx = self.backdrop_cram_idx();

        if !self.debug_register.display_disabled
            && self.debug_register.forced_plane == Plane::Background
            && (!raster_line.in_v_border || self.state.v_border_forgotten)
        {
            let shadow_highlight = self.latched_registers.shadow_highlight_flag;
            let mut line_colors = [Color::default(); 256];
            let modifiers = [ColorModifier::None, ColorModifier::Shadow, ColorModifier::Highlight];
            let modifiers = &modifiers[..if shadow_highlight { 3 } else { 1 }];
            for (part, &modifier) in line_colors.as_chunks_mut::<64>().0.iter_mut().zip(modifiers) {
                for (i, out) in part.iter_mut().enumerate() {
                    let color = colors::lookup(&self.cram, i as u8);
                    *out = to_rgba(color, modifier, self.color_tables);
                }
            }
            let columns = fb_start_col as usize..fb_end_col as usize;
            let row = (frame_buffer_row * self.screen_width()) as usize;
            let out = &mut self.frame_buffer[row + columns.start..row + columns.end];
            let layers = [
                &sprite_buffers.pixels[columns.clone()],
                &self.bg_buffers.plane_a_pixels[columns.clone()],
                &self.bg_buffers.plane_b_pixels[columns],
            ];
            if shadow_highlight {
                merge::<true>(out, layers, bg_cram_idx, &line_colors);
            } else {
                merge::<false>(out, layers, bg_cram_idx, &line_colors);
            }
            return;
        }

        let screen_width = self.screen_width();
        let active_display_pixels =
            self.latched_registers.horizontal_display_size.active_display_pixels();

        for frame_buffer_col in fb_start_col..fb_end_col {
            let pixel = frame_buffer_col as i16;

            let sprite_pixel =
                sprite_buffers.pixels.get(pixel as usize).copied().unwrap_or(TilePixel::default());

            let scroll_a_pixel = self.bg_buffers.plane_a_pixels[frame_buffer_col as usize];
            let scroll_b_pixel = self.bg_buffers.plane_b_pixels[frame_buffer_col as usize];

            let pixel_color_args = PixelColorArgs {
                sprite_pixel,
                scroll_a_pixel,
                scroll_b_pixel,
                bg_cram_idx,
                in_h_border: !(0..active_display_pixels as i16).contains(&pixel),
                in_v_border: raster_line.in_v_border && !self.state.v_border_forgotten,
            };
            let (pixel_cram_idx, color_modifier) = if self.latched_registers.shadow_highlight_flag {
                determine_pixel_color::<true>(self.debug_register, pixel_color_args)
            } else {
                determine_pixel_color::<false>(self.debug_register, pixel_color_args)
            };

            let pixel_color = colors::lookup(&self.cram, pixel_cram_idx);

            set_in_frame_buffer(
                &mut self.frame_buffer,
                frame_buffer_row,
                frame_buffer_col,
                pixel_color,
                color_modifier,
                screen_width,
                self.color_tables,
            );
        }
    }

    fn render_vertical_border_line(
        &mut self,
        scanline: u16,
        frame_buffer_row: u32,
        starting_pixel: u16,
    ) {
        match self.debug_register.forced_plane {
            Plane::Background => {
                // Fill with the background color
                let bg_color = self.backdrop_color();
                self.fill_frame_buffer_row(frame_buffer_row, starting_pixel, bg_color);
            }
            Plane::Sprite => {
                // Fill with color 0
                self.fill_frame_buffer_row(
                    frame_buffer_row,
                    starting_pixel,
                    colors::lookup(&self.cram, 0),
                );
            }
            Plane::ScrollA | Plane::ScrollB => {
                // What happens here is quite strange. In actual hardware, the VRAM chip continues cycling through the
                // 256 bytes in the same VRAM row as the last byte accessed during rendering, which happens to be the
                // 4th sprite tile fetched for the line immediately after active display. The VDP interprets those
                // bytes as pixels and displays them using the last palettes that were used during rendering.
                //
                // A "row" in VRAM consists of 64 4-byte groups that are each separated by 1KB due to how VRAM addresses
                // map to physical addresses in the VRAM chip. See:
                // https://gendev.spritesmind.net/forum/viewtopic.php?p=17583#17583
                let h_display_size = self.registers.horizontal_display_size;
                let screen_width = self.screen_width();

                let (start_pixel, end_pixel) = {
                    let left_border = h_display_size.left_border();
                    let active_display_pixels = h_display_size.active_display_pixels();
                    (left_border, left_border + active_display_pixels)
                };

                // +2 here is needed to properly align with the horizontal borders in Overdrive 2
                // The number of 4-byte groups is equal to half the number of pixel clocks per line, 171 in H32 mode
                // and 210 in H40 mode
                let group_offset = (scanline + 2
                    - self.registers.vertical_display_size.active_scanlines())
                .wrapping_mul(h_display_size.pixels_including_hblank() / 2);

                let base_addr = self.sprite_buffers.last_tile_addresses[3];

                let mut current_addr = base_addr.wrapping_add(group_offset.wrapping_mul(1024));
                let mut odd_group = false;
                let mut current_group = [0; 4];

                for pixel in 0..end_pixel {
                    // +3 here is needed to properly align with the horizontal borders in Overdrive 2
                    let tile_col = (pixel + 3) % 8;
                    if pixel == 0 || tile_col == 0 {
                        current_group.copy_from_slice(
                            &self.vram[current_addr as usize..(current_addr + 4) as usize],
                        );
                        if odd_group {
                            current_addr = current_addr.wrapping_add(1024);
                        } else {
                            current_addr = current_addr.wrapping_add(7 * 1024);
                        }
                        odd_group = !odd_group;
                    }

                    if pixel < start_pixel {
                        continue;
                    }

                    let palette = self.state.last_scroll_b_palettes[((pixel / 8) & 1) as usize];
                    let current_byte = current_group[(tile_col >> 1) as usize];
                    let color_id = (current_byte >> (4 - ((tile_col & 1) << 2))) & 0x0F;
                    let color = colors::resolve(&self.cram, palette, color_id);

                    let frame_buffer_col = pixel - start_pixel;
                    set_in_frame_buffer(
                        &mut self.frame_buffer,
                        frame_buffer_row,
                        frame_buffer_col.into(),
                        color,
                        ColorModifier::None,
                        screen_width,
                        self.color_tables,
                    );
                }
            }
        }
    }

    fn backdrop_cram_idx(&self) -> u8 {
        (self.registers.background_palette << 4) | self.registers.background_color_id
    }

    fn backdrop_color(&self) -> u16 {
        colors::lookup(&self.cram, self.backdrop_cram_idx())
    }
}

pub(super) fn set_in_frame_buffer(
    frame_buffer: &mut [Color; vdp::FRAME_BUFFER_LEN],
    row: u32,
    col: u32,
    color: u16,
    modifier: ColorModifier,
    screen_width: u32,
    tables: &ColorTables,
) {
    frame_buffer[(row * screen_width + col) as usize] = to_rgba(color, modifier, tables);
}

#[inline]
fn to_rgba(color: u16, modifier: ColorModifier, tables: &ColorTables) -> Color {
    let r = ((color >> 1) & 0x07) as u8;
    let g = ((color >> 5) & 0x07) as u8;
    let b = ((color >> 9) & 0x07) as u8;
    let a = (color >> 15) as u8;
    colors::gen_to_rgba(r, g, b, a, modifier, tables)
}

/// Draws the dots of a cell that are within these columns.
#[inline]
fn draw_cell(line: &mut [TilePixel], cell: i16, columns: Range<i16>, pixels: [TilePixel; 8]) {
    if cell >= columns.start && cell + 8 <= columns.end {
        line[cell as usize..][..8].copy_from_slice(&pixels);
        return;
    }
    for (column, pixel) in (cell..).zip(pixels) {
        if columns.contains(&column) {
            line[column as usize] = pixel;
        }
    }
}

fn read_v_scroll(
    vsram: &Vsram,
    plane: BgPlane,
    h_column: i16,
    registers: &Registers,
    latched_full_screen_v_scroll: (u16, u16),
) -> u16 {
    let v_scroll = match registers.vertical_scroll_mode {
        VerticalScrollMode::FullScreen => match plane {
            BgPlane::A => latched_full_screen_v_scroll.0,
            BgPlane::B => latched_full_screen_v_scroll.1,
        },
        VerticalScrollMode::TwoCell => {
            read_two_cell_v_scroll(h_column, plane, vsram, registers.horizontal_display_size)
        }
    };

    let v_scroll_mask = registers.interlacing_mode.v_scroll_mask();
    v_scroll & v_scroll_mask
}

fn read_two_cell_v_scroll(
    h_column: i16,
    plane: BgPlane,
    vsram: &Vsram,
    h_display_size: HorizontalDisplaySize,
) -> u16 {
    let active_display_columns = (h_display_size.active_display_pixels() / 16) as i16;
    if h_column < 0 {
        // Column -1 behaves weirdly.
        // In H40 mode, it uses a V scroll value of VSRAM[$4C] & VSRAM[$4E] for both backgrounds.
        // In H32 mode, it always uses a V scroll value of 0.
        // Source: http://gendev.spritesmind.net/forum/viewtopic.php?t=737&postdays=0&postorder=asc&start=30
        match h_display_size {
            HorizontalDisplaySize::ThirtyTwoCell => 0,
            HorizontalDisplaySize::FortyCell => vsram[0x4C >> 1] & vsram[0x4E >> 1],
        }
    } else if h_column < active_display_columns {
        let offset = match plane {
            BgPlane::A => 0,
            BgPlane::B => 1,
        };
        let addr = 2 * (h_column as usize) + offset;
        vsram[addr]
    } else {
        0
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct NameTableWord {
    priority: bool,
    palette: u8,
    vertical_flip: bool,
    horizontal_flip: bool,
    pattern_generator: u16,
}

fn read_name_table_word(
    vram: &Vram,
    base_addr: u16,
    name_table_width: u16,
    row: u16,
    col: u16,
) -> NameTableWord {
    // Nametable size is limited to 8KB
    // If dimensions are 64x128, 128x64, or 128x128 then addresses will wrap at the 8KB boundary
    let relative_addr = (2 * (row * name_table_width + col)) & 0x1FFF;
    let addr = base_addr.wrapping_add(relative_addr);
    let word = u16::from_be_bytes([vram[addr as usize], vram[addr.wrapping_add(1) as usize]]);

    NameTableWord {
        priority: word.bit(15),
        palette: ((word >> 13) & 0x03) as u8,
        vertical_flip: word.bit(12),
        horizontal_flip: word.bit(11),
        pattern_generator: word & 0x07FF,
    }
}

#[derive(Debug, Clone)]
pub struct PatternGeneratorRowArgs {
    pub vertical_flip: bool,
    pub horizontal_flip: bool,
    pub pattern_generator: u16,
    pub row: u16,
    pub cell_height_shift: u16,
}

#[inline]
pub fn read_pattern_generator_row(
    vram: &Vram,
    PatternGeneratorRowArgs {
        vertical_flip,
        horizontal_flip,
        pattern_generator,
        row,
        cell_height_shift,
    }: PatternGeneratorRowArgs,
) -> [u8; 8] {
    let cell_height = 1 << cell_height_shift;
    let cell_row = if vertical_flip {
        cell_height - 1 - (row & (cell_height - 1))
    } else {
        row & (cell_height - 1)
    };

    let cell_addr = (4 * cell_height).wrapping_mul(pattern_generator);
    let row_addr = (cell_addr + 4 * cell_row) as usize;
    let row = array::from_fn(|i| vram[row_addr + i]);
    row_colors(u32::from_be_bytes(row), horizontal_flip)
}

/// The colours of a row of a tile, whose first dot has the highest 4 bits.
#[inline]
fn row_colors(row: u32, horizontal_flip: bool) -> [u8; 8] {
    // Each 4 bits go to a byte of their own, all at once
    let dots = u64::from(row);
    let dots = (dots | (dots << 16)) & 0x0000_FFFF_0000_FFFF;
    let dots = (dots | (dots << 8)) & 0x00FF_00FF_00FF_00FF;
    let dots = (dots | (dots << 4)) & 0x0F0F_0F0F_0F0F_0F0F;
    if horizontal_flip { dots.to_le_bytes() } else { dots.to_be_bytes() }
}

/// How far in front a layer's dot is, in the bits from 6 up, and the number of its colour. It is 0
/// when nothing is seen of it. `layer` is 3 for sprites, 2 for plane A and 1 for plane B. All
/// those with priority are in front of all those without.
#[inline]
fn rank(pixel: &TilePixel, layer: u16) -> u16 {
    let seen = u16::from(pixel.color != 0).wrapping_neg();
    let front = layer + 3 * u16::from(pixel.priority);
    ((front << 6) | u16::from((pixel.palette << 4) | pixel.color)) & seen
}

/// The number of the colour in front, with 64 more when it is in shadow, and 128 more when it is
/// highlighted. It is the same as [`determine_pixel_color`] with nothing in the debug register, and
/// not in a border.
#[inline]
fn front<const SHADOW_HIGHLIGHT: bool>(
    sprite: &TilePixel,
    a: &TilePixel,
    b: &TilePixel,
    bg_cram_idx: u8,
) -> u8 {
    const SHADOW: u8 = 64;
    const HIGHLIGHT: u8 = 128;
    let planes = rank(a, 2).max(rank(b, 1)).max(bg_cram_idx.into());
    let sprite_rank = rank(sprite, 3);
    let top = planes.max(sprite_rank);
    let color = (top & 63) as u8;
    if !SHADOW_HIGHLIGHT {
        return color;
    }
    let shadow = if a.priority || b.priority { 0 } else { SHADOW };
    if sprite_rank <= planes {
        return color | shadow;
    }
    let plane_color = (planes & 63) as u8;
    match color {
        // These two are not seen, and change what is behind them
        0x3E if shadow == 0 => plane_color | HIGHLIGHT,
        0x3E => plane_color,
        0x3F => plane_color | SHADOW,
        _ if color & 15 == 14 || sprite.priority => color,
        _ => color | shadow,
    }
}

/// Puts the layers of a part of a line together. `colors` has the colours as they are, in shadow and
/// highlighted.
fn merge<const SHADOW_HIGHLIGHT: bool>(
    out: &mut [Color],
    [sprites, a, b]: [&[TilePixel]; 3],
    bg_cram_idx: u8,
    colors: &[Color; 256],
) {
    for (out, ((sprite, a), b)) in out.iter_mut().zip(sprites.iter().zip(a).zip(b)) {
        *out = colors[usize::from(front::<SHADOW_HIGHLIGHT>(sprite, a, b, bg_cram_idx))];
    }
}

#[derive(Debug, Clone, Copy)]
struct UnresolvedColor {
    palette: u8,
    color_id: u8,
    is_sprite: bool,
}

struct PixelColorArgs {
    sprite_pixel: TilePixel,
    scroll_a_pixel: TilePixel,
    scroll_b_pixel: TilePixel,
    bg_cram_idx: u8,
    in_h_border: bool,
    in_v_border: bool,
}

#[inline]
#[allow(clippy::unnested_or_patterns)]
fn determine_pixel_color<const SHADOW_HIGHLIGHT: bool>(
    debug_register: DebugRegister,
    PixelColorArgs {
        sprite_pixel,
        scroll_a_pixel,
        scroll_b_pixel,
        bg_cram_idx,
        in_h_border,
        in_v_border,
    }: PixelColorArgs,
) -> (u8, ColorModifier) {
    let sprite_cram_idx = (sprite_pixel.palette << 4) | sprite_pixel.color;
    let scroll_a_cram_idx = (scroll_a_pixel.palette << 4) | scroll_a_pixel.color;
    let scroll_b_cram_idx = (scroll_b_pixel.palette << 4) | scroll_b_pixel.color;

    if in_h_border || in_v_border || debug_register.display_disabled {
        let cram_idx = match debug_register.forced_plane {
            Plane::Background => bg_cram_idx,
            Plane::Sprite => {
                if in_h_border {
                    0
                } else {
                    sprite_cram_idx
                }
            }
            Plane::ScrollA => scroll_a_cram_idx,
            Plane::ScrollB => scroll_b_cram_idx,
        };
        return (cram_idx, ColorModifier::None);
    }

    let mut modifier = if SHADOW_HIGHLIGHT && !scroll_a_pixel.priority && !scroll_b_pixel.priority {
        // If shadow/highlight bit is set and all priority flags are 0, default modifier to shadow
        ColorModifier::Shadow
    } else {
        ColorModifier::None
    };

    let sprite = UnresolvedColor {
        palette: sprite_pixel.palette,
        color_id: sprite_pixel.color,
        is_sprite: true,
    };
    let scroll_a = UnresolvedColor {
        palette: scroll_a_pixel.palette,
        color_id: scroll_a_pixel.color,
        is_sprite: false,
    };
    let scroll_b = UnresolvedColor {
        palette: scroll_b_pixel.palette,
        color_id: scroll_b_pixel.color,
        is_sprite: false,
    };
    let colors = match (sprite_pixel.priority, scroll_a_pixel.priority, scroll_b_pixel.priority) {
        (false, false, false) | (true, false, false) | (true, true, false) | (true, true, true) => {
            [sprite, scroll_a, scroll_b]
        }
        (false, true, false) => [scroll_a, sprite, scroll_b],
        (false, false, true) => [scroll_b, sprite, scroll_a],
        (true, false, true) => [sprite, scroll_b, scroll_a],
        (false, true, true) => [scroll_a, scroll_b, sprite],
    };

    for UnresolvedColor { palette, color_id, is_sprite } in colors {
        if color_id == 0 {
            // Pixel is transparent
            continue;
        }

        if SHADOW_HIGHLIGHT && is_sprite && palette == 3 {
            if color_id == 14 {
                // Palette 3 + color 14 = highlight; sprite is transparent, underlying pixel is highlighted
                modifier += ColorModifier::Highlight;
                continue;
            } else if color_id == 15 {
                // Palette 3 + color 15 = shadow; sprite is transparent, underlying pixel is shadowed
                modifier = ColorModifier::Shadow;
                continue;
            }
        }

        // If debug register is used to force a plane, the 6-bit color value from that plane masks
        // the 6-bit color value of the frontmost pixel.
        // Titan Overdrive 2 uses this extensively
        let cram_idx_mask = match debug_register.forced_plane {
            Plane::Background => 0x3F,
            Plane::Sprite => sprite_cram_idx,
            Plane::ScrollA => scroll_a_cram_idx,
            Plane::ScrollB => scroll_b_cram_idx,
        };
        let cram_idx = ((palette << 4) | color_id) & cram_idx_mask;

        // Sprite color id 14 is never shadowed/highlighted, and neither is a sprite with the priority
        // bit set
        if SHADOW_HIGHLIGHT && is_sprite && (color_id == 14 || sprite_pixel.priority) {
            modifier = ColorModifier::None;
        }

        return (cram_idx, modifier);
    }

    let fallback_color = match debug_register.forced_plane {
        Plane::Background => bg_cram_idx,
        Plane::Sprite => sprite_cram_idx,
        Plane::ScrollA => scroll_a_cram_idx,
        Plane::ScrollB => scroll_b_cram_idx,
    };

    (fallback_color, modifier)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colours_of_a_row_are_those_of_each_dot() {
        let mut row = 0x0123_4567_u32;
        for _ in 0..10_000 {
            let mut each: [u8; 8] = array::from_fn(|i| (row >> (28 - 4 * i) & 15) as u8);
            assert_eq!(row_colors(row, false), each);
            each.reverse();
            assert_eq!(row_colors(row, true), each);
            row = row.wrapping_mul(0x9E37_79B1).rotate_left(7) ^ 0x8765_4321;
        }
    }

    #[test]
    fn a_cell_is_drawn_only_within_the_columns() {
        let pixels = array::from_fn(|i| TilePixel { color: i as u8 + 1, ..TilePixel::default() });
        for cell in -8..24 {
            let mut line = [TilePixel::default(); 24];
            draw_cell(&mut line, cell, 5..19, pixels);
            for (column, pixel) in (0_i16..).zip(line) {
                let inside = (5..19).contains(&column) && (cell..cell + 8).contains(&column);
                assert_eq!(i16::from(pixel.color), if inside { column - cell + 1 } else { 0 });
            }
        }
    }

    #[test]
    fn the_colour_in_front_is_the_exact_one_for_all_dots_of_all_layers() {
        let pixels: [TilePixel; 128] = array::from_fn(|i| TilePixel {
            color: i as u8 & 15,
            palette: i as u8 >> 4 & 3,
            priority: i >= 64,
        });
        let bg_cram_idx = 0x25;
        let number = |(color, modifier)| match modifier {
            ColorModifier::None => color,
            ColorModifier::Shadow => color | 64,
            ColorModifier::Highlight => color | 128,
        };
        for sprite in &pixels {
            for a in &pixels {
                for b in &pixels {
                    let args = || PixelColorArgs {
                        sprite_pixel: *sprite,
                        scroll_a_pixel: *a,
                        scroll_b_pixel: *b,
                        bg_cram_idx,
                        in_h_border: false,
                        in_v_border: false,
                    };
                    let debug = DebugRegister::new();
                    let plain = determine_pixel_color::<false>(debug, args());
                    assert!(front::<false>(sprite, a, b, bg_cram_idx) == number(plain));
                    let shaded = determine_pixel_color::<true>(debug, args());
                    assert!(
                        front::<true>(sprite, a, b, bg_cram_idx) == number(shaded),
                        "{sprite:?} {a:?} {b:?}"
                    );
                }
            }
        }
    }
}
