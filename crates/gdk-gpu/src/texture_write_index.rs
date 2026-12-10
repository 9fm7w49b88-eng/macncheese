//! Address lookup for CPU texture invalidations. Only addresses
//! are cached; writes and texture contents are never cached across submissions.

#[derive(Default)]
pub(crate) struct WriteIndex {
    spans: Vec<Span>,
    pub(crate) indexed_len: usize,
}

struct Span {
    first: usize,
    last: usize,
    subtree_last: usize,
    index: usize,
}

impl WriteIndex {
    pub(crate) fn new(ranges: impl IntoIterator<Item = (usize, usize)>) -> Self {
        let mut indexed_len = 0;
        let mut spans: Vec<_> = ranges
            .into_iter()
            .enumerate()
            .filter_map(|(index, (first, last))| {
                indexed_len = index + 1;
                (first < last).then_some(Span {
                    first,
                    last,
                    subtree_last: 0,
                    index,
                })
            })
            .collect();
        spans.sort_unstable_by_key(|s| s.first);
        Self::build(&mut spans);
        Self { spans, indexed_len }
    }

    // The median of each sorted slice is its root. Keep the maximum end
    // of that subtree at the root, without allocating nodes or pointers.
    fn build(spans: &mut [Span]) -> usize {
        if spans.is_empty() {
            return 0;
        }
        let mid = spans.len() / 2;
        let (left, rest) = spans.split_at_mut(mid);
        let (root, right) = rest.split_first_mut().unwrap();
        root.subtree_last = root.last.max(Self::build(left)).max(Self::build(right));
        root.subtree_last
    }

    /// Append each overlapping entry once, even if several writes touch it.
    /// Walk each subtree at most once for the whole notification batch, so
    /// many fragmented writes cannot multiply visits to long/nested aliases.
    pub(crate) fn affected(&self, ranges: &[(usize, usize)]) -> Vec<usize> {
        // Runtime notifications are already sorted/disjoint. Normalize only
        // other callers, preserving empty/reversed range semantics.
        let normalized;
        let ranges =
            if ranges.iter().any(|&(a, b)| a >= b) || ranges.windows(2).any(|w| w[0].1 > w[1].0) {
                let mut sorted: Vec<_> = ranges.iter().copied().filter(|&(a, b)| a < b).collect();
                sorted.sort_unstable();
                let mut merged: Vec<(usize, usize)> = Vec::new();
                for (a, b) in sorted {
                    match merged.last_mut() {
                        Some((_, end)) if a <= *end => *end = (*end).max(b),
                        _ => merged.push((a, b)),
                    }
                }
                normalized = merged;
                &normalized
            } else {
                ranges
            };
        let mut found = Vec::new();
        Self::visit(&self.spans, ranges, &mut found);
        found.sort_unstable();
        found
    }

