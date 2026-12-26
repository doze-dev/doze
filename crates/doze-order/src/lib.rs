//! Sorting a list, and building a sorted map, with one compiled sort for all of doze.
//!
//! The standard library compiles its stable sort again for each element type and each closure (about 4 KB on x86-64),
//! and `collect()` into a `BTreeMap` sorts too, so each iterator a map was built from brought a sort of its own: 166
//! copies, 574 KB of the command line in December 2026 (docs/port/weight/2026-12-25-one-sort.md). Doze's lists
//! are short, so what counts is the size of the code. Here the sort orders positions, which are one type for every list,
//! and a map is filled by inserting.
//!
//! `sort()` and `collect()` into a `BTreeSet` are the same again: [`Order::order`] and [`Distinct::distinct`].
//!
//! The results are those of the standard library: the sorts are stable, and of two equal keys a map keeps the later
//! value.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

/// Sorting in place, as `sort_by` and `sort_by_key` do.
pub trait Order<T> {
    /// Sorts, as `sort` and `sort_unstable` do.
    fn order(&mut self)
    where
        T: Ord,
    {
        self.order_by(T::cmp);
    }

    /// Sorts by a comparison. Equal elements keep their order.
    fn order_by(&mut self, compare: impl FnMut(&T, &T) -> Ordering);

    /// Sorts by a key. Elements with equal keys keep their order.
    fn order_by_key<K: Ord>(&mut self, key: impl FnMut(&T) -> K);
}

impl<T> Order<T> for [T] {
    fn order_by(&mut self, mut compare: impl FnMut(&T, &T) -> Ordering) {
        let mut from = positions(self.len(), &mut |a, b| match (self.get(a), self.get(b)) {
            (Some(a), Some(b)) => compare(a, b),
            _ => Ordering::Equal,
        });
        settle(&mut from, &mut |a, b| self.swap(a, b));
    }

    fn order_by_key<K: Ord>(&mut self, mut key: impl FnMut(&T) -> K) {
        self.order_by(|a, b| key(a).cmp(&key(b)));
    }
}

/// Collecting pairs into a sorted map.
pub trait Keyed<K, V>: Iterator<Item = (K, V)> + Sized {
    /// The pairs as a map, as `collect()` makes it.
    fn keyed(self) -> BTreeMap<K, V>
    where
        K: Ord,
    {
        let mut map = BTreeMap::new();
        for (key, value) in self {
            map.insert(key, value);
        }
        map
    }
}

impl<K, V, I: Iterator<Item = (K, V)>> Keyed<K, V> for I {}

/// Collecting pairs into a sorted map, up to the first error.
pub trait TryKeyed<K, V, E>: Iterator<Item = Result<(K, V), E>> + Sized {
    /// The pairs as a map, or the first error, as `collect()` makes it.
    ///
    /// # Errors
    ///
    /// The first error the iterator yields.
    fn try_keyed(self) -> Result<BTreeMap<K, V>, E>
    where
        K: Ord,
    {
        let mut map = BTreeMap::new();
        for pair in self {
            let (key, value) = pair?;
            map.insert(key, value);
        }
        Ok(map)
    }
}

impl<K, V, E, I: Iterator<Item = Result<(K, V), E>>> TryKeyed<K, V, E> for I {}

/// Collecting values into a sorted set.
pub trait Distinct<T>: Iterator<Item = T> + Sized {
    /// The values as a set, as `collect()` makes it.
    fn distinct(self) -> BTreeSet<T>
    where
        T: Ord,
    {
        let mut set = BTreeSet::new();
        for value in self {
            set.insert(value);
        }
        set
    }
}

impl<T, I: Iterator<Item = T>> Distinct<T> for I {}

/// For each place in the sorted list, the position its element is at now.
fn positions(len: usize, compare: &mut dyn FnMut(usize, usize) -> Ordering) -> Vec<usize> {
    let mut from: Vec<usize> = (0..len).collect();
    from.sort_by(|a, b| compare(*a, *b));
    from
}

/// Moves each element to its place with swaps, one cycle of the order at a time.
fn settle(from: &mut [usize], swap: &mut dyn FnMut(usize, usize)) {
    for start in 0..from.len() {
        let mut place = start;
        while let Some(next) = from.get_mut(place).map(|at| std::mem::replace(at, place)) {
            if next == start {
                break;
            }
            swap(place, next);
            place = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lists of every shape that matters: each length to 40, with many equal keys and with few.
    fn lists() -> impl Iterator<Item = Vec<(u32, usize)>> {
        let mut seed = 7_u32;
        (0..400).map(move |n| {
            (0..n % 41)
                .map(|at| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    ((seed >> 16) % (1 + n as u32 / 10), at)
                })
                .collect()
        })
    }

    #[test]
    fn a_list_sorts_as_the_standard_library_sorts_it() {
        for list in lists() {
            let (mut ours, mut theirs) = (list.clone(), list.clone());
            ours.order_by_key(|(key, _)| *key);
            theirs.sort_by_key(|(key, _)| *key);
            assert_eq!(ours, theirs, "{list:?}");
            ours.order();
            theirs.sort();
            assert_eq!(ours, theirs, "{list:?}");
            ours.order_by(|a, b| b.0.cmp(&a.0));
            theirs.sort_by_key(|(key, _)| std::cmp::Reverse(*key));
            assert_eq!(ours, theirs, "{list:?}");
        }
    }

    #[test]
    fn a_map_is_the_one_collect_makes() {
        for list in lists() {
            let theirs: BTreeMap<_, _> = list.iter().copied().collect();
            assert_eq!(list.iter().copied().keyed(), theirs, "{list:?}");
        }
    }

    #[test]
    fn a_set_is_the_one_collect_makes() {
        for list in lists() {
            let keys = || list.iter().map(|(key, _)| *key);
            assert_eq!(keys().distinct(), keys().collect(), "{list:?}");
        }
    }

    #[test]
    fn a_map_stops_at_the_first_error() {
        let pairs = |bad: &[u8]| {
            (0..5_u8)
                .map(|n| {
                    if bad.contains(&n) {
                        Err(n)
                    } else {
                        Ok((n, ()))
                    }
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(pairs(&[3, 4]).into_iter().try_keyed(), Err(3));
        assert_eq!(pairs(&[]).into_iter().try_keyed().map(|m| m.len()), Ok(5));
    }
}
