//! Sprites: which are on a line, and their dots.

use crate::vdp::dots::{Dots, PRIORITY};
use crate::vdp::registers::{HorizontalDisplaySize, InterlacingMode};
use crate::vdp::render::{RasterLine, read_row, row_dots};
use crate::vdp::{CachedSpriteData, MAX_SPRITES_PER_FRAME, SpriteData, Vdp};

// Sprites with X = $080 display at the left edge of the screen
pub const SPRITE_H_DISPLAY_START: u16 = 0x080;

#[derive(Debug, Clone, Default)]
pub struct SpriteState {
    overflow: bool,
    collision: bool,
    dot_overflow_on_prev_line: bool,
    pixels_disabled_during_hblank: u16,
    display_enabled: bool,
    display_enabled_pixel: u16,
}

forge_state::state_struct!(SpriteState {
    overflow,
    collision,
    dot_overflow_on_prev_line,
    pixels_disabled_during_hblank,
    display_enabled,
    display_enabled_pixel
});

impl SpriteState {
    pub fn is_sane(&self) -> bool {
        self.pixels_disabled_during_hblank < 0x1000 && self.display_enabled_pixel < 0x400
    }

    pub fn overflow_flag(&self) -> bool {
        self.overflow
    }

    pub fn collision_flag(&self) -> bool {
        self.collision
    }

    pub fn clear_status_flags(&mut self) {
        self.overflow = false;
        self.collision = false;
    }

    pub fn handle_hblank_start(
        &mut self,
        h_display_size: HorizontalDisplaySize,
        display_enabled: bool,
    ) {
        self.pixels_disabled_during_hblank = 0;

        self.display_enabled = display_enabled;
        self.display_enabled_pixel = h_display_size.hblank_begin_h();
    }

    pub fn handle_display_enabled_write(
        &mut self,
        h_display_size: HorizontalDisplaySize,
        display_enabled: bool,
        pixel: u16,
    ) {
        if (h_display_size.rendering_begin_h()..h_display_size.hblank_begin_h()).contains(&pixel) {
            // Pre-HBlank write on the next scanline; ignore
            return;
        }

        if !self.display_enabled {
            self.increment_pixels_disabled(pixel, h_display_size);
        }

        self.display_enabled = display_enabled;
        self.display_enabled_pixel = pixel;
    }

    pub fn handle_line_end(&mut self, h_display_size: HorizontalDisplaySize, pixel: u16) {
        if !self.display_enabled {
            self.increment_pixels_disabled(pixel, h_display_size);
        }
    }

    fn increment_pixels_disabled(&mut self, pixel: u16, h_display_size: HorizontalDisplaySize) {
        self.pixels_disabled_during_hblank += if pixel >= self.display_enabled_pixel {
            pixel - self.display_enabled_pixel
        } else {
            pixel + h_display_size.pixels_including_hblank() - self.display_enabled_pixel
        };
    }
}

#[derive(Debug, Clone)]
pub struct SpriteBuffers {
    pub scanned_ids: Vec<u8>,
    pub sprites: Vec<SpriteData>,
    pub last_tile_addresses: Box<[u16; 40]>,
    pub pixels: Box<Dots<320>>,
}

forge_state::state_struct!(SpriteBuffers { scanned_ids, sprites, last_tile_addresses, pixels });

impl SpriteBuffers {
    pub fn new() -> Self {
        Self {
            scanned_ids: Vec::with_capacity(20),
            sprites: Vec::with_capacity(20),
            last_tile_addresses: vec![0; 40].into_boxed_slice().try_into().unwrap(),
            pixels: Box::new(Dots::new()),
        }
    }
}

impl SpriteBuffers {
    pub fn is_sane(&self) -> bool {
        self.scanned_ids.len() <= MAX_SPRITES_PER_FRAME
            && self.sprites.len() <= MAX_SPRITES_PER_FRAME
            && self.scanned_ids.iter().all(|&id| usize::from(id) < MAX_SPRITES_PER_FRAME)
            && self.sprites.iter().all(SpriteData::is_sane)
    }
}

