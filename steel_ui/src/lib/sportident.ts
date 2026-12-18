/**
 * The SPORTident wire protocol, in the browser.
 *
 * A port of the parts of `steel_si` a browser needs to talk to a master station over the
 * Web Serial API: the CRC, the extended frame, and enough of the card-insert frames to
 * know a card was presented and which one. Deliberately a *port* rather than a second
 * design — the comments name the Rust it came from, and where the two must agree they are
 * written the same way round so a difference is visible.
 *
 * It is a subset on purpose. **Decoding a card is not here**: the page asks the station for
 * the card's memory and the server decodes it with `steel_si` (`steel_event::si_card_http`),
 * because ten card layouts written twice, in two languages, is how a slip comes to disagree
 * with the results.
 */

/** Control bytes — mirrors `steel_si::protocol::ControlByte`. */
export const WAKEUP = 0xff;
export const STX = 0x02;
export const ETX = 0x03;
export const ACK = 0x06;
export const NAK = 0x15;

/** Commands — mirrors `steel_si::protocol::Command`, the subset used here. */
export const CMD_SET_TIME = 0xf6;
export const CMD_GET_TIME = 0xf7;
export const CMD_CARD5_INSERTED = 0xe5;
export const CMD_CARD6_INSERTED = 0xe6;
export const CMD_CARD_REMOVED = 0xe7;
export const CMD_CARD8_INSERTED = 0xe8;
export const CMD_TRANSMIT_RECORD = 0xd3;

const POLYNOM = 0x8005;
const BITMASK = 0x8000;

/**
 * The SPORTident CRC over `data` (command byte, length byte, then the data).
 *
 * Ported line for line from `steel_si::protocol::crc::crc`, including the two odd cases
 * the reference implementation has: fewer than two bytes is 0, and exactly two bytes is
 * those bytes as a big-endian word. `& 0xffff` after every step is the only difference —
 * JavaScript has no u16 to wrap for us.
 */
export function crc(data: Uint8Array): number {
  const n = data.length;
  if (n < 2) return 0;

  let sum = ((data[0] << 8) | data[1]) & 0xffff;
  if (n === 2) return sum;

  let i = 2;
  const words = Math.floor(n / 2);
  for (let w = 0; w < words; w += 1) {
    let val: number;
    if (i + 1 < n) {
      val = ((data[i] << 8) | data[i + 1]) & 0xffff;
      i += 2;
    } else if (i < n) {
      val = (data[i] << 8) & 0xffff;
      i += 1;
    } else {
      val = 0;
    }

    for (let bit = 0; bit < 16; bit += 1) {
      const carry = sum & BITMASK;
      sum = (sum << 1) & 0xffff;
      if (val & BITMASK) sum = (sum + 1) & 0xffff;
      if (carry) sum ^= POLYNOM;
      val = (val << 1) & 0xffff;
    }
  }

  return sum & 0xffff;
}

/** A decoded or to-be-encoded extended frame — mirrors `steel_si::protocol::Frame`. */
export interface Frame {
  command: number;
  data: Uint8Array;
}

/**
 * Serialises a frame: `STX | CMD | LEN | DATA | CRC_hi | CRC_lo | ETX`.
 *
 * The wakeup byte goes first when asked for, which a station that has gone to sleep on a
 * quiet morning needs before it will hear anything.
 */
export function encodeFrame(frame: Frame, wakeup = true): Uint8Array {
  const body = new Uint8Array(2 + frame.data.length);
  body[0] = frame.command;
  body[1] = frame.data.length;
  body.set(frame.data, 2);

  const sum = crc(body);
  const out = new Uint8Array((wakeup ? 1 : 0) + 1 + body.length + 3);
  let at = 0;
  if (wakeup) out[at++] = WAKEUP;
  out[at++] = STX;
  out.set(body, at);
  at += body.length;
  out[at++] = (sum >> 8) & 0xff;
  out[at++] = sum & 0xff;
  out[at++] = ETX;
  return out;
}

/** What came off the wire. */
export type Incoming =
  | { kind: "ack" }
  | { kind: "nak" }
  | { kind: "frame"; frame: Frame }
  | { kind: "error"; message: string };

