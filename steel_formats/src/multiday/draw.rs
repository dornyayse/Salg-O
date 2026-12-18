//! **The order a class leaves in**, and keeping club-mates apart. Who gets which minute is
//! [`super::start_list`]'s; this is only about before and after. Pure, and the same seed gives
//! the same order. `docs/COMPETITION_SETUP.md`, *Draws*.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::Request;
use crate::helpers::{field, integer, shuffle, text, trimmed};

/// The red group: at most this many, and at most a third of the field (B A.3.3.2).
const RED_GROUP: usize = 15;
/// Below this many entries a class has no red group.
const RED_GROUP_FROM: usize = 10;
/// The world ranking's share of the field starts after the red group.
const WORLD_RANKED: i64 = 200;

/// Which clubs count as one: each by its name, and the clubs an organiser linked by the first of
/// them (`club_links`). A runner without a club is nobody's club-mate.
pub struct Clubs {
    linked: HashMap<String, String>,
}

impl Clubs {
    pub fn of(request: &Request<'_>) -> Self {
        let mut linked = HashMap::new();
        for link in request.data.get("club_links") {
            let names: Vec<String> = link
                .get("clubs")
                .and_then(Value::as_array)
                .map(|clubs| clubs.iter().map(|c| club_key(&text(c))).filter(|c| !c.is_empty()).collect())
                .unwrap_or_default();
            // A club in two links joins them both.
            let Some(first) = names.iter().find_map(|n| linked.get(n)).or(names.first()).cloned() else { continue };
            for name in names {
                linked.insert(name, first.clone());
            }
        }
        Self { linked }
    }

    /// Empty for nobody's: a runner without a club, a spare place.
    pub fn club(&self, competitor: &Value) -> String {
        let own = club_key(&trimmed(competitor, "club"));
        self.linked.get(&own).cloned().unwrap_or(own)
    }
}

/// A club's name as it is compared: case and spacing are typing.
pub fn club_key(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// `order` with no two club-mates one after another, where that can be done, and the number of
/// places it could not. `before` is the club of whoever leaves just ahead of it on the same
/// course.
///
/// Each place goes to the next runner in the drawn order who is not a club-mate of the last —
/// the insertion the IOF describes (12.7) — unless one club has more left than can still be
/// parted, which then goes first.
pub fn apart<'a>(order: Vec<&'a Value>, clubs: &Clubs, before: Option<&str>) -> (Vec<&'a Value>, usize) {
    let mut rest: Vec<(String, &Value)> = order.into_iter().map(|c| (clubs.club(c), c)).collect();
    let mut last = before.unwrap_or_default().to_owned();
    let mut out = Vec::with_capacity(rest.len());
    let mut together = 0;
    while !rest.is_empty() {
        let mut left: HashMap<&str, usize> = HashMap::new();
        for (club, _) in &rest {
            if !club.is_empty() {
                *left.entry(club).or_default() += 1;
            }
        }
        let crowded = left
            .iter()
            .find(|(club, n)| **club != last && **n * 2 > rest.len())
            .map(|(club, _)| (*club).to_owned());
        let mate = |club: &str| !club.is_empty() && club == last;
        let at = match &crowded {
            Some(club) => rest.iter().position(|(c, _)| c == club),
            None => rest.iter().position(|(c, _)| !mate(c)),
        };
        if at.is_none() {
            together += 1;
        }
        let (club, competitor) = rest.remove(at.unwrap_or(0));
        out.push(competitor);
        last = club;
    }
    (out, together)
}

