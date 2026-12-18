//! Reading OE's competitor archive (`OE0001_V12`), the CSV MTFSZ hands out beside its IOF
//! XML list — and carrying more than the XML does: the club's country and town, a default
//! class, ranking, and OE's free `Num`/`Text` fields.
//!
//! **The encoding is a guess made carefully.** OE writes the Windows code page of the machine
//! that exported it and says nothing about which. A file that is valid UTF-8 is read as
//! UTF-8; anything else as ISO-8859-2, which is what MTFSZ's archive is (`Labašov` is `0xB9`,
//! not Windows-1250's `0x9A`), with the 0x80–0x9F range — control codes in ISO-8859-2,
//! never text — read as Windows-1250's quotation marks, dashes, `Š` and `Ž`. Hungarian's
//! `ő` and `ű` sit at the same bytes in both, so either way the names come out right.
//!
//! Columns are found by their heading, not their position, and a line with a different number
//! of fields than the heading refuses the whole file: a list cut short must not replace a
//! federation's register with part of it. Address and contact columns are not read — they are
//! empty in the federation's export, and a register of who races needs neither.

use anyhow::{bail, Result};

use crate::registry::RegistryPerson;

/// The archive's first heading, which is how OE marks the format and its version.
pub const MARKER: &str = "OE0001_V12";

/// ISO-8859-2, 0xA0 to 0xFF.
const LATIN2_HIGH: [char; 96] = [
    '\u{00A0}', '\u{0104}', '\u{02D8}', '\u{0141}', '\u{00A4}', '\u{013D}', '\u{015A}', '\u{00A7}',
    '\u{00A8}', '\u{0160}', '\u{015E}', '\u{0164}', '\u{0179}', '\u{00AD}', '\u{017D}', '\u{017B}',
    '\u{00B0}', '\u{0105}', '\u{02DB}', '\u{0142}', '\u{00B4}', '\u{013E}', '\u{015B}', '\u{02C7}',
    '\u{00B8}', '\u{0161}', '\u{015F}', '\u{0165}', '\u{017A}', '\u{02DD}', '\u{017E}', '\u{017C}',
    '\u{0154}', '\u{00C1}', '\u{00C2}', '\u{0102}', '\u{00C4}', '\u{0139}', '\u{0106}', '\u{00C7}',
    '\u{010C}', '\u{00C9}', '\u{0118}', '\u{00CB}', '\u{011A}', '\u{00CD}', '\u{00CE}', '\u{010E}',
    '\u{0110}', '\u{0143}', '\u{0147}', '\u{00D3}', '\u{00D4}', '\u{0150}', '\u{00D6}', '\u{00D7}',
    '\u{0158}', '\u{016E}', '\u{00DA}', '\u{0170}', '\u{00DC}', '\u{00DD}', '\u{0162}', '\u{00DF}',
    '\u{0155}', '\u{00E1}', '\u{00E2}', '\u{0103}', '\u{00E4}', '\u{013A}', '\u{0107}', '\u{00E7}',
    '\u{010D}', '\u{00E9}', '\u{0119}', '\u{00EB}', '\u{011B}', '\u{00ED}', '\u{00EE}', '\u{010F}',
    '\u{0111}', '\u{0144}', '\u{0148}', '\u{00F3}', '\u{00F4}', '\u{0151}', '\u{00F6}', '\u{00F7}',
    '\u{0159}', '\u{016F}', '\u{00FA}', '\u{0171}', '\u{00FC}', '\u{00FD}', '\u{0163}', '\u{02D9}',
];

/// Windows-1250, 0x80 to 0x9F: control codes in ISO-8859-2, so never text there, and the
/// quotation marks, dashes and `Š`/`Ž` a Windows program writes.
const CP1250_C1: [char; 32] = [
    '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{FFFD}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{FFFD}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{015A}', '\u{0164}', '\u{017D}', '\u{0179}',
    '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{FFFD}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{015B}', '\u{0165}', '\u{017E}', '\u{017A}',
];

