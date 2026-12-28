//! Answers kept for the last things asked for, a slot a key and forgotten all at once: the
//! ground under the feet, the gun and what the runs of a row do of its map are asked for over
//! and over within a decision.

/// The last answers of a question by the bits of all it hangs on
#[derive(Clone)]
pub(crate) struct Recent<const N: usize, V, const SLOTS: usize = 64> {
    /// Which forgetting it is since ([`Recent::forget`]): a slot of another is empty
    since: u32,
    slots: Vec<(u32, [u32; N], V)>,
}

impl<const N: usize, V, const SLOTS: usize> Default for Recent<N, V, SLOTS> {
    fn default() -> Self {
        Self {
            since: 1,
            slots: Vec::new(),
        }
    }
}

impl<const N: usize, V: Copy, const SLOTS: usize> Recent<N, V, SLOTS> {
    pub(crate) fn forget(&mut self) {
        self.since += 1;
    }

    fn slot(key: &[u32; N]) -> usize {
        let h = key.iter().fold(0u32, |h, k| {
            (h.rotate_left(5) ^ k).wrapping_mul(0x9e37_79b9)
        });
        (h >> 16) as usize % SLOTS
    }

    pub(crate) fn get(&self, key: &[u32; N]) -> Option<V> {
        let (since, of, v) = self.slots.get(Self::slot(key))?;
        (*since == self.since && of == key).then_some(*v)
    }

    pub(crate) fn keep(&mut self, key: [u32; N], v: V) {
        if self.slots.is_empty() {
            self.slots.resize(SLOTS, (0, [0; N], v));
        }
        self.slots[Self::slot(&key)] = (self.since, key, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_its_keys_own_till_all_are_forgotten() {
        let mut r = Recent::<2, u32>::default();
        assert_eq!(r.get(&[1, 2]), None);
        for k in 0..1000 {
            r.keep([k, 2], k);
            assert_eq!(r.get(&[k, 2]), Some(k));
        }
        assert!((0..999).all(|k| r.get(&[k, 2]).is_none_or(|v| v == k)));
        r.forget();
        assert!((0..1000).all(|k| r.get(&[k, 2]).is_none()));
    }
}