/// Parallel heats that take turns — one of each, in the order of the heats — each drawn so that
/// club-mates do not follow one another in it, nor, where the heats run one course
/// (`one_course`), from one heat to the next.
///
/// Built a start at a time, like [`apart`], and drawn again where that leaves two together: the
/// last few of one heat may have nobody else to go between them. The best of the draws is kept.
pub fn taking_turns<'a>(
    heats: &[Vec<&'a Value>],
    clubs: &Clubs,
    one_course: bool,
    before: Option<&str>,
    seed: i64,
) -> Vec<Vec<&'a Value>> {
    let mut best: Option<(usize, Vec<Vec<&Value>>)> = None;
    for attempt in 0..60 {
        let mut left: Vec<Vec<(String, &Value)>> = heats
            .iter()
            .enumerate()
            .map(|(h, heat)| {
                shuffle(heat.clone(), seed + h as i64 + attempt * 7_919).into_iter().map(|c| (clubs.club(c), c)).collect()
            })
            .collect();
        let mut out: Vec<Vec<&Value>> = vec![Vec::new(); heats.len()];
        let mut last_in: Vec<String> = vec![String::new(); heats.len()];
        let mut last = before.unwrap_or_default().to_owned();
        let mut together = 0;
        while left.iter().any(|heat| !heat.is_empty()) {
            for h in 0..left.len() {
                if left[h].is_empty() {
                    continue;
                }
                let mates = |club: &str| {
                    let follows = |other: &str| !club.is_empty() && club == other;
                    usize::from(follows(&last_in[h])) + usize::from(one_course && follows(&last))
                };
                let many = |club: &str| left[h].iter().filter(|(c, _)| c == club && !c.is_empty()).count();
                // Nobody's club-mate first, and of those the club with the most still to place.
                let at = (0..left[h].len())
                    .min_by_key(|i| (mates(&left[h][*i].0), std::cmp::Reverse(many(&left[h][*i].0) * 2 / (left[h].len() + 1)), *i))
                    .unwrap_or(0);
                together += mates(&left[h][at].0);
                let (club, runner) = left[h].remove(at);
                out[h].push(runner);
                last_in[h] = club.clone();
                last = club;
            }
        }
        if best.as_ref().is_none_or(|(least, _)| together < *least) {
            best = Some((together, out));
        }
        if together == 0 {
            break;
        }
    }
    best.map(|(_, out)| out).unwrap_or_default()
}

/// The championship order of a middle or long distance (B A.3.3.2): the field, then the red group —
/// the best ranked — and the world's top two hundred last, drawn within each. A small class, or one
/// nobody is ranked in, is only drawn.
pub fn red_group<'a>(field_in: &[&'a Value], seed: i64) -> Vec<&'a Value> {
    let rank = |c: &Value, key: &str| c.get(key).and_then(integer).filter(|r| *r > 0);
    let drawn = shuffle(field_in.to_vec(), seed);
    if field_in.len() < RED_GROUP_FROM {
        return drawn;
    }
    let (world, rest): (Vec<&Value>, Vec<&Value>) =
        drawn.into_iter().partition(|c| rank(c, "world_ranking").is_some_and(|r| r <= WORLD_RANKED));
    let mut ranked: Vec<&Value> = rest.iter().copied().filter(|c| rank(c, "ranking").is_some()).collect();
    ranked.sort_by_key(|c| rank(c, "ranking"));
    ranked.truncate(RED_GROUP.min(field_in.len() / 3));
    let red: std::collections::HashSet<String> = ranked.iter().map(|c| field(c, "id")).collect();
    let (red, others): (Vec<&Value>, Vec<&Value>) = rest.into_iter().partition(|c| red.contains(&field(c, "id")));
    others.into_iter().chain(red).chain(world).collect()
}

/// Which time block each club starts in (V 8.1 g), so everybody from one club leaves inside one:
/// the largest clubs dealt first, each to the emptiest block. Somebody without a club evens the
/// blocks out.
pub fn blocks(runners: &[&Value], clubs: &Clubs, count: usize, seed: i64) -> HashMap<String, usize> {
    let mut sizes: Vec<(String, usize)> = Vec::new();
    for competitor in shuffle(runners.to_vec(), seed) {
        let club = match clubs.club(competitor) {
            none if none.is_empty() => alone(competitor),
            club => club,
        };
        match sizes.iter_mut().find(|(c, _)| *c == club) {
            Some((_, n)) => *n += 1,
            None => sizes.push((club, 1)),
        }
    }
    sizes.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let mut filled = vec![0usize; count.max(1)];
    sizes
        .into_iter()
        .map(|(club, n)| {
            let block = (0..filled.len()).min_by_key(|b| filled[*b]).unwrap_or(0);
            filled[block] += n;
            (club, block)
        })
        .collect()
}

