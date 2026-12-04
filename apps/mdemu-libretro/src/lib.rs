//! mdemu as a libretro core: forge's adapter over the core that mdemu's app plays, cartridges
//! read whole and discs opened as the app opens them. Nothing here is mdemu's own.

forge_libretro::export!(mdemu::CORE);
