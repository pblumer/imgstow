//! Grouping of perceptual hashes (LIB-03.5, ADR 0039): every pair of hashes
//! at most `threshold` bits apart ends up in the same group (single linkage).
//!
//! Multi-index hashing keeps this exact without comparing every pair: the 64
//! bits are split into four 16-bit blocks; two hashes at most `t` bits apart
//! differ in at most `t / 4` bits in at least one block (pigeonhole). Each
//! hash is therefore compared only with hashes that share a block value within
//! that radius.

use std::collections::HashMap;

/// The largest supported threshold (two bits per block).
pub const MAX_THRESHOLD: u32 = 11;

/// Groups of indices into `hashes` (each with at least two members), every
/// group sorted, groups in order of their first member.
pub fn cluster(hashes: &[u64], threshold: u32) -> Vec<Vec<usize>> {
    let threshold = threshold.min(MAX_THRESHOLD);
    let radius = threshold / 4;
    // Identical hashes are grouped directly and indexed once.
    let mut distinct: Vec<u64> = Vec::new();
    let mut slot_of: HashMap<u64, usize> = HashMap::with_capacity(hashes.len());
    let mut slots = Vec::with_capacity(hashes.len());
    for &hash in hashes {
        let slot = *slot_of.entry(hash).or_insert_with(|| {
            distinct.push(hash);
            distinct.len() - 1
        });
        slots.push(slot);
    }
    let tables: Vec<Table> = (0..4).map(|b| Table::new(&distinct, b)).collect();
    let masks = masks(radius);
    // Pairs are found in parallel and joined afterwards.
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(16);
    let chunk = distinct.len().div_ceil(workers).max(1);
    let pairs: Vec<Vec<(u32, u32)>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..distinct.len())
            .step_by(chunk)
            .map(|start| {
                let (distinct, tables, masks) = (&distinct, &tables, &masks);
                scope.spawn(move || {
                    let mut found = Vec::new();
                    for i in start..(start + chunk).min(distinct.len()) {
                        let hash = distinct[i];
                        for (b, table) in tables.iter().enumerate() {
                            let value = block(hash, b);
                            for mask in masks {
                                for &j in table.get(value ^ mask) {
                                    if j as usize > i && distance(hash, distinct[j as usize]) <= threshold {
                                        found.push((i as u32, j));
                                    }
                                }
                            }
                        }
                    }
                    found
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
    });
    let mut sets = UnionFind::new(distinct.len());
    for (i, j) in pairs.into_iter().flatten() {
        sets.union(i as usize, j as usize);
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for (index, slot) in slots.into_iter().enumerate() {
        groups.entry(sets.find(slot)).or_default().push(index);
    }
    let mut out: Vec<Vec<usize>> = groups.into_values().filter(|g| g.len() > 1).collect();
    out.sort_unstable_by_key(|g| g[0]);
    out
}

/// Distance in bits between two hashes.
pub fn distance(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

/// Hashes by the value of one 16-bit block, as one flat list with offsets.
struct Table {
    offsets: Vec<u32>,
    items: Vec<u32>,
}

impl Table {
    fn new(hashes: &[u64], index: usize) -> Self {
        let mut offsets = vec![0u32; 65_537];
        for &hash in hashes {
            offsets[usize::from(block(hash, index)) + 1] += 1;
        }
        for v in 1..offsets.len() {
            offsets[v] += offsets[v - 1];
        }
        let mut next = offsets.clone();
        let mut items = vec![0u32; hashes.len()];
        for (i, &hash) in hashes.iter().enumerate() {
            let slot = &mut next[usize::from(block(hash, index))];
            items[*slot as usize] = i as u32;
            *slot += 1;
        }
        Self { offsets, items }
    }

    fn get(&self, value: u16) -> &[u32] {
        let v = usize::from(value);
        &self.items[self.offsets[v] as usize..self.offsets[v + 1] as usize]
    }
}

fn block(hash: u64, index: usize) -> u16 {
    (hash >> (16 * index)) as u16
}

/// All 16-bit masks with at most `radius` bits set.
fn masks(radius: u32) -> Vec<u16> {
    (0..=u16::MAX).filter(|m| m.count_ones() <= radius).collect()
}

struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.parent[a.max(b)] = a.min(b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic generator (no new dependency).
    fn random(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    fn brute_force(hashes: &[u64], threshold: u32) -> Vec<Vec<usize>> {
        let mut sets = UnionFind::new(hashes.len());
        for i in 0..hashes.len() {
            for j in i + 1..hashes.len() {
                if distance(hashes[i], hashes[j]) <= threshold {
                    sets.union(i, j);
                }
            }
        }
        let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
        for i in 0..hashes.len() {
            groups.entry(sets.find(i)).or_default().push(i);
        }
        let mut out: Vec<Vec<usize>> = groups.into_values().filter(|g| g.len() > 1).collect();
        out.sort_unstable_by_key(|g| g[0]);
        out
    }

    #[test]
    fn finds_exactly_the_pairs_a_full_comparison_finds() {
        let mut seed = 0x9e37_79b9_7f4a_7c15;
        // Families of nearby hashes (a few flipped bits) among unrelated ones.
        let mut hashes = Vec::new();
        for _ in 0..300 {
            let base = random(&mut seed);
            hashes.push(base);
            for _ in 0..(random(&mut seed) % 3) {
                let mut h = base;
                for _ in 0..(random(&mut seed) % 12) {
                    h ^= 1 << (random(&mut seed) % 64);
                }
                hashes.push(h);
            }
        }
        hashes.push(hashes[0]);
        for threshold in [0, 3, 4, 8, 11] {
            assert_eq!(
                cluster(&hashes, threshold),
                brute_force(&hashes, threshold),
                "threshold {threshold}"
            );
        }
    }

    #[test]
    fn identical_and_chained_hashes_form_one_group() {
        let a = 0u64;
        let b = 0b1111; // 4 from a
        let c = 0b1111_1111; // 4 from b, 8 from a
        assert_eq!(cluster(&[a, c, b, u64::MAX, a], 4), vec![vec![0, 1, 2, 4]]);
        assert_eq!(cluster(&[a, c], 4), Vec::<Vec<usize>>::new());
    }

    /// `cargo test --release -p imgstow-application -- --ignored --nocapture large_libraries`
    #[test]
    #[ignore = "timing on a large set; run in release"]
    fn large_libraries_are_grouped_in_seconds() {
        let mut seed = 42;
        let hashes: Vec<u64> = (0..500_000).map(|_| random(&mut seed)).collect();
        for threshold in [4, 8, 11] {
            let started = std::time::Instant::now();
            let groups = cluster(&hashes, threshold);
            eprintln!(
                "threshold {threshold}: {} groups in {:?}",
                groups.len(),
                started.elapsed()
            );
        }
    }
}
