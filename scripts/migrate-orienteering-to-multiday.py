#!/usr/bin/env python3
"""Moves an event off the deleted `orienteering` format onto `multiday`.

`orienteering` was a second implementation of what `multiday` does — entries, courses, a
draw, a finish, a results table — and a single race is a series with one round in it. The
format is gone; the events that ran on it are not, so their documents have to be moved.

**Every difference between the two shapes is a decision, and they are all here:**

* A **round** has to exist, because everything in a series hangs off one. One is created,
  named after the event, carrying the event's zero time.
* A **course** is its own document now and owns the controls. The single race kept them on
  the class with the start box leading them, so each class's list becomes a course — with the
  leading code **dropped**, because it was the start box and a SPORTident start is a punch of
  its own kind, never a control (`docs/READING_A_CARD.md`).
* A **start row** named the start box it left from and ordered classes by id. It now names
  itself and its round, and holds the classes as a set.
* `results` is **not moved**. multiday times a round from the cards every time it is asked,
  so a stored table would be a second answer free to disagree with them.
* `start_list` and `start_punches` gain the round they belong to.

Idempotent: an event already carrying a `multiday` round is left alone, so a half-finished
run can simply be repeated.

    python3 scripts/migrate-orienteering-to-multiday.py --dry-run
    python3 scripts/migrate-orienteering-to-multiday.py --write
"""

import argparse
import json
import subprocess
import sys
import uuid

OLD = "orienteering"
NEW = "multiday"


def cli(*args: str) -> str:
    out = subprocess.run(["redis-cli", *args], capture_output=True, text=True)
    if out.returncode != 0:
        raise SystemExit(f"redis-cli failed: {out.stderr.strip()}")
    return out.stdout.strip()


def get(key: str):
    raw = cli("JSON.GET", key)
    return json.loads(raw) if raw else None


# Every namespace written into, so its key index can be dropped afterwards.
TOUCHED: set[str] = set()


def put(key: str, doc, write: bool) -> None:
    TOUCHED.add(key[: key.index("}") + 1])
    if write:
        cli("JSON.SET", key, "$", json.dumps(doc, ensure_ascii=False))


def forget_the_indexes(write: bool) -> None:
    """Drops `{ns}:__keys` for every namespace written into.

    The backend keeps an ordered index per namespace and adds to it on every write it makes
    (`ZADD {ns}:__keys`). Writing a document straight into Redis, as this does, leaves the
    index behind — and a listing believes the index, so the moved documents would be there
    and invisible, which is worse than not moving them.

    Dropping it is the supported way back: an index with no sentinel is one no build has
    declared usable, so the next listing scans, finds everything, and rebuilds it. Nobody has
    to run a step and there is no window where a listing is wrong.
    """
    for namespace in sorted(TOUCHED):
        if write:
            cli("DEL", f"{namespace}:__keys")


def namespace(slug: str, fmt: str, collection: str) -> str:
    return f"{{{slug}:plugin:{fmt}:{collection}}}"


def documents(slug: str, fmt: str, collection: str):
    """Every stored document of one collection, by key."""
    prefix = namespace(slug, fmt, collection)
    for key in cli("--scan", "--pattern", f"{prefix}:*").split("\n"):
        if not key or ":_change:" in key or key.endswith(":__keys"):
            continue
        doc = get(key)
        if isinstance(doc, dict):
            yield key, doc


def new_id() -> str:
    return uuid.uuid4().hex


def events_on_the_old_format():
    for key in cli("--scan", "--pattern", "{events}:*").split("\n"):
        if not key or ":_change:" in key or key.endswith(":__keys"):
            continue
        event = get(key)
        if isinstance(event, dict) and (event.get("schema") or {}).get("plugin_id") == OLD:
            yield key, event


def move(event_key: str, event: dict, write: bool) -> list[str]:
    slug = event["slug"]
    said: list[str] = []

    if any(True for _ in documents(slug, NEW, "stages")):
        return [f"{slug}: already moved, left alone"]

    config = (event.get("schema") or {}).get("config") or {}
    # The single race called it `race_date`; a series calls it `start_date`. Same day.
    if "race_date" in config and "start_date" not in config:
        config["start_date"] = config.pop("race_date")

    round_id = new_id()
    put(
        f"{namespace(slug, NEW, 'stages')}:{round_id}",
        {
            "id": round_id,
            "name": event.get("name") or "Race",
            "day": 1,
            "counts": True,
            "zero_time": config.get("zero_time", ""),
        },
        write,
    )
    said.append(f"{slug}: one round created")

    # Classes keep their name and their vacant places; their controls become a course.
    courses = 0
    for _, category in documents(slug, OLD, "categories"):
        controls = [str(c) for c in (category.get("controls") or [])]
        moved = {
            "id": category["id"],
            "name": category.get("name", ""),
            "vacant_places": category.get("vacant_places", 0),
        }
        put(f"{namespace(slug, NEW, 'categories')}:{category['id']}", moved, write)
        # The first code was the start box, which is not a control and has nowhere to go.
        controls = controls[1:]
        if not controls:
            continue
        course_id = new_id()
        put(
            f"{namespace(slug, NEW, 'courses')}:{course_id}",
            {
                "id": course_id,
                "stage_id": round_id,
                "name": category.get("name", ""),
                "controls": controls,
                "length_m": category.get("length_m"),
                "category_ids": [category["id"]],
            },
            write,
        )
        courses += 1
    said.append(f"{slug}: {courses} courses out of the classes' controls")

    for _, competitor in documents(slug, OLD, "competitors"):
        put(f"{namespace(slug, NEW, 'competitors')}:{competitor['id']}", competitor, write)

    # A start row named the box it left from; it names itself and its round now, and holds
    # its classes as a set rather than an ordered list of ids under another name.
    rows = 0
    for _, row in documents(slug, OLD, "start_rows"):
        put(
            f"{namespace(slug, NEW, 'start_rows')}:{row['id']}",
            {
                "id": row["id"],
                "stage_id": round_id,
                "name": row.get("start_control") or "Start",
                "offset_minutes": row.get("offset_minutes", 0),
                "interval_minutes": row.get("interval_minutes", 1),
                "category_ids": row.get("category_order") or [],
            },
            write,
        )
        rows += 1
    said.append(f"{slug}: {rows} start rows")

    for collection in ("start_list", "start_punches"):
        moved = 0
        for _, doc in documents(slug, OLD, collection):
            doc["stage_id"] = round_id
            put(f"{namespace(slug, NEW, collection)}:{doc['id']}", doc, write)
            moved += 1
        said.append(f"{slug}: {moved} {collection}")

    # `results` is deliberately not moved: a round is timed from the cards on every ask.
    event["schema"]["plugin_id"] = NEW
    event["schema"]["config"] = config
    event["plugins"] = [NEW if p == OLD else p for p in event.get("plugins", [])]
    put(event_key, event, write)
    said.append(f"{slug}: now runs {NEW}:{event['schema'].get('schema_id')}")
    return said


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="actually change anything")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()
    write = args.write and not args.dry_run

    found = list(events_on_the_old_format())
    if not found:
        print("nothing runs the old format")
        return 0
    for key, event in found:
        for line in move(key, event, write):
            print(("  " if write else "would: ") + line)
    forget_the_indexes(write)
    print(("  " if write else "would: ") + f"drop {len(TOUCHED)} key indexes, to be rebuilt on first listing")
    if not write:
        print("\nnothing was changed — pass --write")
    return 0


if __name__ == "__main__":
    sys.exit(main())
