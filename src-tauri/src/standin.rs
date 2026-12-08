//! A stand-in memory stick and a folder of things to drop on it, for trying the app without a
//! PSP. Every file is made up (testkit.rs). To make them:
//!
//!   PSP_MANAGER_STAND_IN=C:\somewhere cargo test stand_in -- --ignored
//!
//! writes `stick` and `downloads` into that folder; then `PSP-Manager.exe --stick
//! C:\somewhere\stick` shows it. tools/e2e.mjs does both and checks the app against them.

use std::path::PathBuf;

use crate::testkit::{cso, iso, pbp, picture, put, sfo, zip, zso};

fn icon(hue: u8) -> Vec<u8> {
    picture(144, 80, [hue, 200 - hue / 2, 255 - hue], [hue / 3, 40, 90])
}

fn game(title: &str, id: &str, hue: u8) -> Vec<u8> {
    // Padded, so the images are not all the same size.
    let mut image = iso(Some((&sfo(&[("TITLE", title), ("DISC_ID", id), ("CATEGORY", "UG")], &[]), Some(&icon(hue)))), false);
    image.resize(image.len() + hue as usize * 4096, 0);
    image
}

#[test]
#[ignore = "makes files for trying the app: run it by name, with PSP_MANAGER_STAND_IN set"]
fn stand_in() {
    let base = PathBuf::from(std::env::var_os("PSP_MANAGER_STAND_IN").expect("PSP_MANAGER_STAND_IN names the folder to make them in"));
    let (stick, downloads) = (base.join("stick"), base.join("downloads"));
    assert!(!stick.exists() && !downloads.exists(), "{} already has a stand-in; choose an empty folder", base.display());

    // The memory stick.
    put(&stick, "ISO/Lumen Drift (USA).iso", &game("Lumen Drift", "ULUS10041", 40));
    put(&stick, "ISO/Amber Quest.cso", &cso(&game("Amber Quest", "ULES01432", 120)));
    put(&stick, "ISO/Tidal Echo.zso", &zso(&game("Tidal Echo", "NPJH50465", 200)));
    put(&stick, "ISO/VIDEO/Harbour Lights.iso", &iso(None, true));
    put(&stick, "PSP/GAME/SLUS00594/EBOOT.PBP", &pbp(&sfo(&[("TITLE", "Starfall Tactics"), ("CATEGORY", "ME"), ("DISC_ID", "SLUS00594")], &[]), Some(&icon(80))));
    put(&stick, "PSP/GAME/PocketPaint/EBOOT.PBP", &pbp(&sfo(&[("TITLE", "Pocket Paint"), ("CATEGORY", "MG")], &[]), Some(&icon(160))));
    put(&stick, "PSP/GAME/PocketPaint/brushes.dat", &[7u8; 5000]);
    put(&stick, "PSP/GAME/FileShelf/EBOOT.PBP", &pbp(&sfo(&[("TITLE", "File Shelf"), ("CATEGORY", "MG")], &[]), None));
    let save = sfo(&[("TITLE", "Lumen Drift"), ("SAVEDATA_TITLE", "Career 12%"), ("CATEGORY", "MS")], &[]);
    put(&stick, "PSP/SAVEDATA/ULUS10041DATA00/PARAM.SFO", &save);
    put(&stick, "PSP/SAVEDATA/ULUS10041DATA00/ICON0.PNG", &icon(40));
    put(&stick, "PSP/SAVEDATA/ULUS10041DATA00/DATA.BIN", b"the old save");
    put(&stick, "PSP/SAVEDATA/ARK_01234/ARK.BIN", &[1u8; 2000]);
    put(&stick, "SEPLUGINS/PLUGINS.TXT", b"game, ms0:/SEPLUGINS/turbo_fire.prx, on\r\nalways, ms0:/SEPLUGINS/screenshot.prx, on\r\nvsh, ms0:/SEPLUGINS/battery_clock.prx, off\r\ngame, ms0:/SEPLUGINS/gone.prx, off\r\n");
    for plugin in ["turbo_fire.prx", "screenshot.prx", "battery_clock.prx", "categories.prx"] {
        put(&stick, &format!("SEPLUGINS/{plugin}"), &[2u8; 3000]);
    }
    put(&stick, "MUSIC/Summer Mix/01 Open Road.mp3", &[3u8; 40_000]);
    put(&stick, "MUSIC/Summer Mix/02 Glass Tide.mp3", &[3u8; 52_000]);
    put(&stick, "PICTURE/Snapshot 001.png", &picture(480, 272, [90, 160, 250], [250, 190, 120]));
    put(&stick, "PICTURE/Trip/Harbour.png", &picture(480, 272, [240, 120, 160], [60, 40, 110]));
    put(&stick, "VIDEO/Concert Clip.mp4", &[4u8; 90_000]);
    put(&stick, "PSP/THEME/Midnight.ptf", &[5u8; 9000]);
    std::fs::create_dir_all(stick.join("PSP/COMMON")).unwrap();

    // Things to drop on it.
    std::fs::create_dir_all(&downloads).unwrap();
    zip(
        &downloads.join("Neon Courier (Europe).zip"),
        &[("Neon Courier (Europe).iso", &game("Neon Courier", "ULES01210", 230)), ("readme.txt", b"about this game"), ("cover.jpg", b"a cover")],
    );
    let newer = sfo(&[("TITLE", "Lumen Drift"), ("SAVEDATA_TITLE", "Career 64%"), ("CATEGORY", "MS")], &[]);
    put(&downloads, "ULUS10041DATA00/PARAM.SFO", &newer);
    put(&downloads, "ULUS10041DATA00/ICON0.PNG", &icon(40));
    put(&downloads, "ULUS10041DATA00/DATA.BIN", b"the new save");
    put(&downloads, "rapid_reload.prx", &[6u8; 2500]);
    put(&downloads, "Road Songs/01 Dust.mp3", &[8u8; 30_000]);
    put(&downloads, "Road Songs/02 Miles.mp3", &[8u8; 31_000]);
    put(&downloads, "Road Songs/cover.jpg", b"a cover");
    put(&downloads, "notes.docx", b"not for a PSP");
    zip(
        &downloads.join("Night Mode 1.2.zip"),
        &[
            ("Night Mode/seplugins/night_mode.prx", &[9u8; 4000]),
            ("Night Mode/seplugins/game.txt", b"ms0:/seplugins/night_mode.prx 1\r\n"),
            ("Night Mode/readme.txt", b"copy to seplugins"),
        ],
    );
    put(&downloads, "BeatBox/EBOOT.PBP", &pbp(&sfo(&[("TITLE", "Beat Box"), ("CATEGORY", "MG")], &[]), Some(&icon(100))));
    put(&downloads, "BeatBox/sounds/kick.wav", &[10u8; 12_000]);
    put(&downloads, "Old Game.rar", b"Rar!\x1a\x07\x00");
}
