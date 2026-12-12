//! mdemu as a loadable core library: exports both libretro (`retro_*`) and emuforge C
//! (`emuforge_*`) interfaces over the core that mdemu's app plays, cartridges read whole and
//! discs opened as the app opens them.

use std::path::Path;

use forge_c::forge_app::files;
use forge_c::{Assets, Identity};
use mdemu_disc::{Disc, disc_data};

const ASSETS: Assets = Assets {
    system_id: "md",
    system_name: "Sega Mega Drive / Genesis",
    controller_svg: Some(include_str!("../../../assets/controller/mdemu-controller.svg")),
    controller_layout: Some(include_str!("../../../assets/controller/mdemu-layout.toml")),
    icon_png: Some(include_bytes!("../../../packaging/linux/mdemu.png")),
    license: "GPL-3.0-only",
    repository: "emuforge/mdemu",
    identify: Some(identify),
};

fn is_disc(path: &Path) -> bool {
    let end = path.extension().unwrap_or_default();
    ["cue", "chd"].iter().any(|kind| end.eq_ignore_ascii_case(kind))
        || forge_disc::Disc::is_in_zip(path)
}

fn identify(path: &Path) -> Result<Identity, String> {
    if is_disc(path) {
        let mut disc = Disc(forge_disc::Disc::open_start(path)?);
        let data = disc_data(&mut disc);
        let mut identity = Identity { id: files::game_id(&data), ..Identity::default() };
        let tracks = disc.0.tracks().len() * 14;
        if let Some(first) = data.get(tracks..tracks + 2048) {
            sega_header(first, &mut identity);
        }
        Ok(identity)
    } else {
        let file = files::read_game(path, mdemu::EMULATOR.files)?;
        let data = mdemu_core::cartridge_data(&file);
        let header_skip =
            if file.len() == data.len() + 512 && file[512..] == data[..] { 512 } else { 0 };
        let mut identity =
            Identity { id: files::game_id(&data), header_skip, ..Identity::default() };
        sega_header(&data, &mut identity);
        Ok(identity)
    }
}

fn sega_header(data: &[u8], identity: &mut Identity) {
    let text = |at: usize, len: usize| data.get(at..at + len).and_then(clean);
    if !data.get(0x100..0x104).is_some_and(|sega| sega.eq_ignore_ascii_case(b"SEGA")) {
        return;
    }
    identity.label = text(0x150, 48).or_else(|| text(0x120, 48));
    identity.serial = text(0x180, 14);
    identity.region = text(0x1f0, 3);
}

fn clean(bytes: &[u8]) -> Option<String> {
    let text: String = bytes
        .iter()
        .map(|&b| if (0x20..0x7f).contains(&b) { char::from(b) } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then_some(text)
}

forge_libretro::export!(mdemu::CORE);
forge_c::export!(mdemu::CORE, ASSETS);
