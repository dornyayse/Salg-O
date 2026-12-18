# Salg-O

**Orienteering event organiser from Salgótarjáni Dornyay SE.** Entries, start lists, start
management, SPORTident card readout with slip printing, and results — for a single race or a
series, free.

**→ [salg-o.hu](https://salg-o.hu)**

*Tájfutóverseny rendező a Salgótarjáni Dornyay SE-től — [salg-o.hu](https://salg-o.hu).*

## What it is

- **On the web** at [salg-o.hu](https://salg-o.hu): organise a race, take entries, publish
  results.
- **The Windows and Android apps** are the machine at the finish: a SPORTident station and a
  slip printer plug into it, it runs the race with or without internet, and phones at the
  venue connect to it over the local network. Downloads are on the website.
- Online, entirely local, or a hybrid of the two.

The code calls itself **steel** (its first name); the product is Salg-O.

## The repository

| | |
|---|---|
| `steel_ui` | the frontend (React), served by the cloud and by the apps |
| `steel_online` | the cloud server |
| `steel_app` | the desktop and Android app (Tauri) |
| `steel_event`, `steel_core`, `steel_db` | events, change tracking, storage |
| `steel_formats` | the competition formats and their results |
| `steel_si` | SPORTident stations: the protocol, serial, HID and USB |
| `tauri-plugin-*` | the Android side of the station, printing, background running and updates |

Start with [`CLAUDE.md`](CLAUDE.md), which maps the rest, and [`docs/`](docs) for each part.
`scripts/dev-stack.sh` runs the cloud locally.

## Licence

[MIT](LICENSE), © Salgótarjáni Dornyay SE.

The licence covers this code. The names and logos of other organisations that appear in it —
SPORTident, MTFSZ, the IOF and others — belong to them and are used only to refer to them.
The open-source packages Salg-O is built from, with their licences, are listed in
[`steel_ui/public/third-party-licenses.txt`](steel_ui/public/third-party-licenses.txt) and on
the site's `/licenses` page (`npm run third-party` rewrites the list).

The licence covers the code. The name **Salg-O** and its logo belong to the club: a fork is
welcome, under a name of its own.

SPORTident is a trademark of SPORTident GmbH. This project is not affiliated with it, and
contains none of its software.
