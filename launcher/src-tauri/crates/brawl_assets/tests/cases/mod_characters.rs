//! A BrawlEx mod's character portraits and names from its card (AlephZeroChill's cases of PR #92, and the port's own).

use std::collections::HashMap;

use ppo_brawl_assets::formats::brres::{build_brres, build_tex0};
use ppo_brawl_assets::formats::gx::gx_format;
use ppo_brawl_assets::mod_characters::{extract_mod_characters, ModCharacters};
use ppo_brawl_assets::png::decode_png;
use ppo_brawl_assets::sources::SdSource;

use crate::common::{path_text, write_under, TempDir};

fn cosmetic(id: u8, name: &str) -> Vec<u8> {
    let mut b = vec![0; 0x40];
    b[..4].copy_from_slice(b"COSC");
    b[0x10] = id;
    b[0x20..0x20 + name.len()].copy_from_slice(name.as_bytes());
    b
}

fn css_slot(flags: u8, kind: u8, cosmetic_slot: u8, first_costume: Option<u8>) -> Vec<u8> {
    let mut b = vec![0; 0x40];
    b[..4].copy_from_slice(b"CSSC");
    b[0x0f] = flags;
    b[0x10] = kind;
    b[0x11] = 0xff;
    b[0x13] = cosmetic_slot;
    match first_costume {
        Some(costume) => b[0x20..0x23].copy_from_slice(&[0x02, costume, 0x0c]),
        None => b[0x20] = 0x0c,
    }
    b
}

fn portrait(fill: u8) -> Vec<u8> {
    build_brres(&[("InfFace", build_tex0(gx_format::I8, 24, 24, &[fill; 24 * 24]))], &[])
}

/// What a card (a folder with `rex_/pf/<file>`) gives, and each written portrait's first byte.
fn extract(files: &[(&str, Vec<u8>)]) -> (ModCharacters, HashMap<String, u8>) {
    let card = TempDir::new("mod-characters-");
    std::fs::create_dir_all(card.join("rex_").join("pf")).unwrap();
    for (name, data) in files {
        write_under(&card.join("rex_").join("pf").join(name), data);
    }
    let mut written = HashMap::new();
    let mut sd = SdSource::open_at(&path_text(card.path()), "/rex_/pf/").unwrap();
    let found = extract_mod_characters(
        &mut sd,
        &mut |rel, data| {
            written.insert(rel.to_string(), decode_png(data).unwrap().rgba[0]);
            Ok(())
        },
        "characters",
    )
    .unwrap();
    (found, written)
}

#[test]
fn follows_the_css_slots_and_cosmetics_to_the_portraits() {
    let (found, written) = extract(&[
        // Mario: kind 0x00, cosmetic id 0.
        ("info/portrite/InfFace0001.brres", portrait(0x11)),
        // Wario (0x17, cosmetic id 37), whose first costume is 6.
        ("BrawlEx/CSSSlotConfig/CSSSlot15.dat", css_slot(0, 0x17, 0x14, Some(6))),
        ("info/portrite/InfFace1857.brres", portrait(0x22)),
        // REX's Mewtwo (0x33): another cosmetic than P+'s.
        ("BrawlEx/CSSSlotConfig/CSSSlot2E.dat", css_slot(3, 0x33, 0x2d, None)),
        ("BrawlEx/CosmeticConfig/Cosmetic2D.dat", cosmetic(38, "Mewtwo")),
        ("info/portrite/InfFace1901.brres", portrait(0x33)),
        // A mod's own below 0x40: Ridley (0x38).
        ("BrawlEx/CSSSlotConfig/CSSSlot32.dat", css_slot(3, 0x38, 0x32, None)),
        ("BrawlEx/CosmeticConfig/Cosmetic32.dat", cosmetic(122, "Ridley")),
        ("info/portrite/InfFace6101.brres", portrait(0x44)),
        // From 0x3F, without edit flags, the bytes of the template are not the character's.
        ("BrawlEx/CSSSlotConfig/CSSSlot4F.dat", css_slot(0, 0x25, 0x25, None)),
        ("BrawlEx/CosmeticConfig/Cosmetic4F.dat", cosmetic(121, "Cloud")),
        ("info/portrite/InfFace6051.brres", portrait(0x55)),
        // No CSS slot, and a five-digit portrait.
        ("BrawlEx/CosmeticConfig/Cosmetic9A.dat", cosmetic(210, "Excitebike")),
        ("info/portrite/InfFace10501.brres", portrait(0x66)),
        // Only its cosmetic is set.
        ("BrawlEx/CSSSlotConfig/CSSSlot60.dat", css_slot(2, 0x00, 0x61, None)),
        ("BrawlEx/CosmeticConfig/Cosmetic61.dat", cosmetic(180, "Redirected")),
        ("info/portrite/InfFace9001.brres", portrait(0x88)),
    ]);
    let want = [
        (0x00, None, 0x11),
        (0x17, None, 0x22),
        (0x33, Some("Mewtwo"), 0x33),
        (0x38, Some("Ridley"), 0x44),
        (0x4f, Some("Cloud"), 0x55),
        (0x60, Some("Redirected"), 0x88),
        (0x9a, Some("Excitebike"), 0x66),
    ];
    for (kind, name, fill) in want {
        let c = found.characters.get(&kind).unwrap_or_else(|| panic!("kind {kind:#x}"));
        assert_eq!((c.name.as_deref(), c.file.as_str()), (name, format!("characters/{kind}.png").as_str()));
        assert_eq!(written[&c.file], fill, "kind {kind:#x}");
    }
}

#[test]
fn keeps_a_name_longer_than_twenty_characters() {
    // Combo Mode's.
    let (found, _) = extract(&[
        ("BrawlEx/CosmeticConfig/Cosmetic5B.dat", cosmetic(90, "King Dedede (Ultimate)")),
        ("info/portrite/InfFace4501.brres", portrait(1)),
    ]);
    assert_eq!(found.characters[&0x5b].name.as_deref(), Some("King Dedede (Ultimate)"));
}

#[test]
fn a_damaged_or_absent_portrait_leaves_only_that_character_out() {
    let (found, _) = extract(&[
        ("BrawlEx/CosmeticConfig/Cosmetic4F.dat", cosmetic(121, "Cloud")),
        ("info/portrite/InfFace6051.brres", b"bres, and then nothing".to_vec()),
        ("BrawlEx/CosmeticConfig/Cosmetic50.dat", cosmetic(122, "Ridley")),
        ("info/portrite/InfFace6101.brres", portrait(1)),
        ("BrawlEx/CosmeticConfig/Cosmetic51.dat", cosmetic(123, "Lyn")),
        // Not a cosmetic.
        ("BrawlEx/CosmeticConfig/Cosmetic52.dat", vec![0; 3]),
    ]);
    assert_eq!(found.characters.keys().copied().collect::<Vec<_>>(), [0x50]);
    assert!(found.missing.contains(&"char:79".to_string()) && found.missing.contains(&"char:81".to_string()));
}

#[test]
fn a_card_without_brawlex_has_none() {
    let (found, written) = extract(&[("info/portrite/InfFace0001.brres", portrait(1))]);
    assert_eq!((found, written.len()), (ModCharacters::default(), 0));
}
