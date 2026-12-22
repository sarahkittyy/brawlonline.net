//! The files of Brawl's own songs. A tracklist names them by their id in the disc's sound archive
//! (`sound/smashbros_sound.brsar`); the archive says which file streams each: ids 9977 to 10347,
//! without a gap (read off the NTSC-U 1.02 disc, 2026-12-22). A table, because the archive is 60 MB
//! and would have to be extracted from the disc image to play one song.

const FIRST: u16 = 9977;

/// `sound/strm/<name>.brstm` on the disc.
const FILES: [&str; 371] = [
    "X01", "X02", "X03", "X04", "X05", "X06", "X07", "X08", "X09", "X10", "X11", "000", "X13", "000",
    "X15", "X16", "X17", "X18", "X19", "X20", "X21", "X22", "X23", "X24", "X25", "X26", "X27", "A01",
    "A02", "A03", "A04", "A05", "A06", "A07", "A08", "A09", "A10", "000", "000", "A13", "A14", "A15",
    "A16", "A17", "A20", "A21", "A22", "A23", "B01", "B02", "B03", "B04", "B05", "B06", "B07", "B08",
    "B09", "B10", "C01", "C02", "C03", "C04", "C05", "000", "C07", "C08", "C09", "C10", "C11", "C12",
    "C13", "C14", "C15", "C16", "C17", "C18", "C19", "D01", "D02", "D03", "D04", "D05", "D06", "D07",
    "D08", "D09", "D10", "E01", "E02", "E03", "000", "E05", "E06", "E07", "F01", "F02", "F03", "F04",
    "F05", "F06", "F07", "F08", "F09", "F10", "F11", "F12", "G01", "G02", "G03", "G04", "G05", "000",
    "G07", "G08", "G09", "G10", "G11", "H01", "H02", "H03", "H04", "H05", "H06", "H07", "H08", "H09",
    "H10", "I01", "I02", "I03", "I04", "I05", "I06", "I07", "I08", "I09", "I10", "000", "J02", "J03",
    "J04", "000", "J06", "J07", "J08", "J09", "J10", "J11", "J12", "J13", "K01", "000", "000", "000",
    "K05", "000", "K07", "K08", "K09", "K10", "L01", "L02", "L03", "L04", "L05", "L06", "L07", "L08",
    "M01", "M02", "M03", "M04", "M05", "M06", "M07", "M08", "M09", "M10", "M11", "M12", "M13", "000",
    "M15", "M16", "M17", "M18", "N01", "N02", "N03", "000", "N05", "N06", "N07", "N08", "N09", "N10",
    "N11", "N12", "P01", "P02", "P03", "P04", "Q01", "Q02", "000", "Q04", "Q05", "Q06", "Q07", "Q08",
    "Q09", "Q10", "Q11", "Q12", "Q13", "Q14", "000", "R02", "R03", "R04", "R05", "R06", "R07", "R08",
    "R09", "R10", "R11", "R12", "R13", "R14", "R15", "R16", "R17", "000", "S02", "S03", "S04", "S05",
    "S06", "S07", "S08", "000", "S10", "S11", "T01", "T02", "T03", "000", "T05", "U01", "U02", "U03",
    "U04", "000", "U06", "U07", "U08", "U09", "U10", "U11", "U12", "U13", "W01", "W02", "W03", "W04",
    "W05", "W06", "W07", "W08", "W09", "W10", "W11", "W12", "W13", "W14", "W15", "W16", "W17", "W18",
    "W19", "W20", "W21", "000", "W23", "W24", "W25", "W26", "W27", "W28", "W29", "W30", "W31", "000",
    "Y01", "Y02", "Y03", "Y04", "Y05", "X13", "Y07", "Y08", "Y09", "Y10", "Y11", "000", "Y13", "Y14",
    "Y15", "Y16", "Y17", "000", "000", "000", "000", "000", "000", "000", "000", "000", "000", "000",
    "000", "000", "Z01", "Z02", "Z03", "Z04", "Z05", "Z06", "Z07", "Z08", "Z01", "Z10", "Z11", "Z01",
    "Z01", "Z03", "Z03", "Z16", "Z17", "Z18", "Z07", "Z03", "Z21", "Z22", "Z23", "Z04", "Z25", "Z11",
    "Z02", "Z08", "Z06", "Z08", "Z17", "Z35", "Z08", "Z08", "Z17", "Z03", "Z46", "Z47", "Z50", "Z51",
    "000", "000", "Z54", "Z55", "Z56", "Z57", "Z58",
];

/// The name of the disc's file of song `id` ("X04"), without folder and ending.
pub fn disc_song_file(id: u16) -> Option<&'static str> {
    FILES.get(usize::from(id.checked_sub(FIRST)?)).copied()
}

#[cfg(test)]
mod tests {
    use super::disc_song_file;

    #[test]
    fn knows_the_first_the_last_and_no_other() {
        assert_eq!(disc_song_file(0x26f9), Some("X01"));
        assert_eq!(disc_song_file(0x26fc), Some("X04"));
        assert_eq!(disc_song_file(10347), Some("Z58"));
        assert_eq!(disc_song_file(10348), None);
        assert_eq!(disc_song_file(0), None);
        assert_eq!(disc_song_file(0xF001), None);
    }
}