    fn visit(spans: &[Span], ranges: &[(usize, usize)], found: &mut Vec<usize>) {
        if spans.is_empty() || ranges.is_empty() {
            return;
        }
        let mid = spans.len() / 2;
        let root = &spans[mid];
        let lo = ranges.partition_point(|&(_, end)| end <= spans[0].first);
        let hi = ranges.partition_point(|&(start, _)| start < root.subtree_last);
        if lo >= hi {
            return;
        }
        let ranges = &ranges[lo..hi];
        // A broad write covering this complete subtree needs no more search.
        if ranges[0].0 <= spans[0].first && ranges[0].1 >= root.subtree_last {
            found.extend(spans.iter().map(|s| s.index));
            return;
        }
        let hit = ranges.partition_point(|&(_, end)| end <= root.first);
        if ranges.get(hit).is_some_and(|&(start, _)| start < root.last) {
            found.push(root.index);
        }
        Self::visit(&spans[..mid], ranges, found);
        Self::visit(&spans[mid + 1..], ranges, found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brute(spans: &[(usize, usize)], writes: &[(usize, usize)]) -> Vec<usize> {
        spans
            .iter()
            .enumerate()
            .filter_map(|(i, &(a, b))| {
                (a < b && writes.iter().any(|&(c, d)| c < d && a < d && c < b)).then_some(i)
            })
            .collect()
    }

    #[test]
    fn nested_aliases_duplicates_gaps_and_boundaries_match_a_full_scan() {
        let spans = [
            (100, 1000),
            (200, 300),
            (200, 300),
            (400, 450),
            (500, 500),
            (0, 0),
            (usize::MAX - 2, usize::MAX),
        ];
        let index = WriteIndex::new(spans);
        assert_eq!(index.indexed_len, spans.len());
        for writes in [
            vec![],
            vec![(300, 400)],
            vec![(299, 401), (250, 260)],
            vec![(0, usize::MAX)],
            vec![(1000, 1100)],
            vec![(300, 300)],
        ] {
            assert_eq!(index.affected(&writes), brute(&spans, &writes));
        }
    }

    #[test]
    fn fragmented_writes_match_a_full_scan_with_overlapping_textures() {
        let spans: Vec<_> = (0..4096)
            .map(|i| {
                let first = (i * 7919) % 65536;
                (first, first + (i * 37) % 2048)
            })
            .collect();
        let index = WriteIndex::new(spans.iter().copied());
        for round in 0..64 {
            let writes: Vec<_> = (0..17)
                .map(|i| {
                    let first = (round * 1063 + i * 8191) % 70000;
                    (first, first + (i * 23) % 128)
                })
                .collect();
            assert_eq!(index.affected(&writes), brute(&spans, &writes));
        }
    }

    #[test]
    fn a_long_alias_and_thousands_of_writes_return_each_overlap_once() {
        let mut spans: Vec<_> = (0..32768).map(|i| (i * 128, i * 128 + 96)).collect();
        spans[0].1 = 32768 * 128;
        let index = WriteIndex::new(spans.iter().copied());
        let writes: Vec<_> = (0..4096).map(|i| (i * 1024 + 17, i * 1024 + 20)).collect();
        let expected: Vec<_> = (0..32768).filter(|i| i % 8 == 0).collect();
        assert_eq!(index.affected(&writes), expected);
        assert_eq!(
            index.affected(&[(0, usize::MAX)]),
            (0..32768).collect::<Vec<_>>()
        );
        assert!(WriteIndex::new([]).affected(&writes).is_empty());
    }

    #[test]
    #[ignore = "benchmark"]
    fn fragmented_write_lookup_measurement() {
        use std::{hint::black_box, time::Instant};
        let mut spans: Vec<_> = (0..32768).map(|i| (i * 128, i * 128 + 96)).collect();
        spans[0].1 = 32768 * 128;
        let index = WriteIndex::new(spans.iter().copied());
        let mut prefix = 0;
        let prefix: Vec<_> = spans
            .iter()
            .map(|&(_, end)| {
                prefix = prefix.max(end);
                prefix
            })
            .collect();
        let old = |writes: &[(usize, usize)]| {
            if writes.len() > 32 {
                return spans
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &(a, b))| {
                        let hit = writes.partition_point(|&(_, end)| end <= a);
                        writes
                            .get(hit)
                            .is_some_and(|&(start, _)| start < b)
                            .then_some(i)
                    })
                    .collect::<Vec<_>>();
            }
            let mut found = Vec::new();
            for &(a, b) in writes {
                let lo = prefix.partition_point(|&end| end <= a);
                let hi = spans.partition_point(|&(start, _)| start < b);
                for (i, &(_, end)) in spans[lo..hi.max(lo)].iter().enumerate() {
                    if end > a {
                        found.push(i + lo);
                    }
                }
            }
            found.sort_unstable();
            found.dedup();
            found
        };
        for count in [2, 32, 256, 4096] {
            let writes: Vec<_> = (0..count)
                .map(|i| {
                    let at = (i * (32768 / count) + 1) * 128;
                    (at + 17, at + 20)
                })
                .collect();
            let expected = old(&writes);
            let mut times = [Vec::new(), Vec::new()];
            for round in 0..7 {
                for mode in [round % 2, 1 - round % 2] {
                    let start = Instant::now();
                    for _ in 0..100 {
                        let got = if mode == 0 {
                            old(black_box(&writes))
                        } else {
                            index.affected(black_box(&writes))
                        };
                        assert_eq!(black_box(got), expected);
                    }
                    times[mode].push(start.elapsed().as_secs_f64() * 1e6 / 100.0);
                }
            }
            for t in &mut times {
                t.sort_by(f64::total_cmp);
            }
            println!(
                "texture writes {count}: previous {:.3} us, tree {:.3} us",
                times[0][3], times[1][3]
            );
        }
    }

    #[test]
    #[ignore = "benchmark"]
    fn sparse_write_lookup_measurement() {
        use std::{hint::black_box, time::Instant};
        let spans: Vec<_> = (0..32768).map(|i| (i * 128, i * 128 + 96)).collect();
        let started = Instant::now();
        let index = WriteIndex::new(spans.iter().copied());
        println!(
            "texture write index build: {:.3} ms",
            started.elapsed().as_secs_f64() * 1000.0
        );
        let writes = [
            (300 * 128 + 17, 300 * 128 + 20),
            (19000 * 128, 19000 * 128 + 30),
        ];
        let expected = brute(&spans, &writes);
        for indexed in [false, true] {
            let start = Instant::now();
            for _ in 0..2000 {
                let result = if indexed {
                    index.affected(black_box(&writes))
                } else {
                    brute(black_box(&spans), black_box(&writes))
                };
                assert_eq!(black_box(result), expected);
            }
            println!(
                "texture write lookup indexed={indexed}: {:.3} us/batch",
                start.elapsed().as_secs_f64() * 1e6 / 2000.0
            );
        }
    }
}
