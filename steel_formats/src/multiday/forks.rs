//! **Variations that even out inside a team.**
//!
//! Every team runs the same total (MTFSZ 20.3): over the legs that share a set of variations, each
//! team gets the same ones as every other, in an order of its own. Neighbouring teams get different
//! orders, so nobody can usefully follow the team beside them. Who gets which is `teams::balanced`.

/// The most orders worked out: past a couple of dozen, teams apart in the field repeat one.
const MOST_ORDERS: usize = 24;

/// The orders `legs` legs may run `variants` variants in, every one holding the same variants the
/// same number of times. Consecutive orders start on different variants.
pub fn balanced_orders(legs: usize, variants: usize) -> Vec<Vec<usize>> {
    if legs == 0 || variants == 0 {
        return vec![vec![0; legs]];
    }
    fn arrange(left: &mut Vec<usize>, so_far: &mut Vec<usize>, most: usize, out: &mut Vec<Vec<usize>>) {
        if out.len() >= most {
            return;
        }
        if left.is_empty() {
            out.push(so_far.clone());
            return;
        }
        let mut tried = Vec::new();
        for i in 0..left.len() {
            let next = left[i];
            if tried.contains(&next) {
                continue;
            }
            tried.push(next);
            left.remove(i);
            so_far.push(next);
            arrange(left, so_far, most, out);
            so_far.pop();
            left.insert(i, next);
        }
    }
    let all: Vec<usize> = (0..legs).map(|leg| leg % variants).collect();
    let firsts = variants.min(legs);
    let per_first: Vec<Vec<Vec<usize>>> = (0..firsts)
        .map(|first| {
            let mut left = all.clone();
            left.remove(left.iter().position(|v| *v == first).unwrap_or(0));
            let mut out = Vec::new();
            arrange(&mut left, &mut vec![first], MOST_ORDERS.div_ceil(firsts), &mut out);
            out
        })
        .collect();
    let longest = per_first.iter().map(Vec::len).max().unwrap_or(0);
    (0..longest).flat_map(|i| per_first.iter().filter_map(move |orders| orders.get(i).cloned())).collect()
}

#[cfg(test)]
mod tests {
    use super::balanced_orders;

    #[test]
    fn every_order_holds_the_same_variants_and_neighbours_differ() {
        for legs in 2..=7 {
            for variants in 2..=4 {
                let orders = balanced_orders(legs, variants);
                let sorted = |order: &Vec<usize>| {
                    let mut order = order.clone();
                    order.sort_unstable();
                    order
                };
                assert!(orders.iter().all(|o| sorted(o) == sorted(&orders[0])), "{legs} legs, {variants} variants");
                assert!(orders.len() > 1 && orders.windows(2).all(|pair| pair[0] != pair[1]));
                assert_ne!(orders[0], orders[orders.len() - 1], "the list is gone round more than once");
            }
        }
    }
}
