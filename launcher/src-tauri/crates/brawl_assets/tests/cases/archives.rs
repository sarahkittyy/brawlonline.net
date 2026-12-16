//! ARC, U8, BRRES and container archives: built, parsed and walked.

use ppo_brawl_assets::formats::arc::{build_arc, is_arc, parse_arc, ArcBuildFile};
use ppo_brawl_assets::formats::brres::{
    build_brres, build_plt0, build_tex0, decode_tex0, list_brres_textures, parse_brres,
};
use ppo_brawl_assets::formats::container::{find_textures, walk};
use ppo_brawl_assets::formats::gx::{gx_format, palette_format};
use ppo_brawl_assets::formats::lz77::compress_lz77;
use ppo_brawl_assets::formats::u8::{build_u8, is_u8, parse_u8, U8BuildFile};

pub fn sample_brres() -> Vec<u8> {
    let i8: Vec<u8> = (0..32).map(|i| (i * 8) as u8).collect();
    let mut c4 = [0u8; 32];
    c4[0] = 0x10;
    build_brres(
        &[
            ("TexI8", build_tex0(gx_format::I8, 8, 4, &i8)),
            ("TexC4", build_tex0(gx_format::C4, 8, 8, &c4)),
        ],
        &[("TexC4", build_plt0(palette_format::RGB565, &[0xf800, 0x001f]))],
    )
}

// BRRES / TEX0 / PLT0

#[test]
fn enumerates_textures_and_pairs_palettes_by_name() {
    let brres = parse_brres(&sample_brres()).unwrap();
    let names: Vec<String> = brres.files.iter().map(|f| format!("{}/{}:{}", f.folder, f.name, f.tag)).collect();
    assert_eq!(names, ["Textures(NW4R)/TexI8:TEX0", "Textures(NW4R)/TexC4:TEX0", "Palettes(NW4R)/TexC4:PLT0"]);
    let tex = list_brres_textures(&brres).unwrap();
    let listed: Vec<(&str, &str, u32, u32, bool)> = tex
        .iter()
        .map(|t| (t.tex.name.as_str(), t.tex.format_name.as_str(), t.tex.width, t.tex.height, t.palette.is_some()))
        .collect();
    assert_eq!(listed, [("TexI8", "I8", 8, 4, false), ("TexC4", "C4", 8, 8, true)]);
    let i8 = decode_tex0(&tex[0].tex, None).unwrap();
    assert_eq!(i8.rgba[4..8], [8, 8, 8, 8]);
    let c4 = decode_tex0(&tex[1].tex, tex[1].palette.as_ref()).unwrap();
    assert_eq!(c4.rgba[0..8], [0, 0, 255, 255, 255, 0, 0, 255]);
}

#[test]
fn reads_the_tex0_name_embedded_in_the_sub_file() {
    let tex = list_brres_textures(&parse_brres(&sample_brres()).unwrap()).unwrap().remove(1).tex;
    assert_eq!(tex.name, "TexC4");
    assert_eq!(tex.mip_count, 1);
}

// ARC

#[test]
fn parses_entries_with_stable_type_index_names_and_0x20_alignment() {
    let arc = build_arc(
        "sc_test",
        &[
            ArcBuildFile { r#type: 1, file_index: 0, data: b"hello" },
            ArcBuildFile { r#type: 2, file_index: 3, data: &[1u8; 40] },
            ArcBuildFile { r#type: 1, file_index: 0, data: b"dup" },
        ],
    );
    assert!(is_arc(&arc));
    let parsed = parse_arc(&arc).unwrap();
    assert_eq!(parsed.name, "sc_test");
    let names: Vec<&str> = parsed.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["MiscData[0]", "ModelData[3]", "MiscData[0]#1"]);
    assert_eq!(parsed.entries[0].data, b"hello");
    assert_eq!(parsed.entries[1].data.len(), 40);
    assert_eq!(parsed.entries[2].data, b"dup");
}

#[test]
fn rejects_truncated_archives() {
    let arc = build_arc("x", &[ArcBuildFile { r#type: 1, file_index: 0, data: &[0u8; 64] }]);
    assert!(parse_arc(&arc[..0x50]).is_err());
}

// U8

#[test]
fn round_trips_nested_directories() {
    let u8 = build_u8(&[
        U8BuildFile { path: "a.bin", data: b"A" },
        U8BuildFile { path: "dir/b.bin", data: b"BB" },
        U8BuildFile { path: "dir/sub/c.bin", data: b"CCC" },
        U8BuildFile { path: "z.bin", data: b"Z" },
    ]);
    assert!(is_u8(&u8));
    let files = parse_u8(&u8).unwrap();
    let mut listed: Vec<String> =
        files.iter().map(|f| format!("{}={}", f.path, String::from_utf8_lossy(&f.data))).collect();
    listed.sort();
    assert_eq!(listed, ["a.bin=A", "dir/b.bin=BB", "dir/sub/c.bin=CCC", "z.bin=Z"]);
}

// container walk

#[test]
fn finds_textures_through_lz77_compressed_arc_nested_arc_and_u8_layers() {
    let brres = sample_brres();
    let packed = compress_lz77(&brres, true);
    let inner = build_arc("inner", &[ArcBuildFile { r#type: 3, file_index: 2, data: &packed }]);
    let u8 = build_u8(&[U8BuildFile { path: "deep/tex.brres", data: &brres }]);
    let outer = build_arc(
        "outer",
        &[
            ArcBuildFile { r#type: 1, file_index: 0, data: b"not a container" },
            ArcBuildFile { r#type: 1, file_index: 13, data: &inner },
            ArcBuildFile { r#type: 1, file_index: 14, data: &u8 },
        ],
    );
    let file = compress_lz77(&outer, false);
    let kinds: Vec<String> = walk(&file)
        .map(|n| {
            let n = n.unwrap();
            format!(
                "{}:{}{}",
                if n.path.is_empty() { "<root>" } else { &n.path },
                n.kind.name(),
                if n.compressed { "(lz)" } else { "" }
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "<root>:arc(lz)",
            "MiscData[0]:data",
            "MiscData[13]:arc",
            "MiscData[13]/TextureData[2]:brres(lz)",
            "MiscData[14]:u8",
            "MiscData[14]/deep/tex.brres:brres",
        ]
    );
    let tex: Vec<String> = find_textures(&file).unwrap().into_iter().map(|t| t.path).collect();
    assert_eq!(
        tex,
        [
            "MiscData[13]/TextureData[2]/Textures(NW4R)/TexI8",
            "MiscData[13]/TextureData[2]/Textures(NW4R)/TexC4",
            "MiscData[14]/deep/tex.brres/Textures(NW4R)/TexI8",
            "MiscData[14]/deep/tex.brres/Textures(NW4R)/TexC4",
        ]
    );
}