/// The block of one runner.
pub fn block_of(competitor: &Value, clubs: &Clubs, blocks: &HashMap<String, usize>) -> usize {
    let club = clubs.club(competitor);
    blocks.get(if club.is_empty() { alone(competitor) } else { club }.as_str()).copied().unwrap_or(0)
}

fn alone(competitor: &Value) -> String {
    format!("#{}", field(competitor, "id"))
}

/// A ranking read from a table — CSV or pasted from a spreadsheet — matched onto the entries: what
/// to write (`ranking` or `world_ranking`) and who in it is not entered, or not one person here.
///
/// A column whose heading is a rank (`hely`, `rank`, `#`…) is the rank, else the row's place in the
/// file; people are matched by a register or IOF id where there is one, then by name — with the
/// birth year where both sides have it.
pub fn read_ranking(request: &Request<'_>) -> anyhow::Result<Value> {
    let input = request.input_object();
    let table = input.get("text").map(text).unwrap_or_default();
    let into = match input.get("list").map(text).as_deref() {
        Some("world") => "world_ranking",
        _ => "ranking",
    };
    let mut lines = table.lines().filter(|l| !l.trim().is_empty());
    let head = lines.next().unwrap_or_default();
    let mark = [';', '\t', ','].into_iter().max_by_key(|m| head.matches(*m).count()).unwrap_or(';');
    let cells = |line: &str| -> Vec<String> { line.split(mark).map(|c| c.trim().trim_matches('"').trim().to_owned()).collect() };
    let heading: Vec<String> = cells(head).iter().map(|h| fold(h)).collect();
    let column = |names: &[&str]| heading.iter().position(|h| names.iter().any(|n| h == n));
    let Some(name) = column(&["nev", "name", "versenyzo", "full name"]).or_else(|| column(&["last name", "vezeteknev"])) else {
        anyhow::bail!("the first line has to name the columns, with one called Name or Név");
    };
    let given = column(&["first name", "keresztnev"]);
    let rank = column(&["hely", "helyezes", "rank", "rang", "wr", "#", "place", "ranglista"]);
    let id = column(&["id", "azonosito", "nyilvantartasi szam", "mtfsz", "iof id", "kod"]);
    let born = column(&["szuletesi ev", "szul", "szul. ev", "birth year", "yob", "ev"]);

    let entries: Vec<&Value> = request.data.get("competitors").iter().filter(|c| !super::is_vacant(c)).collect();
    let mut write = Vec::new();
    let mut operations = Vec::new();
    let mut unknown = Vec::new();
    for (at, line) in lines.enumerate() {
        let row = cells(line);
        let cell = |i: Option<usize>| i.and_then(|i| row.get(i)).map(String::as_str).unwrap_or_default();
        let full = [cell(Some(name)), cell(given)].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
        let placed = cell(rank).trim_end_matches('.').parse::<i64>().unwrap_or(at as i64 + 1);
        let by_id: Vec<&&Value> = match cell(id) {
            "" => Vec::new(),
            given => entries
                .iter()
                .filter(|e| ["register_id", "person_id"].iter().any(|f| trimmed(e, f) == given))
                .collect(),
        };
        let same = |a: &str, b: &str| fold(a) == fold(b);
        let reversed = |n: &str| n.split_once(' ').map(|(a, b)| format!("{b} {a}")).unwrap_or_default();
        let mut found = if by_id.is_empty() {
            entries.iter().filter(|e| same(&field(e, "name"), &full) || same(&reversed(&field(e, "name")), &full)).collect()
        } else {
            by_id
        };
        let year = cell(born);
        if found.len() > 1 && !year.is_empty() {
            found.retain(|e| trimmed(e, "birth_year").is_empty() || trimmed(e, "birth_year") == year);
        }
        match found.as_slice() {
            [] => unknown.push(full),
            // One person entered twice, for two rounds say, is ranked in both.
            many if many.iter().all(|e| same(&field(e, "name"), &field(many[0], "name"))) => {
                for entry in many {
                    let mut doc = (***entry).clone();
                    doc[into] = json!(placed);
                    operations.push(json!({ "op": "update", "plugin_id": "multiday", "collection": "competitors",
                                            "id": field(entry, "id"), "doc": doc }));
                    write.push(json!({ "id": field(entry, "id"), "name": field(entry, "name"), "rank": placed }));
                }
            }
            _ => unknown.push(full),
        }
    }
    Ok(json!({ "field": into, "ranked": write, "unknown": unknown.len(), "operations": operations }))
}

