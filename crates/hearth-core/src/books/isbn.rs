//! ISBN-10 / ISBN-13 validation and conversion.

use crate::{CoreError, CoreResult};

/// Strip spaces and hyphens; keep digits and a trailing X.
pub fn clean(raw: &str) -> String {
    raw.chars().filter(|c| c.is_ascii_digit() || *c == 'X' || *c == 'x').map(|c| c.to_ascii_uppercase()).collect()
}

pub fn valid10(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 {
        return false;
    }
    let mut sum = 0u32;
    for (i, c) in b.iter().enumerate() {
        let v = match c {
            b'0'..=b'9' => (c - b'0') as u32,
            b'X' if i == 9 => 10,
            _ => return false,
        };
        sum += v * (10 - i as u32);
    }
    sum.is_multiple_of(11)
}

fn check13(first12: &[u8]) -> u8 {
    let sum: u32 =
        first12.iter().enumerate().map(|(i, c)| (c - b'0') as u32 * if i.is_multiple_of(2) { 1 } else { 3 }).sum();
    ((10 - sum % 10) % 10) as u8
}

pub fn valid13(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 13 && b.iter().all(u8::is_ascii_digit) && check13(&b[..12]) == b[12] - b'0'
}

/// ISBN-10 → ISBN-13 (978 prefix, new check digit).
pub fn to13(isbn10: &str) -> CoreResult<String> {
    if !valid10(isbn10) {
        return Err(CoreError::invalid("isbn", "Not a valid ISBN-10"));
    }
    let mut s: Vec<u8> = b"978".to_vec();
    s.extend_from_slice(&isbn10.as_bytes()[..9]);
    let c = check13(&s);
    s.push(b'0' + c);
    Ok(String::from_utf8(s).expect("ascii"))
}

/// Validate any ISBN and return its ISBN-13 form.
pub fn normalize(raw: &str) -> CoreResult<String> {
    let s = clean(raw);
    match s.len() {
        13 if valid13(&s) => Ok(s),
        10 => to13(&s),
        _ => Err(CoreError::invalid("isbn", "That ISBN doesn't look right. Check the digits on the back cover.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_and_invalid() {
        // The ISBN printed for AoPS Prealgebra.
        assert_eq!(normalize("978-1-934124-21-5").unwrap(), "9781934124215");
        assert!(valid13("9781934124215"));
        assert!(!valid13("9781934124216"));
        assert!(valid10("0306406152"));
        assert_eq!(to13("0306406152").unwrap(), "9780306406157");
        assert!(valid10("080442957X"));
        assert_eq!(normalize("0-8044-2957-X").unwrap(), "9780804429573");
        assert!(normalize("12345").is_err());
        assert!(normalize("0306406153").is_err());
        assert!(!valid10("X306406152"));
    }
}