impl Vdp {
    // Scan sprites (Phase 1 according to Overdrive 2 documentation).
    //
    // This should be called at the end of HBlank 2 scanlines before the line to be rendered, with sprite attributes latched
    // from around when HINT is generated. Actual hardware does sprite scanning in parallel with sprite pixel fetching for
    // the next scanline, but here we want to know if there were any pixels where display was disabled during HBlank.
    pub(super) fn scan_sprites(&mut self, scanline: u16) {
        let raster_line = RasterLine::from_scanline(
            scanline,
            &self.latched_registers,
            self.timing_mode,
            self.state.interlaced_frame,
            self.state.interlaced_odd,
        );

        // In the vertical border, sprite scan only occurs for the scanline immediately following
        // active display (unless the vertical border was forgotten)
        if raster_line.in_v_border
            && !self.state.v_border_forgotten
            && scanline != self.registers.vertical_display_size.active_scanlines()
        {
            return;
        }

        match self.latched_registers.interlacing_mode {
            InterlacingMode::Progressive | InterlacingMode::Interlaced => {
                self.do_sprite_scan(raster_line, false);
                self.interlaced_sprite_buffers.scanned_ids.clear();
            }
            InterlacingMode::InterlacedDouble => {
                self.do_sprite_scan(raster_line.to_interlaced_even(), false);
                self.do_sprite_scan(raster_line.to_interlaced_odd(), true);
            }
        }
    }

    fn do_sprite_scan(&mut self, raster_line: RasterLine, use_interlaced_buffers: bool) {
        let buffers = if use_interlaced_buffers {
            &mut self.interlaced_sprite_buffers
        } else {
            &mut self.sprite_buffers
        };

        buffers.scanned_ids.clear();

        let h_size = self.latched_registers.horizontal_display_size;

        // If display was disabled during part of HBlank on the scanline before the previous scanline,
        // the number of sprites scanned for the current scanline is reduced roughly by the number of
        // pixels that display was disabled for.
        // Actual hardware doesn't work exactly this way (it depends on exactly which VRAM access slots
        // display was disabled during), but this approximation works well enough for Mickey Mania's
        // 3D stages and Titan Overdrive's "your emulator suxx" screen
        let sprites_skipped: u32 = self.sprite_state.pixels_disabled_during_hblank.into();
        let max_sprites_to_scan = h_size.sprite_table_len().saturating_sub(sprites_skipped);

        let interlacing_mode = self.latched_registers.interlacing_mode;
        let sprite_scanline = (interlacing_mode.sprite_display_top() + raster_line.line)
            & interlacing_mode.sprite_display_mask();
        let cell_height = interlacing_mode.cell_height();
        let y_mask = y_position_mask(interlacing_mode);

        let max_sprites_per_line = if self.no_sprite_limit {
            h_size.sprite_table_len() as usize
        } else {
            h_size.max_sprites_per_line() as usize
        };

        // Sprite 0 is always populated
        let mut sprite_idx = 0;
        for _ in 0..max_sprites_to_scan {
            let CachedSpriteData { v_position, v_size_cells, link_data, .. } =
                self.latched_sprite_attributes[sprite_idx as usize];

            // Check if sprite falls on this scanline
            let sprite_top = v_position & y_mask;
            let sprite_bottom = sprite_top + cell_height * u16::from(v_size_cells);
            if (sprite_top..sprite_bottom).contains(&sprite_scanline) {
                // Check if sprite-per-scanline limit has been hit
                if buffers.scanned_ids.len() == max_sprites_per_line {
                    self.sprite_state.overflow = true;
                    break;
                }

                buffers.scanned_ids.push(sprite_idx as u8);
            }

            sprite_idx = link_data.into();
            if sprite_idx == 0 || sprite_idx >= h_size.sprite_table_len() {
                break;
            }
        }
    }

    // Fetch sprite attributes from VRAM (Phase 2 in the Overdrive 2 documentation), as well as re-fetch the cached Y
    // position and sprite size fields. Uses the sprite IDs that were scanned during Phase 1.
    //
    // This should be called at the start of HBlank on the scanline before the sprites are to be displayed. On actual
    // hardware, this occurs in parallel with rendering on the scanline before the sprites are to be displayed.
    pub(super) fn fetch_sprite_attributes(&mut self) {
        self.do_sprite_attribute_fetch(false);

        match self.latched_registers.interlacing_mode {
            InterlacingMode::Progressive | InterlacingMode::Interlaced => {
                self.interlaced_sprite_buffers.sprites.clear();
            }
            InterlacingMode::InterlacedDouble => {
                self.do_sprite_attribute_fetch(true);
            }
        }
    }