/// The file as text: UTF-8 if it is, else ISO-8859-2 with Windows-1250's punctuation.
pub fn decode(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.strip_prefix('\u{FEFF}').unwrap_or(text).to_owned();
    }
    bytes
        .iter()
        .map(|&b| match b {
            0x00..=0x7F => b as char,
            0x80..=0x9F => CP1250_C1[usize::from(b - 0x80)],
            _ => LATIN2_HIGH[usize::from(b - 0xA0)],
        })
        .collect()
}

/// `;`-separated, `"`-quoted with `""` for a quote, lines ending in LF or CRLF. Blank lines
/// are skipped.
fn records(text: &str) -> Result<Vec<Vec<String>>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            ';' => row.push(std::mem::take(&mut field)),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                if !(row.len() == 1 && row[0].trim().is_empty()) {
                    rows.push(std::mem::take(&mut row));
                }
                row.clear();
            }
            _ => field.push(c),
        }
    }
    if quoted {
        bail!("the file ends inside a quoted field");
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

/// Whether these bytes look like the archive rather than an XML list.
pub fn is_archive(bytes: &[u8]) -> bool {
    let text = decode(&bytes[..bytes.len().min(256)]);
    text.trim_start().trim_start_matches('"').starts_with(MARKER)
}

/// The people in an OE competitor archive.
pub fn parse(bytes: &[u8]) -> Result<Vec<RegistryPerson>> {
    let rows = records(&decode(bytes))?;
    let Some((heading, rows)) = rows.split_first() else {
        bail!("the file is empty");
    };
    if heading.first().map(|h| h.trim()) != Some(MARKER) {
        bail!("not an OE competitor archive: the first heading is not {MARKER}");
    }
    let at = |name: &str| heading.iter().position(|h| h.trim() == name);
    let required = |name: &str| at(name).ok_or_else(|| anyhow::anyhow!("the file has no {name:?} column"));
    let (id, family, given) = (required("Adatbázis Id")?, required("Családnév")?, required("Utónév")?);
    let column = |name: &str| at(name);
    let card = column("Dugószám");
    let iof = column("IOF Id");
    let born = column("Szül");
    let sex = column("FN");
    let club_id = column("Klub sorsz.");
    // Headed as a name and a town, and holding neither: "Név" is the club's code (`SDS`) and
    // "Város" the name the XML gives as its short one (`Salgótarjáni Dornyay SE`).
    let club_code = column("Név");
    let club_short = column("Város");
    let club_country = column("Orsz");
    let club_town = column("Helység");
    let club_region = column("Régió");
    let class_id = column("Kat. sorsz.");
    let class_short = column("Rövid");
    let class_name = column("Hosszú");
    let ranking_place = column("Rangsorhely");
    let ranking_points = column("Rangsorpont");
    let nationality = column("Text1");
    let extra: Vec<(&str, Option<usize>)> =
        ["Num1", "Num2", "Num3", "Text2", "Text3"].into_iter().map(|n| (n, column(n))).collect();

    let mut people = Vec::with_capacity(rows.len());
    for (n, row) in rows.iter().enumerate() {
        if row.len() != heading.len() {
            bail!(
                "line {} has {} fields where the heading has {}: the file may be cut short or damaged, so nothing was replaced",
                n + 2,
                row.len(),
                heading.len()
            );
        }
        let get = |i: Option<usize>| {
            i.and_then(|i| row.get(i)).map(|v| v.trim()).filter(|v| !v.is_empty()).map(str::to_owned)
        };
        let family = get(Some(family)).unwrap_or_default();
        let given = get(Some(given)).unwrap_or_default();
        let name = [family.as_str(), given.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if name.is_empty() {
            continue;
        }
        people.push(RegistryPerson {
            source_id: get(Some(id)),
            mtfsz_id: get(Some(id)),
            iof_id: get(iof),
            family,
            given,
            name,
            // IOF's letters, as the XML has them; anything else is no gender an entry takes.
            sex: get(sex).filter(|s| s == "M" || s == "F"),
            birth_year: get(born).and_then(|y| y.parse().ok()).filter(|y| (1900..=2100).contains(y)),
            nationality: get(nationality),
            club_short: get(club_short),
            club_code: get(club_code),
            club_id: get(club_id),
            club_country: get(club_country),
            club_town: get(club_town),
            club_region: get(club_region),
            class_id: get(class_id),
            class_short: get(class_short),
            class_name: get(class_name),
            ranking_place: get(ranking_place),
            ranking_points: get(ranking_points),
            si_card: get(card),
            extra: extra
                .iter()
                .filter_map(|(name, i)| get(*i).map(|v| (name.to_lowercase(), v)))
                .collect(),
            ..Default::default()
        });
    }
    Ok(people)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Two people as OE writes them, in ISO-8859-2: a Slovak town's `š` at 0xB9, Hungarian's
    /// `ő` at 0xF5, and a quoted heading.
    pub(crate) fn sample() -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"OE0001_V12;Dug\xf3sz\xe1m;\"Adatb\xe1zis Id\";\"IOF Id\";Csal\xe1dn\xe9v;Ut\xf3n\xe9v;Sz\xfcl;FN;\"Klub sorsz.\";N\xe9v;V\xe1ros;Orsz;Helys\xe9g;Num1;Text1;Text2\n");
        b.extend_from_slice(b";8002666;7870417AB;6770;Ababi;Bal\xe1zs;1987;M;10257;SIL;\"Silvanus SE\";HUN;Laba\xb9ov;61;SVK;2026-01-26\n");
        b.extend_from_slice(b";;1980512AA;;Kov\xe1cs;Ildik\xf3;1998;F;;;;;;;HUN;\n");
        b
    }

    #[test]
    fn the_archive_reads_into_people_with_its_letters_right() {
        let bytes = sample();
        assert!(is_archive(&bytes));
        let people = parse(&bytes).unwrap();
        assert_eq!(people.len(), 2);
        let a = &people[0];
        assert_eq!(a.name, "Ababi Balázs");
        assert_eq!(a.mtfsz_id.as_deref(), Some("7870417AB"));
        assert_eq!(a.iof_id.as_deref(), Some("6770"));
        assert_eq!(a.si_card.as_deref(), Some("8002666"));
        assert_eq!(a.birth_year, Some(1987));
        assert_eq!(a.sex.as_deref(), Some("M"));
        // "Név" is the club's code and "Város" its short name, whatever the headings say.
        assert_eq!(a.club_code.as_deref(), Some("SIL"));
        assert_eq!(a.club_short.as_deref(), Some("Silvanus SE"));
        assert_eq!(a.club, None);
        assert_eq!(a.club_id.as_deref(), Some("10257"));
        assert_eq!(a.club_country.as_deref(), Some("HUN"));
        assert_eq!(a.club_town.as_deref(), Some("Labašov"));
        assert_eq!(a.nationality.as_deref(), Some("SVK"));
        assert_eq!(a.extra.get("num1").map(String::as_str), Some("61"));
        assert_eq!(a.extra.get("text2").map(String::as_str), Some("2026-01-26"));
        assert_eq!(people[1].name, "Kovács Ildikó");
        assert_eq!(people[1].club_short, None);
        assert!(people[1].extra.is_empty());
    }

    #[test]
    fn utf8_and_windows_punctuation_both_come_out_as_text() {
        assert_eq!(decode("\u{FEFF}Őz".as_bytes()), "Őz");
        assert_eq!(decode(b"\x84a\x93 \xd5\xdb"), "„a“ ŐŰ");
    }

    #[test]
    fn a_cut_short_or_foreign_file_is_refused() {
        let bytes = sample();
        let cut = &bytes[..bytes.len() - 20];
        assert!(parse(cut).unwrap_err().to_string().contains("line 3"));
        assert!(parse(b"Name;Club\nA;B\n").is_err());
        assert!(!is_archive(b"<?xml version=\"1.0\"?><CompetitorList/>"));
    }
}
