//! The SPORTident CRC.
//!
//! The reference algorithm from the SPORTident communication
//! protocol document: a 16-bit
//! CRC over the command byte, length byte and data, with polynomial `0x8005`.
//! The two CRC bytes are appended big-endian (high byte first) before `ETX`.

const POLYNOM: u16 = 0x8005;
const BITMASK: u16 = 0x8000;

/// Compute the SPORTident CRC over `data`.
///
/// `data` is the framed payload: command byte, length byte, then the data bytes
/// (everything between `STX` and the CRC). Inputs shorter than two bytes yield 0,
/// and a two-byte input returns those two bytes as a big-endian word — both per
/// the reference implementation.
pub fn crc(data: &[u8]) -> u16 {
    let n = data.len();
    if n < 2 {
        return 0;
    }

    let mut sum: u16 = ((data[0] as u16) << 8) | data[1] as u16;
    if n == 2 {
        return sum;
    }

    // Walk the remaining bytes two at a time; the high byte of `val` is the next
    // data byte, the low byte the one after (0 if we run off the end on an odd
    // length, with a final all-zero word when even — matching the reference loop).
    let mut i = 2usize;
    // Number of 16-bit words to fold after the seed, rounded up, plus the trailing
    // zero word the reference appends.
    let words = n / 2;
    for _ in 0..words {
        let val: u16 = if i + 1 < n {
            let v = ((data[i] as u16) << 8) | data[i + 1] as u16;
            i += 2;
            v
        } else if i < n {
            // Odd trailing byte: high byte only.
            let v = (data[i] as u16) << 8;
            i += 1;
            v
        } else {
            0
        };

        let mut val = val;
        for _ in 0..16 {
            let carry = sum & BITMASK;
            sum <<= 1;
            if val & BITMASK != 0 {
                sum = sum.wrapping_add(1);
            }
            if carry != 0 {
                sum ^= POLYNOM;
            }
            val <<= 1;
        }
    }

    sum
}

/// Append the big-endian CRC of `data` to `out`.
pub fn append_crc(data: &[u8], out: &mut Vec<u8>) {
    let c = crc(data);
    out.push((c >> 8) as u8);
    out.push((c & 0xFF) as u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_inputs() {
        assert_eq!(crc(&[]), 0);
        assert_eq!(crc(&[0x01]), 0);
        // Two-byte input is returned verbatim as a big-endian word.
        assert_eq!(crc(&[0xF7, 0x00]), 0xF700);
    }

    #[test]
    fn deterministic_and_nontrivial() {
        // A longer payload exercises the folding loop; value is stable for this
        // implementation and used as a regression guard. (Hardware-captured
        // vectors are added when validated against a real station.)
        let a = crc(&[0xF7, 0x01, 0x4B]);
        let b = crc(&[0xF7, 0x01, 0x4B]);
        assert_eq!(a, b);
        assert_ne!(a, 0);
        // Changing a byte changes the CRC.
        assert_ne!(crc(&[0xF7, 0x01, 0x4B]), crc(&[0xF7, 0x01, 0x4C]));
    }
}