    fn do_sprite_attribute_fetch(&mut self, use_interlaced_buffers: bool) {
        let buffers = if use_interlaced_buffers {
            &mut self.interlaced_sprite_buffers
        } else {
            &mut self.sprite_buffers
        };

        buffers.sprites.clear();

        let sprite_table_addr = self.registers.masked_sprite_attribute_table_addr() & 0xFFFF;

        for &sprite_idx in &buffers.scanned_ids {
            let sprite_addr = sprite_table_addr.wrapping_add(8 * u32::from(sprite_idx)) as usize;
            let sprite = SpriteData::create(
                self.cached_sprite_attributes[sprite_idx as usize],
                &self.vram[sprite_addr + 4..sprite_addr + 8],
            );
            buffers.sprites.push(sprite);
        }
    }

    // Fetch and render sprite pixels into the line buffer (Phase 3 in the Overdrive 2 documentation). Uses the sprite
    // attributes that were fetched from VRAM during Phase 2.
    //
    // Similar to Phase 1, in actual hardware this occurs throughout HBlank using latched registers. Here, it should be
    // called at the end of HBlank so that we know how many pixels the display was disabled during HBlank.
    pub(super) fn render_sprite_pixels(
        &mut self,
        raster_line: RasterLine,
        use_interlaced_buffers: bool,
    ) {
        let buffers = if use_interlaced_buffers {
            &mut self.interlaced_sprite_buffers
        } else {
            &mut self.sprite_buffers
        };

        let line = &mut buffers.pixels.0;
        line.fill(0);

        let h_size = self.latched_registers.horizontal_display_size;
        let sprite_display_area =
            SPRITE_H_DISPLAY_START..SPRITE_H_DISPLAY_START + h_size.active_display_pixels();

        let interlacing_mode = self.latched_registers.interlacing_mode;
        let sprite_scanline = interlacing_mode.sprite_display_top() + raster_line.line;
        let cell_height_shift = interlacing_mode.cell_height_shift();
        let y_mask = y_position_mask(interlacing_mode);

        // Apply max sprite tile per scanline limit.
        //
        // If display was disabled during HBlank on the previous scanline, the number of sprite tiles
        // rendered is reduced roughly proportional to the number of pixels during which display was
        // disabled (1 tile fetched per slot, i.e. 2 pixels).
        // As above, this is an approximation; in actual hardware it depends on which VRAM access slots
        // were skipped because display was disabled
        let tiles_skipped = self.sprite_state.pixels_disabled_during_hblank.div_ceil(2);
        let max_sprite_tiles_per_line = if self.no_sprite_limit {
            u16::MAX
        } else {
            h_size.max_sprite_tiles_per_line().saturating_sub(tiles_skipped)
        };

        let mut tiles_fetched = 0;
        let mut dot_overflow = false;

        // Sprites with H position 0 mask all lower priority sprites on the same scanline...with
        // some quirks. There must be at least one sprite with H != 0 before the H=0 sprite, unless
        // there was a sprite pixel overflow on the previous scanline.
        let mut found_non_zero = self.sprite_state.dot_overflow_on_prev_line;

        // Whether H=0 sprite masking is active on this line
        let mut mask_sprites = false;

        'outer: for sprite in &buffers.sprites {
            if sprite.h_position == 0 && found_non_zero {
                // Sprite masking from H=0 sprite; no more sprites will display on this line
                // Masked sprite tiles are still fetched by the VDP, just not displayed
                mask_sprites = true;
            } else if sprite.h_position != 0 {
                found_non_zero = true;
            }

            let v_size_cells: u16 = sprite.v_size_cells.into();
            let h_size_cells: u16 = sprite.h_size_cells.into();

            // The lowest 5 bits of difference between sprite V position and scanline are considered, regardless of whether
            // the sprite overlaps the current scanline.
            //
            // Sprite V position is not necessarily in range of the current line because V position can change between the
            // sprite scan and tile fetching; Titan Overdrive 2's textured cube depends on handling this correctly
            let sprite_row = sprite_scanline.wrapping_sub(sprite.v_position & y_mask) & 0x1F;
            let sprite_row = if sprite.vertical_flip {
                ((v_size_cells << cell_height_shift) - 1).wrapping_sub(sprite_row) & 0x1F
            } else {
                sprite_row
            };

            for h_cell in 0..h_size_cells {
                if tiles_fetched == max_sprite_tiles_per_line {
                    // Exceeded the 40 tile / 320 pixel limit (or 32 tile / 256 pixel in H32 mode)
                    self.sprite_state.overflow = true;
                    dot_overflow = true;

                    break 'outer;
                }

                let cell_col = if sprite.horizontal_flip {
                    u16::from(sprite.h_size_cells) - 1 - h_cell
                } else {
                    h_cell
                };

                let pattern_offset = cell_col * v_size_cells + (sprite_row >> cell_height_shift);
                let pattern_generator = sprite.pattern_generator.wrapping_add(pattern_offset);
                let cell_addr = (4_u16 << cell_height_shift).wrapping_mul(pattern_generator);
                let cell_row = sprite_row & ((1 << cell_height_shift) - 1);
                let row_addr = cell_addr + 4 * cell_row;

                // Record what VRAM addresses were accessed during sprite tile fetching; this is needed for rendering the
                // borders in Titan Overdrive 2
                if (tiles_fetched as usize) < buffers.last_tile_addresses.len() {
                    buffers.last_tile_addresses[tiles_fetched as usize] = row_addr;
                }
                if tiles_fetched < max_sprite_tiles_per_line {
                    tiles_fetched += 1;
                }

                if mask_sprites {
                    // If H=0 sprite masking applies to this tile, it is fetched but not displayed
                    // Don't bother reading it from VRAM
                    continue;
                }

                let cell_left = sprite.h_position + 8 * h_cell;
                let cell_right = cell_left + 8;
                if cell_left >= sprite_display_area.end || cell_right <= sprite_display_area.start {
                    // Tile is fully offscreen; don't bother fetching the pattern generator
                    continue;
                }

                let attributes = if sprite.priority { PRIORITY } else { 0 } | (sprite.palette << 4);
                let dots =
                    row_dots(read_row(&self.vram, row_addr), sprite.horizontal_flip, attributes);

                let hit = if let Some(left) = cell_left.checked_sub(sprite_display_area.start)
                    && cell_right <= sprite_display_area.end
                {
                    draw_behind(&mut line[usize::from(left)..][..8], &dots)
                } else {
                    // Only a part of it is within the line
                    let mut hit = false;
                    for (h_position, dot) in (cell_left..).zip(dots) {
                        if sprite_display_area.contains(&h_position) {
                            let pixel = usize::from(h_position - SPRITE_H_DISPLAY_START);
                            hit |= draw_dot_behind(&mut line[pixel], dot);
                        }
                    }
                    hit
                };
                self.sprite_state.collision |= hit;
            }
        }