/// Text as a heading or a name is compared: no case, no accents, single spaces.
fn fold(given: &str) -> String {
    let plain: String = given
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'ä' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' | 'ö' | 'ő' => 'o',
            'ú' | 'ü' | 'ű' => 'u',
            other => other,
        })
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runners(clubs: &str) -> Vec<Value> {
        clubs.chars().enumerate().map(|(i, c)| json!({ "id": i.to_string(), "club": c.to_string() })).collect()
    }

    fn none() -> Clubs {
        Clubs { linked: HashMap::new() }
    }

    fn line(order: &[&Value]) -> String {
        order.iter().map(|c| field(c, "club")).collect()
    }

    #[test]
    fn club_mates_are_parted_whenever_they_can_be() {
        let clubs = none();
        // Every arrangement of seven runners over three clubs.
        for n in 0..3usize.pow(7) {
            let given: String = (0..7).map(|i| ['a', 'b', 'c'][n / 3usize.pow(i) % 3]).collect();
            let field_in = runners(&given);
            let (order, together) = apart(field_in.iter().collect(), &clubs, None);
            assert_eq!(order.len(), 7);
            let most = ['a', 'b', 'c'].iter().map(|c| given.matches(*c).count()).max().unwrap();
            let side_by_side = line(&order).as_bytes().windows(2).filter(|w| w[0] == w[1]).count();
            assert_eq!(side_by_side, together, "{given} said {together}");
            assert_eq!(side_by_side, (2 * most).saturating_sub(8), "{given} -> {}", line(&order));
        }
    }

    #[test]
    fn the_class_before_on_the_same_course_counts_and_a_drawn_order_is_kept_where_it_can_be() {
        let field_in = runners("abcd");
        let refs: Vec<&Value> = field_in.iter().collect();
        assert_eq!(line(&apart(refs.clone(), &none(), None).0), "abcd", "nothing to part, nothing moved");
        assert_eq!(line(&apart(refs, &none(), Some("a")).0), "bacd");
    }

    #[test]
    fn linked_clubs_are_one_and_no_club_is_nobodys() {
        let clubs = Clubs { linked: [("a".to_owned(), "a".to_owned()), ("b".to_owned(), "a".to_owned())].into() };
        let field_in = runners("abcd");
        assert_eq!(line(&apart(field_in.iter().collect(), &clubs, None).0), "acbd");
        let nobodys = runners("   ");
        assert_eq!(apart(nobodys.iter().collect(), &none(), None).1, 0);
    }

    #[test]
    fn the_red_group_starts_after_the_field_and_the_world_ranked_last() {
        let field_in: Vec<Value> = (0..30)
            .map(|i| match i {
                0..=19 => json!({ "id": i.to_string(), "ranking": i + 1 }),
                20 => json!({ "id": "20", "world_ranking": 40, "ranking": 21 }),
                21 => json!({ "id": "21", "world_ranking": 400 }),
                _ => json!({ "id": i.to_string() }),
            })
            .collect();
        let order = red_group(&field_in.iter().collect::<Vec<_>>(), 7);
        assert_eq!(field(order[29], "id"), "20");
        let red: std::collections::HashSet<i64> = order[19..29].iter().map(|c| c["ranking"].as_i64().unwrap()).collect();
        assert_eq!(red, (1..=10).collect(), "a third of thirty, the best ranked");
        assert_eq!(order.len(), 30);
        assert_eq!(red_group(&field_in.iter().take(9).collect::<Vec<_>>(), 7).len(), 9);
    }

    #[test]
    fn a_club_starts_in_one_block_and_the_blocks_are_even() {
        let field_in = runners("aaaaaabbbbccccdddee  ");
        let refs: Vec<&Value> = field_in.iter().collect();
        let of = blocks(&refs, &none(), 2, 3);
        let mut filled = [0usize; 2];
        for c in &refs {
            filled[block_of(c, &none(), &of)] += 1;
        }
        assert!(filled[0].abs_diff(filled[1]) <= 1, "{filled:?}");
    }
}
