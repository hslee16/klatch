//! Message ids: 26 characters of Crockford base32, a 48-bit millisecond timestamp followed by 80 bits drawn fresh
//! from the operating system's random source for every id (#1674). Sortable by time down to the millisecond,
//! unique across processes with overwhelming probability (a collision needs two ids in one millisecond to share
//! 80 random bits), no dependencies beyond `getrandom`, which the keystore already uses.
//!
//! The random part used to be 48 bits fixed per process plus a 32-bit counter, so a reader of one room learned the
//! process bits and could count up or down to the ids of messages in other rooms, and gaps in the counter leaked how
//! many messages other rooms held. Nothing orders messages by id (the room's `seq` is the order of record), so the
//! one thing given up is "ids increase within one millisecond in one process"; across milliseconds ids still sort by
//! time. Ids stored before this change keep working: they are opaque 26-character strings to every reader.

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

fn encode(mut value: u128, chars: usize) -> String {
    let mut out = vec![b'0'; chars];
    for slot in out.iter_mut().rev() {
        *slot = ALPHABET[(value & 31) as usize];
        value >>= 5;
    }
    String::from_utf8(out).expect("alphabet is ascii")
}

/// 80 fresh random bits. There is no fallback to a weaker source: an id that could be guessed is a leak, so a
/// machine with no random source stops here instead of minting one.
fn random_bits() -> u128 {
    let mut bytes = [0u8; 10];
    getrandom::fill(&mut bytes)
        .expect("the operating system has no random source; refusing to mint a guessable id");
    bytes.iter().fold(0u128, |acc, b| (acc << 8) | *b as u128)
}

pub fn new_id(now_ms: u64) -> String {
    format!(
        "{}{}",
        encode((now_ms & 0xFFFF_FFFF_FFFF) as u128, 10),
        encode(random_bits(), 16)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

    #[test]
    fn ids_are_26_crockford_characters() {
        let id = new_id(1_700_000_000_000);
        assert_eq!(id.len(), 26);
        assert!(id.chars().all(|c| ALPHABET.contains(c)), "bad id {id}");
    }

    #[test]
    fn ids_are_unique_even_within_one_millisecond() {
        let set: HashSet<_> = (0..10_000).map(|_| new_id(5)).collect();
        assert_eq!(set.len(), 10_000);
    }

    #[test]
    fn ids_sort_by_time() {
        assert!(new_id(1_000) < new_id(2_000));
        assert!(new_id(2_000) < new_id(1_000_000_000_000));
    }

    /// The 16 random characters of an id as an 80-bit number.
    fn tail(id: &str) -> u128 {
        id[10..].bytes().fold(0u128, |acc, c| {
            (acc << 5) | ALPHABET.find(c as char).unwrap() as u128
        })
    }

    #[test]
    fn the_random_part_is_not_fixed_per_process() {
        // Before #1674 the top 48 bits of the tail were one value for the life of the process.
        let tops: HashSet<u128> = (0..200).map(|_| tail(&new_id(9)) >> 32).collect();
        assert!(tops.len() > 190, "only {} distinct high parts", tops.len());
    }

    #[test]
    fn every_bit_of_the_random_part_varies() {
        let (mut ones, mut zeros) = (0u128, !0u128);
        for _ in 0..512 {
            let t = tail(&new_id(9));
            ones |= t;
            zeros &= t;
        }
        let mask = (1u128 << 80) - 1;
        assert_eq!(ones & mask, mask, "a bit was never 1");
        assert_eq!(zeros & mask, 0, "a bit was never 0");
    }

    #[test]
    fn the_neighbour_of_an_id_is_not_another_id() {
        // A reader of one room must not reach another room's id by counting up or down from their own.
        let ids: Vec<String> = (0..2_000).map(|_| new_id(9)).collect();
        let set: HashSet<u128> = ids.iter().map(|i| tail(i)).collect();
        for id in &ids {
            let t = tail(id);
            assert!(
                !set.contains(&(t + 1)) && !set.contains(&t.wrapping_sub(1)),
                "{id}"
            );
            assert!(!set.contains(&(t + (1 << 32))), "{id}");
        }
    }

    #[test]
    fn ids_stay_unique_under_many_threads() {
        let handles: Vec<_> = (0..8)
            .map(|_| std::thread::spawn(|| (0..5_000).map(|_| new_id(5)).collect::<Vec<_>>()))
            .collect();
        let all: Vec<String> = handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect();
        let set: HashSet<&String> = all.iter().collect();
        assert_eq!(set.len(), all.len());
    }

    #[test]
    fn the_timestamp_prefix_encodes_the_time() {
        // 48-bit value 0 encodes as ten zeros
        assert!(new_id(0).starts_with("0000000000"));
        assert!(!new_id(1).starts_with("0000000000"));
    }
}
