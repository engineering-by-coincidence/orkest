//! Names for sessions, which people and agents can say and type.

const ONSETS: [&str; 32] = [
    "bl", "br", "ch", "cr", "dr", "fl", "fr", "gl", "gr", "kl", "kr", "m", "n", "pl", "pr", "qu",
    "sk", "skr", "sl", "sm", "sn", "spl", "spr", "squ", "st", "str", "th", "thr", "tr", "vr", "z",
    "zw",
];
const VOWELS: [&str; 8] = ["a", "e", "i", "o", "u", "oo", "or", "ar"];
const CODAS: [&str; 16] = [
    "b", "d", "f", "g", "k", "l", "m", "mp", "n", "nk", "p", "rk", "t", "x", "z", "zk",
];
const ENDINGS: [&str; 16] = [
    "", "", "ax", "ek", "el", "ik", "ix", "le", "lo", "nak", "ok", "or", "ox", "oz", "ug", "ul",
];

/// The name of a session, such as `strorbel-website-04`. It comes from the id alone, so a session
/// that is resumed has the name it had before.
#[cfg(test)]
pub(crate) fn of(id: &str, project: &str) -> String {
    nth(id, project, 0)
}

/// Picks `preferred` when free, or the first name derived from `id` that no open session holds.
pub(crate) fn unique(
    id: &str,
    project: &str,
    preferred: Option<&str>,
    is_taken: impl Fn(&str) -> bool,
) -> String {
    if let Some(name) = preferred.filter(|name| !is_taken(name)) {
        return name.to_owned();
    }
    (0..u64::MAX)
        .map(|attempt| nth(id, project, attempt))
        .find(|candidate| !is_taken(candidate))
        .unwrap_or_else(|| nth(id, project, 0))
}

fn nth(id: &str, project: &str, attempt: u64) -> String {
    let mut rest = match attempt {
        0 => hash(id),
        n => fold(fold(hash(id), [0xff]), n.to_le_bytes()),
    };
    let mut take = |count: usize| {
        let index = rest % (count as u64);
        rest /= count as u64;
        usize::try_from(index).unwrap_or_default()
    };
    let mut pick = |parts: &[&'static str]| parts.get(take(parts.len())).copied().unwrap_or("");
    let word = [pick(&ONSETS), pick(&VOWELS), pick(&CODAS), pick(&ENDINGS)].concat();
    let number = take(256);
    if project.is_empty() {
        format!("{word}-{number:02x}")
    } else {
        format!("{word}-{project}-{number:02x}")
    }
}

/// FNV-1a. The hash of the standard library may change from one release of Rust to the next.
pub(crate) fn hash(id: &str) -> u64 {
    fold(0xcbf2_9ce4_8422_2325, id.bytes())
}

fn fold(seed: u64, bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(seed, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{hash, of};

    #[test]
    fn the_hash_is_the_published_one() {
        assert_eq!(hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(hash("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(hash("foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn a_name_can_be_said_and_typed() {
        let name = of("23718343-d197-4a8d-963a-859400756821", "website");
        let parts: Vec<_> = name.split('-').collect();
        let [word, "website", number] = parts[..] else {
            panic!("{name}");
        };
        assert!(word.chars().all(|letter| letter.is_ascii_lowercase()));
        assert!((3..=10).contains(&word.len()), "{name}");
        assert_eq!(number.len(), 2);
        assert_eq!(of("23718343-d197-4a8d-963a-859400756821", "website"), name);
        assert_eq!(of("a", "").split('-').count(), 2);
    }

    #[test]
    fn ids_that_look_alike_get_names_that_do_not() {
        // Codex counts up from the time of day, so its ids begin with the same characters.
        let ids = (0..2000).map(|index| format!("019f1c3a-77{index:02x}-7000-8000-000000000000"));
        let names: BTreeSet<_> = ids.map(|id| of(&id, "website")).collect();
        assert_eq!(names.len(), 2000);
        for name in &names {
            assert!(
                !name.starts_with("user") && !name.starts_with("ork"),
                "{name}"
            );
        }
    }
}
