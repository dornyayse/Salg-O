//! Wire vectors the TypeScript port is held to.
//!
//! `steel_ui/src/lib/sportident.ts` speaks this protocol in the browser, over Web Serial.
//! Two implementations of one wire format drift, and the way they drift is silently: a
//! station simply stops answering one of them. So the bytes are pinned here, and
//! `steel_ui/scripts/check-sportident.mjs` asserts the same ones against the port.
//!
//! Changing a number in this file means changing it there, which is the point.

use steel_si::card::{decode_si_number, CardFamily};
use steel_si::protocol::{crc, Frame};

#[test]
fn the_crc_of_known_payloads() {
    // Command byte + length byte, the shortest real thing that is sent.
    assert_eq!(crc(&[0xF7, 0x00]), 0xF700);
    // A set-time payload: exercises the folding loop over an even number of bytes.
    assert_eq!(crc(&[0xF6, 0x07, 26, 8, 9, 0x0A, 0x1C, 0x20, 0x00]), 0x2AF6);
    // An odd length, which takes the "high byte only" branch on the last word.
    assert_eq!(crc(&[0xE8, 0x03, 0x01, 0x02, 0x03]), 0xA51D);
}

#[test]
fn the_bytes_of_known_frames() {
    // Ask the station the time, with the wakeup byte a sleeping station needs.
    assert_eq!(
        Frame::new(0xF7, vec![]).to_bytes(true),
        vec![0xFF, 0x02, 0xF7, 0x00, 0xF7, 0x00, 0x03]
    );
    // Set it, without.
    assert_eq!(
        Frame::new(0xF6, vec![26, 8, 9, 0x0A, 0x1C, 0x20, 0x00]).to_bytes(false),
        vec![0x02, 0xF6, 0x07, 26, 8, 9, 0x0A, 0x1C, 0x20, 0x00, 0x2A, 0xF6, 0x03]
    );
}

/// The card numbers, which are not one arithmetic but four, chosen by the high byte —
/// and which a fourth byte, the family, must stay out of.
#[test]
fn the_numbers_of_known_cards() {
    // Off a real station: the same SI10, as its insert frame carries it (family byte
    // first) and as its removal frame does (a zero there). These two disagreeing is what
    // this vector exists to stop happening again.
    assert_eq!(decode_si_number(&[0x0F, 0x79, 0xC5, 0x7B]), 7_980_411);
    assert_eq!(decode_si_number(&[0x00, 0x79, 0xC5, 0x7B]), 7_980_411);
    // A high byte of 1 is a marker; below 7 it is the leading digit; from 7 up it
    // weighs 65536.
    assert_eq!(decode_si_number(&[0x01, 0x10, 0x20]), 4_128);
    assert_eq!(decode_si_number(&[0x03, 0x00, 0x05]), 300_005);
    assert_eq!(decode_si_number(&[0x00, 0x1E, 0x84, 0x80]), 2_000_000);
    // And the family follows from the number, never from the series byte alone.
    assert_eq!(CardFamily::from_number(7_980_411), CardFamily::Si10);
    assert_eq!(CardFamily::from_number(9_000_001), CardFamily::Si11);
    assert_eq!(CardFamily::from_number(8_000_001), CardFamily::Siac);
}