        self.sprite_state.dot_overflow_on_prev_line = dot_overflow;
    }
}

/// Draws a dot of a sprite where no earlier one has a colour. Transparent dots are always
/// overwritten, also by others: Overdrive 2 depends on this for the title screen effect where it
/// masks BG pixels using the palettes of transparent sprite pixels.
///
/// Returns whether both have a colour. Then two sprites collide.
#[inline]
fn draw_dot_behind(line: &mut u8, dot: u8) -> bool {
    let free = *line & 15 == 0;
    if free {
        *line = dot;
    }
    !free && dot & 15 != 0
}

/// [`draw_dot_behind`] for 8 dots at once.
#[inline]
fn draw_behind(line: &mut [u8], dots: &[u8; 8]) -> bool {
    const COLORS: u64 = 0x0F0F_0F0F_0F0F_0F0F;
    // The bit of 0x10 is set for each dot with a colour, as 1 to 15 and 15 are 16 or more
    let has_color = |dots: u64| ((dots & COLORS) + COLORS) & !COLORS;
    let Some(line) = line.first_chunk_mut::<8>() else { return false };
    let before = u64::from_ne_bytes(*line);
    let dots = u64::from_ne_bytes(*dots);
    let taken = has_color(before);
    // All bits of each byte that is taken. Nothing is carried to the next one
    let keep = (taken >> 4) * 0xFF;
    *line = ((before & keep) | (dots & !keep)).to_ne_bytes();
    taken & has_color(dots) != 0
}