/**
 * Incremental decoder — mirrors `steel_si::protocol::FrameDecoder`.
 *
 * Tolerant of noise in the same way and for the same reason: a serial line carries wakeup
 * padding and the tail of whatever the last program was doing, and a decoder that gives
 * up on the first unexpected byte never gets started.
 */
export class FrameDecoder {
  private buf: number[] = [];

  push(bytes: Uint8Array) {
    for (const b of bytes) this.buf.push(b);
  }

  /** The next item, or null when more bytes are needed. */
  next(): Incoming | null {
    for (;;) {
      if (this.buf.length === 0) return null;
      const head = this.buf[0];

      if (head === ACK) {
        this.buf.shift();
        return { kind: "ack" };
      }
      if (head === NAK) {
        this.buf.shift();
        return { kind: "nak" };
      }
      if (head === WAKEUP) {
        this.buf.shift();
        continue;
      }
      if (head !== STX) {
        // Unexpected byte: drop it and resynchronise on the next STX.
        this.buf.shift();
        continue;
      }

      // STX(1) CMD(1) LEN(1) DATA(len) CRC(2) ETX(1)
      if (this.buf.length < 3) return null;
      const command = this.buf[1];
      const len = this.buf[2];
      const total = 3 + len + 3;
      if (this.buf.length < total) return null;

      if (this.buf[total - 1] !== ETX) {
        // Not a real frame start after all.
        this.buf.shift();
        return { kind: "error", message: "expected ETX at frame end" };
      }

      const framed = Uint8Array.from(this.buf.slice(0, total));
      this.buf = this.buf.slice(total);

      const body = framed.subarray(1, 3 + len);
      const computed = crc(body);
      const expected = ((framed[3 + len] << 8) | framed[4 + len]) & 0xffff;
      if (computed !== expected) {
        return { kind: "error", message: "a frame arrived with a bad checksum" };
      }
      return { kind: "frame", frame: { command, data: framed.subarray(3, 3 + len) } };
    }
  }
}

/**
 * A card number from the leading bytes of an insert frame — mirrors
 * `steel_si::card::decode_si_number`, whose comment carries the reasoning.
 *
 * Three bytes are the number whatever the family; a fourth is the family itself and is
 * not part of it. The high byte of the three selects the arithmetic rather than simply
 * weighing 65536.
 */
export function decodeCardNumber(bytes: Uint8Array): number {
  if (bytes.length < 3) return 0;
  const number = bytes.length === 3 ? bytes : bytes.subarray(1, 4);
  const [high, mid, low] = [number[0], number[1], number[2]];
  const low16 = mid * 256 + low;

  if (high === 1) return low16;
  // The R and U series, whose printed id carries a letter there is nowhere to keep.
  if (high === 82 || high === 85) return low16;
  return high < 7 ? high * 100_000 + low16 : high * 65_536 + low16;
}

/**
 * The card family a number falls in — mirrors `steel_si::CardFamily::from_number`.
 *
 * The ranges are SPORTident's own. The series byte in an insert frame cannot do this
 * job: it says `0x0F` for SI10, SI11 and SIAC alike.
 */
export function familyFromNumber(n: number): string {
  if ((n >= 1 && n <= 65_000) || (n >= 200_001 && n <= 265_000)) return "si5";
  if ((n >= 300_001 && n <= 365_000) || (n >= 400_001 && n <= 465_000)) return "si5";
  if (n >= 3_000_000 && n <= 3_999_999) return "si5";
  if ((n >= 5_373_953 && n <= 5_438_952) || (n >= 5_570_561 && n <= 5_635_560)) return "si5";
  if (n >= 500_000 && n <= 999_999) return "si6";
  if (n >= 1_000_000 && n <= 1_999_999) return "si9";
  if (n >= 2_000_000 && n <= 2_999_999) return "si8";
  if (n >= 4_000_000 && n <= 4_999_999) return "pcard";
  if (n >= 6_000_000 && n <= 6_999_999) return "tcard";
  if (n >= 7_000_000 && n <= 7_999_999) return "si10";
  if ((n >= 8_000_000 && n <= 8_999_999) || n === 16_777_215) return "siac";
  if (n >= 9_000_000 && n <= 9_999_999) return "si11";
  if (n >= 14_000_000 && n <= 14_999_999) return "fcard";
  return "unknown";
}

