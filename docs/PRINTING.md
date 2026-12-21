# Printing split times at the finish

What steel prints, how it reaches the paper, and what the two programs clubs already use taught
us on the way. The slip is built and in use; the last section is what is still open.

## The hardware, and the one constraint

A results printer at a finish tent is a **thermal receipt printer**, not a page printer.

| | Paper | Connection | Notes |
|---|---|---|---|
| Epson TM-T20 and kin | 80 mm (58 mm with a spacer) | USB, serial, Ethernet | Speaks **ESC/POS** natively; also ships a Windows driver |
| [SPORTident printer](https://docs.sportident.com/products/accessories/sportident-printer) | **58 mm** | Bluetooth 2.0/4.0, USB, RS232 | Battery, 203 dpi, 70 mm/s. A Windows driver is "available on request", which says the native protocol is what it expects |

The paper decides everything else: 58 mm is about **32 characters** of monospace, 80 mm about
**48**. A layout that does not know this wraps a competitor's name onto three lines.

## How it works now

**The template is one per event type, deployment-wide** (`steel_event/src/print_template.rs`),
and is what a competition prints when it has no slip of its own — presets and competitions carry
their own, see [PRINT_TEMPLATES.md](PRINT_TEMPLATES.md), *Whose slip it is*. Reading is for anybody signed in, because whoever is at the finish has to be able to print and is
usually the person with the fewest rights on the event; writing is for a global administrator,
because one careless save changes the paper handed out at every race on the server. It renders in
an iframe with **no `allow-scripts`**, so a template cannot run anything however it is written.

**Two renderers over one `SlipData`** (`steel_ui/src/print/`):

```
SlipData ──┬── render.ts + printSlip.ts → the HTML template, printed through the browser
           └── escpos.ts → bytes, for a thermal printer steel drives itself
```

`slipToEscPos` is the second path, and it exists because the browser cannot serve this job
everywhere: the Android WebView does not implement `window.print()` at all, and a receipt printer
is not a page device. Its code page was measured against real hardware rather than looked up —
see the module header, and `npm run check:escpos`, which holds the table.

**Reaching a printer differs per platform, and `can.printThermally()` is the one gate.** On
Android it is a *pairing*: `tauri-plugin-bt-print` asks the platform for devices already paired
with the phone. On Windows it is a *queue*: the printer installs with its vendor's driver, there
is no serial port, and the bytes go through the spooler as a `RAW` job
(`steel_app/src/windows_printers.rs`). macOS and Linux answer with an empty list, which is the
truth about them — their slips go through the window's print dialog, when that is chosen.

**The chosen printer is kept per race and per browser** (`print/thermal.ts`, keyed by
`print/raceScope.ts`): two helpers with two phones at two ends of a finish have two printers,
and a demo printer picked for a practice race does not follow anybody into the real one. A race
opened here for the first time **prints nothing** until a printer is chosen for it — the
browser's dialog included, which is a choice of its own (`BROWSER_PRINTER`, since 0.8.54): one
dialog per card read interrupts a desk that never asked for paper. "Also on
the screen" is kept the same way; the demo printer's mute stays per browser. It is remembered by
**address**, not name — every one of these is called "BlueTooth Printer", and the address is also
stable across re-pairing.

**Whether a card read prints at all belongs to the event**, stored and replicated
(`print/autoPrint.ts`).

**A demo printer, on the screen** (`print/demoPrinter.ts`), chosen like any other and offered on
every surface. It is handed the same ESC/POS bytes a thermal printer would be and reads them
back — alignment, size, emphasis, the code page, the QR store — into a strip of paper in the
corner of the screen. For practice events, training and trying a layout with nothing plugged
in; reading the bytes rather than drawing the slip again is what keeps the screen and the roll
from disagreeing. A slip tears itself off after five seconds, shown as a ring emptying round
its ✕, and waits while the pointer or focus is on it or the tab is hidden. A toolbar in the
same corner, there whenever the demo printer is chosen, mutes it: slips still print — the bar
stays green, automatic printing runs — and none is shown. Its list keeps every slip this page
printed, muted or not, in memory only (a reload clears it), and puts one back on the screen
with a click. With a real printer chosen, a switch in the printer dialog sends every slip to
the screen as well (`isDemoMirrored`): the screen's copy first, so it is there even when the
real printer fails, and whichever way the real one goes — its bytes or the browser's dialog.
The tray is drawn only while a card-reading screen is open (`useDemoPrinterHere` in
`RoundReads`): a television, a printed sheet or the start check has no use for it.

**The printer is asked about its paper (Android).** Before a slip the plugin sends ESC/POS
`DLE EOT 4` (paper sensors) and `DLE EOT 1` (online), and after it the paper again. An answer
counts only if its fixed bits are right (`b & 0x93 == 0x12`), and a printer that does not
answer within 500 ms is *unknown*, never refused. Out of paper or offline refuses the slip with
that reason, so the printer pill goes red; out of paper after the slip says the slip lost its
end; the near-end sensor prints and turns the pill amber, with "the paper is running out" on the
printer card. Not yet tried on the MINI58 or a SPORTident printer. **On Windows** the spooler is
asked instead (`GetPrinter` level 2), **as advice only**: paper out, jam, cover open, offline,
error or "use printer offline" are logged and the slip is sent anyway, because Windows marks a
USB receipt printer offline or in error when it is fine (off at boot, replugged), and a slip
refused on that word would be lost while the printer worked. Many receipt drivers report
nothing, which reads as fine. Both lists
put a printer naming itself SPORTident first, and on Android then anything whose Bluetooth
class is a printer.

**A printer that drops á and é** numbers its code pages differently from the MINI58 (where
CP852 is `ESC t 18`), or lacks CP852 altogether. The printer card's "Print the code-page test"
starts with a line in **UTF-8** — e, which needs no code page; the PT-210 is such a printer, and
on it a byte that is not valid UTF-8 swallows the rest of its line — then for each number 0–59
one line per single-byte encoding: a CP852, b Windows-1250 (c ISO-8859-2 gives the same bytes
for Hungarian), d CP850 (no ő or ű: they print as ö and ü). The encoding and, for a single-byte
one, the number are chosen there and kept per device (`escpos.chosenEncoding`,
`chosenCodePage`); with UTF-8 the number is hidden and no `ESC t` is sent. A printer set up otherwise also gets `FS .` at the start of every slip, which takes a printer sold
for the Chinese market out of double-byte mode, where bytes above 0x7F vanish. A printer on the
defaults (CP852 at 18) gets exactly the bytes it always got.

**Three printer lists, one order.** An organisation and a user each register printers too
(*Printers & slips* on the organisation's pages, *Profile → Printing*), with the same columns as
the deployment's list below plus a **Bluetooth address**. A slip's printer is looked up by address
first at every level (organisation, user, deployment), then by name level by level, the longest
name match within a level (`printerProfileMatch.profileFor`); the printer card's "Automatic" says
which level answered. A device's own choice in the printer card still beats all of them. The
organisation is the one the person printing chose; see PRINT_TEMPLATES.md, *Whose slip it is*.

**The printer list.** What a model needs can be said once for the deployment: super-admin →
Printers (`steel_event::printer_profiles`, `GET /api/printer-profiles` for anybody,
`PUT /api/super-admin/printer-profiles` for administrators, steel_online only). Each row is a
part of the printer's name — letters and digits, case aside, so `PT-210` matches `PT210L_318B`;
the longest match wins — with an encoding, for a single-byte one a code page, and whether it has a **cutter**: one without
(a tear bar only, like the PT-210) is sent no cut command, which such printers take as a further
feed to where a cutter would be — a centimetre or two of blank roll under every slip. The name is
the key because it is the one thing every path sees: a Web Bluetooth device id is random per
browser. A slip uses the device's own choice, then the list's entry for the chosen printer's
name, then CP852 at 18 (`escpos.chosenEncoding`, `printerProfileMatch.ts`); the printer card
shows the list's answer as "Automatic". Every page fetches the list from the cloud when the
printer card is open and keeps it, so a venue offline uses the last copy; a browser that never
reached it knows the PT-210 (UTF-8), as does a deployment whose list nobody has saved.

**A BLE printer from the apps.** A Bluetooth LE printer such as the PT-210 needs no pairing and
gets no Windows printer queue, so both apps drive one themselves: "Bluetooth LE printer…" in the
printer picker (`can.findBluetoothLePrinters`) opens a search (`BleSearchDialog`, the window
command `scan_ble_printers`) listing every device nearby — those advertising a printer service
or a printer's name first, the rest behind "Every device", nameless ones by address — and the one
chosen is remembered as `ble:{id}` like any printer. On the desktop the radio is btleplug
(`steel_app/src/ble_printer.rs`), on Android the print plugin's `BleWriter`
(`tauri-plugin-bt-print`), beside its classic-Bluetooth printing to paired printers. Both follow
the browser's rules (below) for which characteristic to write and in what chunks, keep the
connection between slips and **let it go a quarter of an hour after the last** (a BLE printer advertises only
while nothing holds it, so a connection kept for ever hid it from every other device and search;
the search lists the ones the app holds, marked connected), and make it again at the next slip — on the desktop through one kept adapter, so a printer seen
once is reconnected without a search, and a search that is needed stops the moment it appears. The ordinary printer list never
searches, so it opens at once. Every desktop Bluetooth step has a ten-second limit and is logged
under `ble_printer` (`%APPDATA%\hu.dornyayse.steel\logs\steel_app.log` on Windows); every
Android step waits for its own GATT callback, with a limit.

**A search that finds nothing at all** — the apps' and Chrome's alike, often after a few
devices showed for a moment following a Bluetooth restart — is the radio, not steel: a laptop's
one Bluetooth radio busy with a high-rate device (a DualSense controller was the case found,
Bluetooth audio is another) has no time left to hear Bluetooth LE adverts. Disconnect it to
search; a printer already chosen keeps its own connection slots, though a race-day laptop is
better without such devices. The desktop search logs the adapter and its state, so "switched
off" and "on but hearing nothing" are told apart.

**From a browser with no app (Web Bluetooth).** A BLE thermal printer can be driven by the page
itself: "Bluetooth printer, from this browser" in the picker, then "Connect a printer" (a click,
once; a reloaded page connects it again by itself where the browser keeps the permission, and
the printer pill is amber while it is not connected). The same ESC/POS bytes as
the apps. Classic-only (SPP)
printers do not appear there.

**From a browser, the other two ways** (0.12.0, untried on hardware), beside Web Bluetooth and
with the same bytes — `print/pagePrinter.ts` names the three and sends to whichever is chosen;
they share one connection state and one set of controls (`BluetoothPrinterControls`).

- **Web Serial** (`print/webSerialPrinter.ts`): a printer the system shows as a serial port — a
  paired **Bluetooth Classic** one, which nothing else in a browser reaches, or one whose driver
  makes a COM port. The only browser route on Windows. The site may reopen a port it was given,
  so a reload reconnects with no click; the port's speed is chosen beside Connect.
- **WebUSB** (`print/webUsbPrinter.ts`): a printer of the USB printer class on a cable, on
  Android, Linux, macOS and ChromeOS. Not offered on Windows, whose driver keeps the device.
- **Whose port is whose** (`lib/serialPorts.ts`): the station and the printer both reopen ports
  by themselves, and a browser says nothing of what is on one. The printer's port is remembered
  by its signature; the station never opens it, and the printer never takes a station's.

**A printer on a cable, without a queue** (0.12.0, untried on hardware). A printer of the USB
printer class takes raw bytes on one bulk endpoint, so the app writes the slip to it directly:

- **Android**: `tauri-plugin-si-usb` (`listPrinters`, `printUsb`) — beside the station, because
  what it needs is that plugin's: the USB manager and the permission dialogue, asked once per
  printer. A phone has one socket, so a station and a printer together need an OTG hub.
- **Linux and macOS**: `steel_app/src/usb_printer.rs`, through `nusb`. On Linux the user needs
  access to the device (the `lp` group or a udev rule) and the kernel's `usblp` is detached for
  the length of a slip.
- **Windows** stays with the spooler's queue (`windows_printers`): the driver owns the device.

Either is listed first in `list_printers`, as `usb:{vendor}:{product}` so a remembered printer
is found again after the cable was pulled, and `print_bytes` sends to it like any other. The
paper's state is `unknown`: nothing is read back. A printer that is a serial chip behind USB
(some cheap ones) is not of the printer class and is not listed.

## Still open

- **A logo block.** A thermal printer wants a 1-bit bitmap at the paper's pixel width (384 px at
  58 mm, 576 px at 80 mm). Whether the event supplies a PNG that steel dithers or a pre-made
  monochrome bitmap is a decision for when the block is built.
- **A TM-T20 over USB on Windows** installs as a printer queue, so raw bytes go through the
  spooler's passthrough rather than to a device path. That is the path `windows_printers` takes;
  it has not been exercised against an Epson.
- **Bluetooth on the desktop** — a serial profile, so probably the same path as Android's, but
  unverified.
- **Printing from a browser with no app**, and printing on macOS, iOS and Linux — researched, not
  built.

## Sources

- [SPORTident printer](https://docs.sportident.com/products/accessories/sportident-printer)