pub fn y_position_mask(interlacing_mode: InterlacingMode) -> u16 {
    // V position is 9 bits in progressive mode and interlaced mode 1, and 10 bits in
    // interlaced mode 2
    match interlacing_mode {
        InterlacingMode::Progressive | InterlacingMode::Interlaced => 0x1FF,
        InterlacingMode::InterlacedDouble => 0x3FF,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vdp::tests::Random;
    use crate::vdp::{TilePixel, TimingMode};
    use std::array;

    impl Vdp {
        // The exact rule: each dot of each sprite is drawn by itself
        fn exact_sprite_pixels(
            &mut self,
            raster_line: RasterLine,
            use_interlaced_buffers: bool,
        ) -> [TilePixel; 320] {
            let buffers = if use_interlaced_buffers {
                &mut self.interlaced_sprite_buffers
            } else {
                &mut self.sprite_buffers
            };

            let mut pixels = [TilePixel::default(); 320];

            let h_size = self.latched_registers.horizontal_display_size;
            let sprite_display_area =
                SPRITE_H_DISPLAY_START..SPRITE_H_DISPLAY_START + h_size.active_display_pixels();

            let interlacing_mode = self.latched_registers.interlacing_mode;
            let sprite_scanline = interlacing_mode.sprite_display_top() + raster_line.line;
            let cell_height_shift = interlacing_mode.cell_height_shift();
            let y_mask = y_position_mask(interlacing_mode);

            // Apply max sprite tile per scanline limit.
            //
            // If display was disabled during HBlank on the previous scanline, the number of sprite tiles
            // rendered is reduced roughly proportional to the number of pixels during which display was
            // disabled (1 tile fetched per slot, i.e. 2 pixels).
            // As above, this is an approximation; in actual hardware it depends on which VRAM access slots
            // were skipped because display was disabled
            let tiles_skipped = self.sprite_state.pixels_disabled_during_hblank.div_ceil(2);
            let max_sprite_tiles_per_line =
                h_size.max_sprite_tiles_per_line().saturating_sub(tiles_skipped);

            let mut tiles_fetched = 0;
            let mut dot_overflow = false;

            // Sprites with H position 0 mask all lower priority sprites on the same scanline...with
            // some quirks. There must be at least one sprite with H != 0 before the H=0 sprite, unless
            // there was a sprite pixel overflow on the previous scanline.
            let mut found_non_zero = self.sprite_state.dot_overflow_on_prev_line;

            // Whether H=0 sprite masking is active on this line
            let mut mask_sprites = false;

            'outer: for sprite in &buffers.sprites {
                if sprite.h_position == 0 && found_non_zero {
                    // Sprite masking from H=0 sprite; no more sprites will display on this line
                    // Masked sprite tiles are still fetched by the VDP, just not displayed
                    mask_sprites = true;
                } else if sprite.h_position != 0 {
                    found_non_zero = true;
                }

                let v_size_cells: u16 = sprite.v_size_cells.into();
                let h_size_cells: u16 = sprite.h_size_cells.into();

                // The lowest 5 bits of difference between sprite V position and scanline are considered, regardless of whether
                // the sprite overlaps the current scanline.
                //
                // Sprite V position is not necessarily in range of the current line because V position can change between the
                // sprite scan and tile fetching; Titan Overdrive 2's textured cube depends on handling this correctly
                let sprite_row = sprite_scanline.wrapping_sub(sprite.v_position & y_mask) & 0x1F;
                let sprite_row = if sprite.vertical_flip {
                    ((v_size_cells << cell_height_shift) - 1).wrapping_sub(sprite_row) & 0x1F
                } else {
                    sprite_row
                };

                for h_cell in 0..h_size_cells {
                    if tiles_fetched == max_sprite_tiles_per_line {
                        // Exceeded the 40 tile / 320 pixel limit (or 32 tile / 256 pixel in H32 mode)
                        self.sprite_state.overflow = true;
                        dot_overflow = true;

                        break 'outer;
                    }

                    let cell_col = if sprite.horizontal_flip {
                        u16::from(sprite.h_size_cells) - 1 - h_cell
                    } else {
                        h_cell
                    };

                    let pattern_offset =
                        cell_col * v_size_cells + (sprite_row >> cell_height_shift);
                    let pattern_generator = sprite.pattern_generator.wrapping_add(pattern_offset);
                    let cell_addr = (4_u16 << cell_height_shift).wrapping_mul(pattern_generator);
                    let cell_row = sprite_row & ((1 << cell_height_shift) - 1);
                    let row_addr = cell_addr + 4 * cell_row;

                    // Record what VRAM addresses were accessed during sprite tile fetching; this is needed for rendering the
                    // borders in Titan Overdrive 2
                    if tiles_fetched < max_sprite_tiles_per_line {
                        buffers.last_tile_addresses[tiles_fetched as usize] = row_addr;
                        tiles_fetched += 1;
                    }

                    if mask_sprites {
                        // If H=0 sprite masking applies to this tile, it is fetched but not displayed
                        // Don't bother reading it from VRAM
                        continue;
                    }

                    let cell_left = sprite.h_position + 8 * h_cell;
                    let cell_right = cell_left + 8;
                    if cell_left >= sprite_display_area.end
                        || cell_right <= sprite_display_area.start
                    {
                        // Tile is fully offscreen; don't bother fetching the pattern generator
                        continue;
                    }

                    let mut colors: [u8; 8] = array::from_fn(|i| {
                        self.vram[usize::from(row_addr) + i / 2] >> (4 - 4 * (i & 1)) & 15
                    });
                    if sprite.horizontal_flip {
                        colors.reverse();
                    }

                    let cell_h_position = sprite.h_position + 8 * h_cell;
                    for pixel_offset in 0..8 {
                        let h_position = cell_h_position + pixel_offset;
                        if !sprite_display_area.contains(&h_position) {
                            continue;
                        }

                        let color = colors[pixel_offset as usize];

                        let pixel = h_position - SPRITE_H_DISPLAY_START;
                        if pixels[pixel as usize].color == 0 {
                            // Transparent pixels are always overwritten, even if the current pixel is also transparent
                            // Overdrive 2 depends on this for the title screen effect where it masks
                            // BG pixels using the palettes of transparent sprite pixels
                            pixels[pixel as usize] = TilePixel {
                                color,
                                palette: sprite.palette,
                                priority: sprite.priority,
                            };
                        } else {
                            // Sprite collision; two non-transparent sprite pixels in the same position
                            self.sprite_state.collision |= color != 0;
                        }
                    }
                }
            }

            self.sprite_state.dot_overflow_on_prev_line = dot_overflow;
            pixels
        }
    }

    #[test]
    fn sprites_drawn_8_dots_at_a_time_are_those_drawn_dot_by_dot() {
        let mut random = Random(3);
        let mut vdp = Vdp::new(TimingMode::Ntsc, false);
        for round in 0..20_000 {
            for _ in 0..32 {
                // Rows that are empty, full or partly transparent
                let masks = [0, u64::MAX, random.next() & random.next()];
                let dots = random.next() & masks[random.below(3) as usize];
                let place = random.below(vdp.vram.len() as u64 - 8) as usize;
                vdp.vram[place..place + 8].copy_from_slice(&dots.to_le_bytes());
            }
            let registers = &mut vdp.latched_registers;
            registers.interlacing_mode = [
                InterlacingMode::Progressive,
                InterlacingMode::Interlaced,
                InterlacingMode::InterlacedDouble,
            ][random.below(3) as usize];
            registers.horizontal_display_size =
                [HorizontalDisplaySize::ThirtyTwoCell, HorizontalDisplaySize::FortyCell]
                    [random.below(2) as usize];
            // Many at once for the limits and the mask, and few for lines without a collision
            let sprites = random.below(if round % 2 == 0 { 21 } else { 3 });
            vdp.sprite_buffers.sprites = (0..sprites)
                .map(|_| SpriteData {
                    pattern_generator: random.below(0x800) as u16,
                    v_position: random.below(0x400) as u16,
                    h_position: if random.below(20) == 0 { 0 } else { random.below(0x200) as u16 },
                    h_size_cells: 1 + random.below(4) as u8,
                    v_size_cells: 1 + random.below(4) as u8,
                    palette: random.below(4) as u8,
                    vertical_flip: random.below(2) == 0,
                    horizontal_flip: random.below(2) == 0,
                    priority: random.below(2) == 0,
                    link_data: 0,
                })
                .collect();
            let state = &mut vdp.sprite_state;
            state.clear_status_flags();
            state.dot_overflow_on_prev_line = random.below(2) == 0;
            state.pixels_disabled_during_hblank =
                if random.below(4) == 0 { random.below(100) as u16 } else { 0 };
            let line = RasterLine { line: random.below(512) as u16, in_v_border: false };

            let mut exact = vdp.clone();
            let pixels = exact.exact_sprite_pixels(line, false);
            vdp.render_sprite_pixels(line, false);

            assert_eq!(vdp.sprite_buffers.pixels.0, pixels.map(TilePixel::to_dot));
            let (buffers, exact_buffers) = (&vdp.sprite_buffers, &exact.sprite_buffers);
            assert_eq!(buffers.last_tile_addresses, exact_buffers.last_tile_addresses);
            let (state, exact_state) = (&vdp.sprite_state, &exact.sprite_state);
            assert_eq!(state.collision, exact_state.collision);
            assert_eq!(state.overflow, exact_state.overflow);
            let overflow = exact_state.dot_overflow_on_prev_line;
            assert_eq!(state.dot_overflow_on_prev_line, overflow);
        }
    }
}
