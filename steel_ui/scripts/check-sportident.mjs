#!/usr/bin/env node
/**
 * Holds the browser's SPORTident port to the same wire as the Rust one.
 *
 * The vectors here are exactly those in `steel_si/tests/wire_vectors.rs`. Two
 * implementations of one wire format drift, and they drift silently — a station simply
 * stops answering one of them, at a venue, on a Saturday. Changing a number in one file
 * means changing it in the other, which is the point of writing them twice.
 *
 * Run with `npm run check:sportident`. No test framework on purpose: this is the same
 * shape as `smoke-plugin-ui.mjs`, which is how this repository checks things that only
 * need to be checked. Needs a node that strips TypeScript (24, as the toolchain here is).
 */
// Imported as TypeScript directly: node strips the types itself, so there is no build
// step here to be out of date and no second copy of the module to check against.
import * as si from "../src/lib/sportident.ts";

let failures = 0;
const check = (what, got, want) => {
  const same = JSON.stringify(got) === JSON.stringify(want);
  if (!same) {
    failures += 1;
    console.error(`FAIL ${what}\n  got  ${JSON.stringify(got)}\n  want ${JSON.stringify(want)}`);
  } else {
    console.log(`OK   ${what}`);
  }
};

// ---- the vectors, from steel_si/tests/wire_vectors.rs -----------------------
check("crc of a bare command", si.crc(Uint8Array.from([0xf7, 0x00])), 0xf700);
check(
  "crc of a set-time payload",
  si.crc(Uint8Array.from([0xf6, 0x07, 26, 8, 9, 0x0a, 0x1c, 0x20, 0x00])),
  0x2af6,
);
check(
  "crc of an odd-length payload",
  si.crc(Uint8Array.from([0xe8, 0x03, 0x01, 0x02, 0x03])),
  0xa51d,
);
check(
  "the get-time frame, with a wakeup byte",
  [...si.encodeFrame({ command: 0xf7, data: new Uint8Array() }, true)],
  [0xff, 0x02, 0xf7, 0x00, 0xf7, 0x00, 0x03],
);
check(
  "the set-time frame",
  [
    ...si.encodeFrame(
      { command: 0xf6, data: Uint8Array.from([26, 8, 9, 0x0a, 0x1c, 0x20, 0x00]) },
      false,
    ),
  ],
  [0x02, 0xf6, 0x07, 26, 8, 9, 0x0a, 0x1c, 0x20, 0x00, 0x2a, 0xf6, 0x03],
);

// ---- decoding, round-tripped through the decoder ----------------------------
{
  // A card-inserted frame as a station sends it: two station-code bytes, then the number.
  const payload = Uint8Array.from([0x00, 0x1f, 0x00, 0x0f, 0x42, 0x40, 0x00, 0x00]);
  const wire = si.encodeFrame({ command: 0xe8, data: payload }, false);
  const decoder = new si.FrameDecoder();
  // Fed in two pieces, because a serial read gives you whatever it has.
  decoder.push(wire.subarray(0, 4));
  check("a half-arrived frame waits", decoder.next(), null);
  decoder.push(wire.subarray(4));
  const item = decoder.next();
  check("the frame arrives whole", item.kind, "frame");
  const event = si.interpret(item.frame);
  check("a card insert is understood", event.type, "card_inserted");
  check("and carries the number", event.number, 0x000f4240);
}

{
  // Noise before a frame, which is what a wakeup byte and the last program's tail are.
  const wire = si.encodeFrame({ command: 0xf7, data: new Uint8Array() }, true);
  const decoder = new si.FrameDecoder();
  decoder.push(Uint8Array.from([0x00, 0x99]));
  decoder.push(wire);
  const item = decoder.next();
  check("noise before a frame is skipped", item.kind, "frame");
  check("and the command survives it", item.frame.command, 0xf7);
}

{
  // A corrupt frame is reported and consumed, so the next one still decodes.
  const wire = Uint8Array.from(si.encodeFrame({ command: 0xf7, data: new Uint8Array() }, false));
  wire[wire.length - 2] ^= 0xff;
  const decoder = new si.FrameDecoder();
  decoder.push(wire);
  check("a bad checksum is an error, not a crash", decoder.next().kind, "error");
}

{
  // The card numbers, from steel_si/tests/wire_vectors.rs. Not one arithmetic but four,
  // chosen by the high byte — and a fourth byte, the family, stays out of it.
  const n = (...bytes) => si.decodeCardNumber(Uint8Array.from(bytes));
  // Off a real station: one SI10 as its insert frame carries it, and as its removal
  // frame does. These two disagreeing is what these vectors exist to stop.
  check("a card insert and its removal agree", n(0x0f, 0x79, 0xc5, 0x7b), 7_980_411);
  check("...whichever frame it came from", n(0x00, 0x79, 0xc5, 0x7b), 7_980_411);
  check("a high byte of 1 is a marker", n(0x01, 0x10, 0x20), 4_128);
  check("below 7 it is the leading digit", n(0x03, 0x00, 0x05), 300_005);
  check("from 7 up it weighs 65536", n(0x00, 0x1e, 0x84, 0x80), 2_000_000);

  check("7M is an si10", si.familyFromNumber(7_980_411), "si10");
  check("9M is an si11", si.familyFromNumber(9_000_001), "si11");
  check("8M is a siac", si.familyFromNumber(8_000_001), "siac");

  // The demo station invents a card as a chosen family: every number it can make has to be
  // read back as that family, edges included.
  for (const family of si.READ_FAMILIES) {
    for (const r of [0, 0.999999, 0.5]) {
      const number = si.cardNumberIn(family, () => r);
      check(`an invented ${family} (${number}) reads as one`, si.familyFromNumber(number), family);
    }
  }
}

process.exit(failures === 0 ? 0 : 1);