/**
 * The families a station reads, in the order a person would list them — what the demo station
 * offers to invent a card as. tCard and fCard are left out: no station reads them, and
 * `steel_si::card::encode_card` refuses them.
 */
export const READ_FAMILIES = ["si5", "si6", "si8", "si9", "si10", "si11", "pcard", "siac"] as const;
export type ReadFamily = (typeof READ_FAMILIES)[number];

/** How each family is written on the card itself. */
export const FAMILY_NAMES: Record<string, string> = {
  si5: "SI5",
  si6: "SI6",
  si8: "SI8",
  si9: "SI9",
  si10: "SI10",
  si11: "SI11",
  pcard: "pCard",
  siac: "SIAC",
  tcard: "tCard",
  fcard: "fCard",
};

/**
 * One unbroken span of each family's numbers, inside [`familyFromNumber`]'s ranges: SI5's first
 * block, and SI8 short of 2,800,000, where SPORTident's ComCardUp begins.
 */
const FAMILY_SPANS: Record<ReadFamily, readonly [number, number]> = {
  si5: [1, 65_000],
  si6: [500_000, 999_999],
  si8: [2_000_000, 2_799_999],
  si9: [1_000_000, 1_999_999],
  si10: [7_000_000, 7_999_999],
  si11: [9_000_000, 9_999_999],
  pcard: [4_000_000, 4_999_999],
  siac: [8_000_000, 8_999_999],
};

/** A card number of `family`, at random — for the demo station to invent a card as. */
export function cardNumberIn(family: ReadFamily, random: () => number = Math.random): number {
  const [low, high] = FAMILY_SPANS[family];
  return low + Math.floor(random() * (high - low + 1));
}

/** What a station said, in the terms the interface shows. */
export type StationEvent =
  | { type: "card_inserted"; number: number; family: string }
  /** The card's memory, read and decoded (`api/browserStation.ts`, `steel_event::si_card_http`). */
  | { type: "card_read"; card: import("@/api/station").SiCard }
  | { type: "card_removed"; number: number }
  /** A punch the station sent by itself, decoded where it could be (`lib/stationWasm`). */
  | { type: "punch"; punch?: import("@/api/station").StationPunch | null }
  | { type: "raw"; command: number }
  | { type: "error"; message: string };

/**
 * Turns an unsolicited frame into an event — mirrors `steel_si::reader::interpret`,
 * including the leading two-byte station code it strips.
 */
export function interpret(frame: Frame): StationEvent | null {
  const payload = frame.data.length >= 6 ? frame.data.subarray(2) : frame.data;

  switch (frame.command) {
    case CMD_CARD5_INSERTED:
      return { type: "card_inserted", number: decodeCardNumber(payload), family: "si5" };
    case CMD_CARD6_INSERTED:
      return { type: "card_inserted", number: decodeCardNumber(payload), family: "si6" };
    case CMD_CARD8_INSERTED: {
      // The number names the family; the frame's series byte cannot tell three of them
      // apart. It used to say "si8" for every card in the group, SIAC included.
      const number = decodeCardNumber(payload);
      return { type: "card_inserted", number, family: familyFromNumber(number) };
    }
    case CMD_CARD_REMOVED:
      return { type: "card_removed", number: decodeCardNumber(payload) };
    case CMD_TRANSMIT_RECORD:
      return { type: "punch" };
    default:
      return null;
  }
}

/**
 * The payload that sets a station's clock — mirrors `steel_event::station::set_station_time`.
 *
 * The station keeps a half-day clock with an am/pm flag and a day-of-week, which is why
 * this is not simply seconds since midnight.
 */
export function setTimePayload(when: Date): Uint8Array {
  const secondsSinceMidnight =
    when.getHours() * 3600 + when.getMinutes() * 60 + when.getSeconds();
  const halfDay = secondsSinceMidnight % 43_200;
  const pm = secondsSinceMidnight >= 43_200 ? 1 : 0;
  const weekday = when.getDay(); // Sunday is 0, as the protocol has it.

  return Uint8Array.from([
    when.getFullYear() % 100,
    when.getMonth() + 1,
    when.getDate(),
    (weekday << 1) | pm,
    (halfDay >> 8) & 0xff,
    halfDay & 0xff,
    // Sub-second counter: zero, because a clock set over USB is not that precise and
    // pretending otherwise would be a lie with decimal places.
    0,
  ]);
}
